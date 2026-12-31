//! Agent-to-agent asks, owner questions and the `context` view.
//!
//! Differences: `ask` and `ask_thread` are `async fn` (the synchronous prefix
//! of the TS runs on the first poll); `now` is a clock seam standing for the
//! fake `Date` of the TS tests; params are `Option<&Value>` (`None` is
//! `undefined`).

use super::exchange::{INTERLOCUTOR, OLDER_NOT_SERVED, actor, actor_label, owner_triggered_chief};
use super::proposals::PROPOSER;
use super::shows::{
    check_shows, option_shows, proposal_shows, question_seen, question_shows, shown,
};
use super::socket::{CallError, CallResult};
use super::threads::{github_local_origin, thread_marker};
use crate::board::render::clean;
use crate::config::schema::{AgentSpec, FleetSpec, ProjectSpec};
use crate::harness::run::AbortSignal;
use crate::harness::transcripts::{Homes, TurnCache, read_turn_cached};
use crate::ids::ulid;
use crate::json::{js_stringify, sha256_hex};
use crate::peer::caller::Caller;
use crate::sources::review_watch::ReviewWatch;
use crate::sources::routines::Routines;
use crate::storage::db::{
    AskRecord, AskStatus, DispatchRecord, DispatchState, MemoryScope, NewAsk, NewQuestion, OPS,
    ProposalRecord, QuestionAnswer, QuestionFrom, QuestionOption, QuestionRecord, QuestionStatus,
    ReviewRecord, SHARED, SessionKind, SessionRecord, Storage, THREAD_ASK, ThreadKind,
    ThreadRecord, ThreadState,
};
use crate::time::{iso_string, now_ms, parse_ms};
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::Notify;

pub const RUN_ALONE: &str = "Run each `fleet` command alone in its own shell call, never chained, piped or with a heredoc, and write any file with your file tools.";

pub const MAX_ASK_BYTES: usize = 128 * 1024;
pub const MAX_QUESTION_BYTES: usize = 64 * 1024;
/// What Fleet writes before a plan that it puts to the owner by itself.
pub(crate) const PLAN_REVIEW: &str = "Plan review: ";
const MAX_ESCALATION_BYTES: usize = 2000;
const MAX_OPTIONS: usize = 10;
const MAX_OPTION_LABEL: usize = 200;
const MAX_ANSWER_TEXT: usize = 4096;
const MAX_STACK: usize = 3;
const MAX_THREAD_ASKS_PER_HOUR: i64 = 6;
const ACTIVITY_STALLED_MS: i64 = 10 * 60_000;
const LIST_LIMIT: i64 = 100;
const SELF_LIST_LIMIT: i64 = 20;
const DAY_MS: i64 = 24 * 60 * 60 * 1000;
const HOUR_MS: i64 = 60 * 60 * 1000;
const DEFAULT_ASK_DEADLINE_MS: i64 = 30 * 60 * 1000;
const DEFAULT_ASK_WAIT_MS: i64 = 60 * 1000;
const DEADLINE_SLACK_MS: i64 = 5;
const SENT_ASKS_MS: i64 = 24 * 60 * 60 * 1000;
/// How long a handover that ended stays in `fleet context`.
const ENDED_HANDOVERS_MS: i64 = 24 * 60 * 60 * 1000;

/// The newest `LIST_LIMIT` entries of one memory document, and how many older
/// entries that window leaves out.
pub(super) fn served_memory(
    storage: &Storage,
    scope: MemoryScope,
    owner: &str,
) -> CallResult<(Value, usize)> {
    let (entries, total) = storage.memory_window(scope, owner, LIST_LIMIT)?;
    let older = total - entries.len() as i64;
    Ok((to_json(&entries), older.max(0) as usize))
}

/// Memory documents by name, plus `OLDER_NOT_SERVED` when a window left entries out.
fn memory_document(documents: Vec<(&str, (Value, usize))>) -> Value {
    let mut memory = Map::new();
    let mut older = Map::new();
    for (name, (entries, left)) in documents {
        memory.insert(name.to_string(), entries);
        if left > 0 {
            older.insert(name.to_string(), json!(left));
        }
    }
    if !older.is_empty() {
        memory.insert(OLDER_NOT_SERVED.to_string(), Value::Object(older));
    }
    Value::Object(memory)
}

pub type Params = Map<String, Value>;

pub fn to_json<T: Serialize>(value: &T) -> Value {
    serde_json::to_value(value).unwrap_or(Value::Null)
}

/// `record(params)`: `undefined` is `{}`, anything but an object is a `TypeError`.
pub fn record(params: Option<&Value>) -> CallResult<Params> {
    match params {
        None => Ok(Params::new()),
        Some(Value::Object(map)) => Ok(map.clone()),
        Some(_) => Err(CallError::other("params must be an object")),
    }
}

pub fn text(params: &Params, name: &str) -> CallResult<String> {
    match params.get(name) {
        Some(Value::String(value)) => Ok(value.clone()),
        _ => Err(CallError::other(format!("{name} must be a string"))),
    }
}

pub fn optional_text(params: &Params, name: &str) -> CallResult<Option<String>> {
    match params.get(name) {
        None => Ok(None),
        Some(_) => text(params, name).map(Some),
    }
}

/// The dispatch of the one thread that `reference` names on another machine,
/// `None` when it names none there. An id wins over a slug, and one of this
/// machine over all.
pub(super) fn thread_elsewhere(
    storage: &Storage,
    reference: &str,
) -> CallResult<Option<DispatchRecord>> {
    let mut there = storage.dispatches_by_ref(reference)?;
    if there.is_empty() {
        return Ok(None);
    }
    let mut here = storage.thread_by_ref(reference)?;
    if here.iter().any(|thread| thread.id == reference) {
        return Ok(None);
    }
    if there
        .iter()
        .any(|one| one.thread.as_deref() == Some(reference))
    {
        here.clear();
    }
    if here.len() + there.len() > 1 {
        let here = here
            .iter()
            .map(|thread| format!("{}/{} ({})", thread.project, thread.slug, thread.id));
        let there = there
            .iter()
            .map(|one| format!("{}/{} on another machine", one.project, one.slug));
        let all = here.chain(there).collect::<Vec<_>>().join(", ");
        return Err(CallError::range(format!(
            "thread {reference} is ambiguous: {all}"
        )));
    }
    let there = there.remove(0);
    let why = match there.state {
        DispatchState::Started => return Ok(Some(there)),
        DispatchState::Sent => "is still starting on another machine",
        DispatchState::Closed | DispatchState::Failed => "is over on another machine",
    };
    Err(CallError::refused(format!(
        "{}/{} {why}",
        there.project, there.slug
    )))
}

/// Refuses a reference to a thread that the balancer started on another
/// machine: nothing reaches it from here yet.
pub(super) fn refuse_elsewhere(storage: &Storage, reference: &str) -> CallResult<()> {
    match thread_elsewhere(storage, reference)? {
        None => Ok(()),
        Some(there) => Err(CallError::refused(format!(
            "{}/{} is on another machine: this command is not supported there yet",
            there.project, there.slug
        ))),
    }
}

pub fn thread_of_ref(storage: &Storage, reference: &str) -> CallResult<ThreadRecord> {
    refuse_elsewhere(storage, reference)?;
    unique_thread(reference, storage.thread_by_ref(reference)?)
}

pub(super) fn unique_thread(
    reference: &str,
    mut found: Vec<ThreadRecord>,
) -> CallResult<ThreadRecord> {
    match found.len() {
        0 => Err(CallError::range(format!("unknown thread {reference}"))),
        1 => Ok(found.remove(0)),
        _ => Err(CallError::range(format!(
            "thread {reference} is ambiguous: {}",
            found
                .iter()
                .map(|thread| format!("{}/{} ({})", thread.project, thread.slug, thread.id))
                .collect::<Vec<_>>()
                .join(", ")
        ))),
    }
}

pub fn bytes_between(value: &str, max: usize, what: &str) -> CallResult<()> {
    let size = value.len();
    if size < 1 || size > max {
        return Err(CallError::range(format!("{what} must be 1 to {max} bytes")));
    }
    Ok(())
}

fn option_key(key: &str) -> bool {
    (1..=8).contains(&key.len())
        && key
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
}

fn options(value: Option<&Value>) -> CallResult<Vec<QuestionOption>> {
    let Some(value) = value else {
        return Ok(Vec::new());
    };
    let Value::Array(items) = value else {
        return Err(CallError::other("options must be an array"));
    };
    if items.len() > MAX_OPTIONS {
        return Err(CallError::range(format!(
            "a question has at most {MAX_OPTIONS} options"
        )));
    }
    let mut keys: Vec<String> = Vec::new();
    let mut parsed = Vec::new();
    for option in items {
        let input = record(Some(option))?;
        let (Some(Value::String(key)), Some(Value::String(label))) =
            (input.get("key"), input.get("label"))
        else {
            return Err(CallError::other("each option needs a string key and label"));
        };
        if !option_key(key) {
            return Err(CallError::range(format!(
                "option key {key} must be 1 to 8 lowercase letters or digits, such as a, b or safe"
            )));
        }
        if keys.contains(key) {
            return Err(CallError::range(format!("duplicate option key {key}")));
        }
        keys.push(key.clone());
        let length = label.chars().count();
        if !(1..=MAX_OPTION_LABEL).contains(&length) {
            return Err(CallError::range(format!(
                "option {key} label must be 1 to {MAX_OPTION_LABEL} characters"
            )));
        }
        parsed.push(QuestionOption {
            key: key.clone(),
            label: label.clone(),
        });
    }
    Ok(parsed)
}

pub fn thread_view(storage: &Storage, thread: &ThreadRecord) -> CallResult<Value> {
    let open = match &thread.session_id {
        Some(id) => storage
            .session(id)?
            .is_some_and(|session| session.ended_at.is_none()),
        None => false,
    };
    let ticket = super::linear::thread_ticket_or_parent(storage, thread)?;
    let parent = if storage.is_orphan(thread)? {
        None
    } else {
        thread.parent.as_deref()
    };
    let mut view = thread_fields(thread, open, parent, ticket.as_ref());
    if let Some(relay) = storage.relay(&thread.id)? {
        view["relay"] = super::threads::relay_view(&relay);
    }
    Ok(view)
}

pub(super) fn thread_fields(
    thread: &ThreadRecord,
    open: bool,
    parent: Option<&str>,
    ticket: Option<&crate::storage::db::TicketRecord>,
) -> Value {
    let mut view = Map::new();
    view.insert("id".into(), json!(thread.id));
    view.insert("project".into(), json!(thread.project));
    view.insert("slug".into(), json!(thread.slug));
    view.insert("kind".into(), to_json(&thread.kind));
    view.insert("state".into(), to_json(&thread.state));
    view.insert("dir".into(), json!(thread.dir));
    view.insert("branch".into(), json!(thread.branch));
    view.insert("base".into(), json!(thread.base));
    view.insert("error".into(), json!(thread.error));
    view.insert(
        "session".into(),
        if open {
            json!(thread.session_id)
        } else {
            Value::Null
        },
    );
    view.insert("pr".into(), to_json(&thread.pr));
    if thread.pr_ready.is_some() {
        view.insert("prReady".into(), Value::Bool(true));
    }
    view.insert("resolution".into(), to_json(&thread.resolution));
    view.insert("kept".into(), json!(thread.kept));
    if let Some(done) = &thread.done_when {
        view.insert("doneWhen".into(), json!(done));
    }
    if let Some(evidence) = &thread.done_evidence {
        view.insert("doneEvidence".into(), json!(evidence));
    }
    if let Some(reason) = &thread.resolve_reason {
        view.insert("resolveReason".into(), json!(reason));
    }
    view.insert("parent".into(), json!(parent));
    view.insert("profile".into(), json!(thread.profile));
    if let Some(until) = &thread.limited_until {
        view.insert("limitedUntil".into(), json!(until));
    }
    if let Some(harness) = thread.harness {
        view.insert("harness".into(), json!(harness.as_str()));
    }
    view.insert("createdAt".into(), json!(thread.created_at));
    if let Some(ticket) = ticket {
        view.insert(
            "ticket".into(),
            json!({ "identifier": ticket.identifier, "title": ticket.title, "url": crate::board::model::linear_issue_url(&ticket.url) }),
        );
    }
    Value::Object(view)
}

fn redact_activity_tool(activity: &mut Value) {
    if let Some(tool) = activity["tool"].as_str() {
        let name = tool.split(':').next().unwrap_or_default().to_string();
        activity["tool"] = Value::String(name);
    }
}

struct PrivacyCheck {
    thread: String,
    generation: String,
    private_before: bool,
    watermark_before: (i64, i64, i64, i64),
}

fn privacy_check(
    storage: &Storage,
    id: &str,
    target: Option<&ActivityTarget>,
) -> CallResult<Option<PrivacyCheck>> {
    let Some(target) = target else {
        return Ok(None);
    };
    let Some(thread) = storage.thread(id)? else {
        return Ok(None);
    };
    let generation = super::conversation::agent::generation(&thread);
    let watermark_before = storage.agent_privacy_watermark(id, &generation)?;
    Ok(Some(PrivacyCheck {
        thread: id.to_string(),
        generation,
        private_before: target.private,
        watermark_before,
    }))
}

fn recheck_activity_privacy(
    storage: &Storage,
    check: Option<&PrivacyCheck>,
    activity: &mut Value,
) -> CallResult<()> {
    let Some(check) = check else {
        return Ok(());
    };
    if check.private_before || activity.is_null() {
        return Ok(());
    }
    let owes = storage.owes_agent_reply(&check.thread, &check.generation)?;
    let changed = storage.agent_privacy_watermark(&check.thread, &check.generation)?
        != check.watermark_before;
    if owes || changed {
        redact_activity_tool(activity);
    }
    Ok(())
}

pub async fn thread_activity(
    storage: &Storage,
    homes: &Homes,
    id: &str,
    pane: &Value,
    now: i64,
) -> CallResult<Value> {
    let Some(target) = activity_target(storage, id)? else {
        return Ok(Value::Null);
    };
    let check = privacy_check(storage, id, Some(&target))?;
    let homes = homes.clone();
    let working = pane == "working";
    let mut out =
        super::tasks::read_harness_files(move || activity_json(&homes, target, working, now, None))
            .await?;
    recheck_activity_privacy(storage, check.as_ref(), &mut out)?;
    Ok(out)
}

/// Batch-read thread activities in a single blocking task using a shared
/// [`TurnCache`]. When `prune` is true (full thread listing), drops entries not
/// visited in this pass; when false (filtered listing), caps cache growth.
pub async fn thread_activities(
    storage: &Storage,
    homes: &Homes,
    items: &[(String, Value)],
    now: i64,
    cache: Arc<Mutex<TurnCache>>,
    prune: bool,
) -> CallResult<Vec<Value>> {
    const MAX_UNPRUNED_ENTRIES: usize = 512;
    let mut targets = Vec::with_capacity(items.len());
    let mut checks = Vec::with_capacity(items.len());
    for (id, pane) in items {
        let target = activity_target(storage, id)?;
        checks.push(privacy_check(storage, id, target.as_ref())?);
        targets.push((target, pane == "working"));
    }
    if targets.iter().all(|(target, _)| target.is_none()) {
        if prune && let Ok(mut turns) = cache.try_lock() {
            turns.begin();
            turns.finish();
        }
        return Ok(vec![Value::Null; targets.len()]);
    }
    let homes = homes.clone();
    let mut out: Vec<Value> = super::tasks::read_harness_files(move || {
        let mut turns = cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if prune {
            turns.begin();
        }
        let out = targets
            .into_iter()
            .map(|(target, working)| {
                target.map_or(Value::Null, |target| {
                    activity_json(&homes, target, working, now, Some(&mut turns))
                })
            })
            .collect();
        if prune {
            turns.finish();
        } else if turns.len() > MAX_UNPRUNED_ENTRIES {
            turns.begin();
            turns.finish();
        }
        out
    })
    .await?;
    for (check, activity) in checks.iter().zip(&mut out) {
        recheck_activity_privacy(storage, check.as_ref(), activity)?;
    }
    Ok(out)
}

/// Read a transcript only when the cache has not seen it in its present state.
pub fn thread_activity_cached(
    storage: &Storage,
    homes: &Homes,
    id: &str,
    pane: &Value,
    now: i64,
    cache: Option<&mut TurnCache>,
) -> CallResult<Value> {
    Ok(activity_target(storage, id)?.map_or(Value::Null, |target| {
        activity_json(homes, target, pane == "working", now, cache)
    }))
}

pub(super) struct ActivityTarget {
    harness: String,
    dir: String,
    since: f64,
    marker: String,
    /// It has a private message to answer: any of its commands can hold a part
    /// of that exchange, so its tool is named alone.
    private: bool,
}

pub(super) fn activity_target(storage: &Storage, id: &str) -> CallResult<Option<ActivityTarget>> {
    let Some(thread) = storage.thread(id)? else {
        return Ok(None);
    };
    let Some(session) = thread
        .session_id
        .as_deref()
        .map(|session| storage.session(session))
        .transpose()?
        .flatten()
        .filter(|session| session.ended_at.is_none())
    else {
        return Ok(None);
    };
    let generation = super::conversation::agent::generation(&thread);
    Ok(Some(ActivityTarget {
        private: storage.owes_agent_reply(id, &generation)?,
        ..target_for(&thread, &session)
    }))
}

pub(super) fn target_for(thread: &ThreadRecord, session: &SessionRecord) -> ActivityTarget {
    ActivityTarget {
        harness: session.harness.clone(),
        dir: thread.dir.clone(),
        since: parse_ms(&session.started_at).map_or(f64::NAN, |ms| ms as f64),
        marker: thread_marker(&thread.id, &thread.project, &thread.slug, thread.kind),
        private: false,
    }
}

pub(super) fn activity_json(
    homes: &Homes,
    target: ActivityTarget,
    working: bool,
    now: i64,
    cache: Option<&mut TurnCache>,
) -> Value {
    let Some(turn) = read_turn_cached(
        &target.harness,
        &target.dir,
        target.since,
        homes,
        Some(&target.marker),
        cache.map(|cache| (cache, now)),
    ) else {
        return Value::Null;
    };
    let stalled = working && parse_ms(&turn.at).is_some_and(|at| now - at > ACTIVITY_STALLED_MS);
    let tool = turn.tool.as_deref().map(|tool| {
        let name = tool.split(':').next().unwrap_or_default();
        if target.private { name } else { tool }
    });
    json!({
        "tool": tool,
        "running": turn.running,
        "at": turn.at,
        "toolAt": turn.tool_at,
        "stalled": stalled,
    })
}

/// `thread_route` ends the refusal of a thread's session: the command a
/// thread runs instead.
pub fn session_agent_of(
    storage: &Storage,
    session_id: &str,
    thread_route: &str,
) -> CallResult<(SessionRecord, String)> {
    let session = storage.session(session_id)?;
    match session {
        Some(session)
            if session
                .agent
                .as_deref()
                .is_some_and(|agent| !agent.is_empty()) =>
        {
            let agent = session.agent.clone().unwrap_or_default();
            Ok((session, agent))
        }
        Some(SessionRecord {
            thread: Some(thread),
            ..
        }) => Err(CallError::refused(format!(
            "session {session_id} is thread {thread}'s and runs no fleet agent{thread_route}"
        ))),
        _ => Err(CallError::refused(format!(
            "session {session_id} runs no fleet agent"
        ))),
    }
}

pub struct AsksOptions {
    pub storage: Rc<Storage>,
    pub fleet: FleetSpec,
    pub git: String,
    pub deadline_ms: Option<i64>,
    pub wait_ms: Option<i64>,
    pub log: Option<Rc<dyn Fn(&str)>>,
    pub on_recorded: Option<Rc<dyn Fn()>>,
    pub on_thread_question: Option<Rc<dyn Fn(&str, &str) -> CallResult<()>>>,
    pub on_thread_answer: Option<Rc<dyn Fn(&str, &QuestionRecord) -> CallResult<()>>>,
    pub reviews: Option<Rc<dyn Fn() -> Option<ReviewWatch>>>,
    pub pr_reviews: Option<Rc<dyn Fn() -> Option<Vec<ReviewRecord>>>>,
    pub routines: Option<Rc<dyn Fn() -> Option<Routines>>>,
    pub now: Option<Rc<dyn Fn() -> i64>>,
}

fn with_shows(value: &mut Value, shows: Option<String>) {
    if let Value::Object(map) = value {
        map.insert("shows".into(), json!(shows));
    }
}

pub(super) fn question_view(question: &QuestionRecord) -> Value {
    let mut view = to_json(question);
    view["escalated"] = Value::Bool(question.escalated_at.is_some());
    with_shows(&mut view, question_shows(question));
    if let Some(Value::Array(options)) = view.get_mut("options") {
        for (shown_option, option) in options.iter_mut().zip(&question.options) {
            with_shows(shown_option, option_shows(question, option));
        }
    }
    view
}

/// A listed proposal, without what it holds for a caller that may not see it.
fn listed_proposal(
    storage: &Storage,
    caller: &Caller,
    proposal: &ProposalRecord,
) -> CallResult<Value> {
    let mut view = proposal_view(proposal);
    if !super::routing::sees_arguments(storage, caller, proposal)? {
        withhold(&mut view, proposal);
    }
    Ok(view)
}

/// Leave that a proposal waits, not what it holds.
pub(super) fn withhold(view: &mut Value, proposal: &ProposalRecord) {
    for key in ["args", "preconditions", "shows", "failure"] {
        view[key] = Value::Null;
    }
    view["summary"] = json!(super::proposals::bare_summary(proposal));
    view["private"] = json!(true);
}

pub(super) fn proposal_view(proposal: &ProposalRecord) -> Value {
    let mut view = to_json(proposal);
    with_shows(&mut view, proposal_shows(proposal));
    view
}

impl AsksOptions {
    pub fn new(storage: Rc<Storage>, fleet: FleetSpec) -> Self {
        Self {
            storage,
            fleet,
            git: "git".into(),
            deadline_ms: None,
            wait_ms: None,
            log: None,
            on_recorded: None,
            on_thread_question: None,
            on_thread_answer: None,
            reviews: None,
            pr_reviews: None,
            routines: None,
            now: None,
        }
    }
}

/// The longest progress note a thread may keep.
pub const MAX_NOTE_CHARS: usize = 200;

pub struct Asks {
    storage: Rc<Storage>,
    fleet: FleetSpec,
    git: String,
    log: Rc<dyn Fn(&str)>,
    deadline_ms: i64,
    wait_ms: i64,
    now: Rc<dyn Fn() -> i64>,
    on_recorded: Option<Rc<dyn Fn()>>,
    on_thread_question: Option<Rc<dyn Fn(&str, &str) -> CallResult<()>>>,
    on_thread_answer: Option<Rc<dyn Fn(&str, &QuestionRecord) -> CallResult<()>>>,
    reviews: Option<Rc<dyn Fn() -> Option<ReviewWatch>>>,
    pr_reviews: Option<Rc<dyn Fn() -> Option<Vec<ReviewRecord>>>>,
    routines: Option<Rc<dyn Fn() -> Option<Routines>>>,
    waiters: RefCell<HashMap<String, Vec<(u64, Rc<Notify>)>>>,
    next_waiter: Cell<u64>,
}

pub fn create_asks(options: AsksOptions) -> Rc<Asks> {
    Rc::new(Asks {
        storage: options.storage,
        fleet: options.fleet,
        git: options.git,
        log: options.log.unwrap_or_else(|| Rc::new(|_| {})),
        deadline_ms: options.deadline_ms.unwrap_or(DEFAULT_ASK_DEADLINE_MS),
        wait_ms: options.wait_ms.unwrap_or(DEFAULT_ASK_WAIT_MS),
        now: options.now.unwrap_or_else(|| Rc::new(now_ms)),
        on_recorded: options.on_recorded,
        on_thread_question: options.on_thread_question,
        on_thread_answer: options.on_thread_answer,
        reviews: options.reviews,
        pr_reviews: options.pr_reviews,
        routines: options.routines,
        waiters: RefCell::new(HashMap::new()),
        next_waiter: Cell::new(0),
    })
}

/// The id hash of an ask (`asks.ts:68`): `sha256("{to}\n{request}")`.
pub fn ask_hash(to: &str, request: &str) -> String {
    sha256_hex(&format!("{to}\n{request}"))
}

pub fn with_created<T: Serialize>(record: &T, created: bool) -> Value {
    with_created_value(to_json(record), created)
}

fn with_created_value(mut value: Value, created: bool) -> Value {
    if let Value::Object(map) = &mut value {
        map.insert("created".into(), Value::Bool(created));
    }
    value
}

fn compact_ask_reply(ask: &AskRecord, omit_answer: bool) -> Value {
    let mut value = to_json(ask);
    let fields: &[&str] = if omit_answer {
        &["request", "answer"]
    } else {
        &["request"]
    };
    super::coordination_context::omit_ask_fields(&mut value, fields);
    value
}

/// The key and text of an answer, checked against the question's options.
pub(super) fn check_answer(
    question: &QuestionRecord,
    command: &str,
    key: Option<&str>,
    answer_text: Option<&str>,
) -> CallResult<()> {
    let id = &question.id;
    if key.is_none() && answer_text.is_none() {
        return Err(CallError::range(format!("{command} needs a key or a text")));
    }
    if let Some(key) = key
        && !question.options.iter().any(|option| option.key == key)
    {
        return Err(CallError::range(format!(
            "unknown option {key} for question {id}"
        )));
    }
    if let Some(answer_text) = answer_text {
        let length = answer_text.chars().count();
        if !(1..=MAX_ANSWER_TEXT).contains(&length) {
            return Err(CallError::range(format!(
                "answer text must be 1 to {MAX_ANSWER_TEXT} characters"
            )));
        }
    }
    Ok(())
}

impl Asks {
    fn agent(&self, name: &str) -> Option<&AgentSpec> {
        self.fleet.agents.iter().find(|agent| agent.name == name)
    }

    fn project(&self, slug: &str) -> Option<ProjectSpec> {
        self.fleet.projects.get(slug)
    }

    /// Each specialist's day since `since` (24 hours ago by default): its
    /// ticks, the threads its sessions started and the decisions it made.
    pub fn day(&self, params: Option<&Value>) -> CallResult<Value> {
        let input = record(params)?;
        let since = match optional_text(&input, "since")? {
            None => iso_string((self.now)() - DAY_MS),
            Some(text) => match parse_ms(&text) {
                Some(ms) => iso_string(ms),
                None => return Err(CallError::range("since must be a time")),
            },
        };
        let name = optional_text(&input, "specialist")?;
        let specialists: Vec<&AgentSpec> = self
            .fleet
            .agents
            .iter()
            .filter(|agent| agent.specialist.is_some())
            .filter(|agent| name.as_ref().is_none_or(|name| &agent.name == name))
            .collect();
        if let (Some(name), true) = (&name, specialists.is_empty()) {
            return Err(CallError::range(format!("unknown specialist {name}")));
        }
        let decided = self.storage.decided_since(&since)?;
        let mut days = Vec::new();
        for agent in specialists {
            let label = format!("specialist:{}", agent.name);
            let ticks: Vec<Value> = self
                .storage
                .ticks_since(&agent.name, &since, LIST_LIMIT)?
                .into_iter()
                .map(|tick| {
                    json!({
                        "id": tick.tick.id,
                        "trigger": tick.tick.trigger,
                        "admittedAt": tick.tick.admitted_at,
                        "outcome": to_json(&tick.outcome),
                        "endedAt": tick.ended_at,
                    })
                })
                .collect();
            let threads: Vec<Value> = self
                .storage
                .threads_started_by(&agent.name, &since, LIST_LIMIT)?
                .into_iter()
                .map(|thread| {
                    json!({
                        "id": thread.id,
                        "project": thread.project,
                        "slug": thread.slug,
                        "state": thread.state,
                        "createdAt": thread.created_at,
                        "pr": thread.pr.map(|pr| pr.url),
                        "resolution": thread.resolution,
                    })
                })
                .collect();
            let decisions: Vec<Value> = decided
                .iter()
                .filter(|decision| {
                    decision.by == label
                        || (decision.by == PROPOSER
                            && decision.from.as_deref() == Some(agent.name.as_str()))
                })
                .map(to_json)
                .collect();
            let decisions =
                decisions[decisions.len().saturating_sub(LIST_LIMIT as usize)..].to_vec();
            days.push(json!({
                "name": agent.name,
                "ticks": ticks,
                "threads": threads,
                "decisions": decisions,
            }));
        }
        Ok(json!({ "since": since, "specialists": days }))
    }

    fn iso_now(&self) -> String {
        iso_string((self.now)())
    }

    fn expire(&self) -> CallResult<()> {
        Ok(self.storage.expire_asks(&self.iso_now())?)
    }

    fn memory_of(&self, agent: &str) -> CallResult<Value> {
        let project = self.agent(agent).and_then(|spec| spec.project.clone());
        let project_memory = match project {
            None => (Value::Null, 0),
            Some(project) => served_memory(&self.storage, MemoryScope::Project, &project)?,
        };
        Ok(memory_document(vec![
            (
                "agent",
                served_memory(&self.storage, MemoryScope::Agent, agent)?,
            ),
            ("project", project_memory),
            (
                "shared",
                served_memory(&self.storage, MemoryScope::Shared, SHARED)?,
            ),
        ]))
    }

    pub fn memory(&self, caller: &Caller) -> CallResult<Value> {
        let session = match caller {
            Caller::Session { session_id } => self.storage.session(session_id)?,
            _ => None,
        };
        let Some(session) = session else {
            return Ok(Value::Null);
        };
        if let Some(agent) = session.agent.as_deref().filter(|agent| !agent.is_empty()) {
            return self.memory_of(agent);
        }
        let thread = match session.thread.as_deref().filter(|id| !id.is_empty()) {
            Some(id) => self.storage.thread(id)?,
            None => None,
        };
        let Some(thread) = thread else {
            return Ok(Value::Null);
        };
        let project = served_memory(&self.storage, MemoryScope::Project, &thread.project)?;
        Ok(memory_document(vec![("project", project)]))
    }

    fn thread_of(&self, id: Option<&str>) -> CallResult<Option<Value>> {
        let thread = match id {
            Some(id) if !id.is_empty() => self.storage.thread(id)?,
            _ => None,
        };
        Ok(thread.map(|thread| {
            json!({
                "id": thread.id,
                "project": thread.project,
                "slug": thread.slug,
                "dir": thread.dir,
                "branch": thread.branch,
                "base": thread.base,
                "task": thread.task,
            })
        }))
    }

    fn current(&self, id: &str) -> CallResult<AskRecord> {
        self.expire()?;
        self.storage
            .ask(id)?
            .ok_or_else(|| CallError::range(format!("unknown ask {id}")))
    }

    fn asker(&self, session_id: &str) -> CallResult<(QuestionFrom, Option<String>, String)> {
        let session = self.storage.session(session_id)?;
        if let Some(session) = &session
            && let Some(agent) = session.agent.as_deref().filter(|agent| !agent.is_empty())
        {
            return Ok((
                QuestionFrom::Agent(agent.to_string()),
                self.agent(agent).and_then(|spec| spec.project.clone()),
                session.chain.clone().unwrap_or_else(|| session.id.clone()),
            ));
        }
        let thread = match session
            .as_ref()
            .and_then(|session| session.thread.as_deref())
        {
            Some(id) if !id.is_empty() => self.storage.thread(id)?,
            _ => None,
        };
        let Some(thread) = thread else {
            return Err(CallError::refused(format!(
                "session {session_id} runs no fleet agent"
            )));
        };
        if matches!(thread.state, ThreadState::Failed | ThreadState::Resolved) {
            return Err(CallError::refused(format!(
                "thread {} is {}: it asks nothing",
                thread.id, thread.state
            )));
        }
        Ok((
            QuestionFrom::Thread(thread.id.clone()),
            Some(thread.project.clone()),
            thread.id,
        ))
    }

    fn wake(&self, id: &str) {
        let notifies: Vec<_> = self
            .waiters
            .borrow()
            .get(id)
            .map(|list| list.iter().map(|(_, notify)| Rc::clone(notify)).collect())
            .unwrap_or_default();
        for notify in notifies {
            notify.notify_one();
        }
    }

    async fn wait(&self, ask: &AskRecord, signal: &AbortSignal) {
        if signal.is_aborted() {
            return;
        }
        let key = self.next_waiter.get();
        self.next_waiter.set(key + 1);
        let notify = Rc::new(Notify::new());
        self.waiters
            .borrow_mut()
            .entry(ask.id.clone())
            .or_default()
            .push((key, Rc::clone(&notify)));
        let until_deadline = parse_ms(&ask.deadline_at).unwrap_or(0) - (self.now)();
        let timeout = self
            .wait_ms
            .min(until_deadline + DEADLINE_SLACK_MS)
            .max(0)
            .unsigned_abs();
        let end = tokio::time::Instant::now() + Duration::from_millis(timeout);
        crate::health::waiting(end, async {
            tokio::select! {
                () = notify.notified() => {}
                () = signal.wait_aborted() => {}
                () = tokio::time::sleep_until(end) => {}
            }
        })
        .await;
        let mut waiters = self.waiters.borrow_mut();
        if let Some(list) = waiters.get_mut(&ask.id) {
            list.retain(|(waiter, _)| *waiter != key);
            if list.is_empty() {
                waiters.remove(&ask.id);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn place(
        &self,
        session: &SessionRecord,
        from: &str,
        to: &str,
        request: &str,
        waiting: bool,
        signal: &AbortSignal,
        recorded: Option<&Rc<dyn Fn()>>,
        created_at: i64,
    ) -> CallResult<Value> {
        let chain = session.chain.clone().unwrap_or_else(|| session.id.clone());
        self.storage.expire_asks(&iso_string(created_at))?;
        let mut stack = session.stack.clone();
        stack.push(to.to_string());
        let (ask, created) = self.storage.record_ask(&NewAsk {
            id: format!("ask:{from}:{chain}:{}", ask_hash(to, request)),
            from: from.to_string(),
            to: to.to_string(),
            chain,
            stack,
            request: request.to_string(),
            session_id: session.id.clone(),
            created_at: iso_string(created_at),
            deadline_at: iso_string(created_at + self.deadline_ms),
        })?;
        if created {
            (self.log)(&format!("ask {} recorded", ask.id));
            if let Some(recorded) = recorded {
                recorded();
            }
        }
        if !waiting || ask.status != AskStatus::Open {
            return Ok(with_created_value(compact_ask_reply(&ask, false), created));
        }
        self.wait(&ask, signal).await;
        Ok(with_created_value(
            compact_ask_reply(&self.current(&ask.id)?, false),
            created,
        ))
    }

    /// A thread asks only the agents its project lists, with one open ask
    /// to an agent at a time (its identical retry from the same chain
    /// excepted) and at most `MAX_THREAD_ASKS_PER_HOUR` an hour. `now` is
    /// the time `place` records the ask at, so an exempt retry cannot expire
    /// in between and come back as a new ask.
    fn thread_may_ask(
        &self,
        thread: &ThreadRecord,
        chain: &str,
        to: &str,
        request: &str,
        now: i64,
    ) -> CallResult<()> {
        let id = &thread.id;
        if !self
            .project(&thread.project)
            .is_some_and(|project| project.can_ask.iter().any(|callee| callee == to))
        {
            return Err(CallError::refused(format!(
                "thread {id} may not ask {to}: project {} does not list it in canAsk; use `fleet question`",
                thread.project
            )));
        }
        self.storage.expire_asks(&iso_string(now))?;
        match self.storage.open_agent_ask_from_thread(id)? {
            Some(open) if open.to == to && open.request == request && open.chain == chain => Ok(()),
            Some(open) => Err(CallError::refused(format!(
                "thread {id} already waits on ask {}",
                open.id
            ))),
            None => {
                let since = iso_string(now - HOUR_MS);
                if self.storage.agent_asks_from_thread_since(id, &since)?
                    >= MAX_THREAD_ASKS_PER_HOUR
                {
                    return Err(CallError::refused(format!(
                        "thread {id} already asked {MAX_THREAD_ASKS_PER_HOUR} times this hour"
                    )));
                }
                Ok(())
            }
        }
    }

    pub async fn ask(
        &self,
        session_id: &str,
        params: Option<&Value>,
        signal: &AbortSignal,
    ) -> CallResult<Value> {
        let (session, from, asking) = match session_agent_of(
            &self.storage,
            session_id,
            "; a thread asks with `fleet question`",
        ) {
            Ok((session, from)) => (session, from, None),
            Err(refusal) => {
                match self.thread_caller(session_id, &[ThreadState::Working, ThreadState::Blocked])
                {
                    Ok((mut session, thread)) => {
                        let from = format!("{THREAD_ASK}{}", thread.id);
                        session.stack = vec![from.clone()];
                        (session, from, Some(thread))
                    }
                    Err(CallError::Storage(error)) => return Err(CallError::Storage(error)),
                    Err(_) => return Err(refusal),
                }
            }
        };
        let input = record(params)?;
        let to = text(&input, "to")?;
        let request = text(&input, "request")?;
        if self.storage.paused()? {
            return Err(CallError::other("fleet is paused"));
        }
        bytes_between(&request, MAX_ASK_BYTES, "ask request")?;
        if self.agent(&to).is_none() {
            return Err(CallError::range(format!("unknown agent {to}")));
        }
        let now = (self.now)();
        if let Some(thread) = &asking {
            let chain = session.chain.as_deref().unwrap_or(&session.id);
            self.thread_may_ask(thread, chain, &to, &request, now)?;
        } else {
            let delegates = (from == super::exchange::INTERLOCUTOR
                && self.storage.is_specialist(&to))
                || (to == OPS && self.storage.is_specialist(&from));
            if !delegates
                && !self
                    .agent(&from)
                    .is_some_and(|agent| agent.can_ask.contains(&to))
            {
                return Err(CallError::refused(format!("{from} may not ask {to}")));
            }
        }
        if session.stack.contains(&to) {
            return Err(CallError::range(format!(
                "ask cycle: {to} is already in the stack {}",
                session.stack.join(" > ")
            )));
        }
        if session.stack.len() + 1 > MAX_STACK {
            return Err(CallError::range(format!(
                "ask stack would exceed {MAX_STACK}"
            )));
        }
        let waiting = input.get("wait") == Some(&Value::Bool(true));
        self.place(
            &session,
            &from,
            &to,
            &request,
            waiting,
            signal,
            self.on_recorded.as_ref(),
            now,
        )
        .await
    }

    pub async fn ask_thread(
        &self,
        session_id: &str,
        params: Option<&Value>,
        signal: &AbortSignal,
    ) -> CallResult<Value> {
        let refused = || {
            CallError::refused(format!(
                "ask thread refused: only {INTERLOCUTOR}, the thread's specialist or its coordinator asks a thread; a thread asks its coordinator or the owner with `fleet question` and reads other threads in `fleet context`"
            ))
        };
        let open = self
            .storage
            .session(session_id)?
            .filter(|session| session.ended_at.is_none());
        let specialist = |session: &SessionRecord| {
            session
                .agent
                .as_deref()
                .is_some_and(|agent| self.storage.is_specialist(agent))
        };
        let chief = match &open {
            Some(session) => owner_triggered_chief(&self.storage, session)?,
            None => false,
        };
        let (session, from, coordinator, owner) = match open {
            Some(session) if chief => (session, INTERLOCUTOR.to_string(), None, None),
            Some(session) if specialist(&session) => {
                let agent = session.agent.clone();
                (session, agent.clone().unwrap_or_default(), None, agent)
            }
            _ => {
                let (session, thread) = self
                    .thread_caller(session_id, &[ThreadState::Working, ThreadState::Blocked])
                    .map_err(|_| refused())?;
                let from = format!("{THREAD_ASK}{}", thread.id);
                (session, from, Some(thread.id), None)
            }
        };
        let input = record(params)?;
        let reference = text(&input, "thread")?;
        let request = text(&input, "request")?;
        if self.storage.paused()? {
            return Err(CallError::other("fleet is paused"));
        }
        bytes_between(&request, MAX_ASK_BYTES, "ask request")?;
        let mut thread = thread_of_ref(&self.storage, &reference)?;
        let id = thread.id.clone();
        if coordinator.is_some() && thread.parent != coordinator {
            return Err(refused());
        }
        if let Some(owner) = &owner
            && self.storage.specialist_of(&thread)?.as_ref() != Some(owner)
        {
            let repo = thread
                .repo
                .clone()
                .filter(|_| thread.kind == ThreadKind::Thread)
                .ok_or_else(refused)?;
            let origin = github_local_origin(&self.git, &repo, self.storage.health_recorder())
                .await
                .ok_or_else(refused)?;
            thread = self.storage.thread(&id)?.ok_or_else(refused)?;
            if thread.repo.as_deref() != Some(&repo)
                || thread.kind != ThreadKind::Thread
                || !self.storage.is_specialist(owner)
                || self.storage.repo_specialist(&origin).as_ref() != Some(owner)
                || !self.storage.session(session_id)?.is_some_and(|current| {
                    current.ended_at.is_none() && current.agent.as_ref() == Some(owner)
                })
            {
                return Err(refused());
            }
            if self.storage.paused()? {
                return Err(CallError::other("fleet is paused"));
            }
        }
        if !matches!(
            thread.state,
            ThreadState::Working | ThreadState::Blocked | ThreadState::Sleeping
        ) {
            return Err(CallError::range(format!(
                "thread {id} is {}: it answers nothing",
                thread.state
            )));
        }
        let to = format!("{THREAD_ASK}{id}");
        if session.stack.contains(&to) {
            return Err(CallError::range(format!(
                "ask cycle: thread {id} is already in the stack {}",
                session.stack.join(" > ")
            )));
        }
        let waiting = input.get("wait") == Some(&Value::Bool(true));
        self.place(
            &session,
            &from,
            &to,
            &request,
            waiting,
            signal,
            None,
            (self.now)(),
        )
        .await
    }

    pub fn ask_result(&self, params: Option<&Value>) -> CallResult<AskRecord> {
        self.current(&text(&record(params)?, "id")?)
    }

    pub fn ask_result_by(&self, caller: &Caller, params: Option<&Value>) -> CallResult<AskRecord> {
        let ask = self.ask_result(params)?;
        if !super::routing::can_read_ask(&self.storage, caller, &ask.id)? {
            return Err(CallError::refused(
                "source ask is private to its recipient and controllers",
            ));
        }
        Ok(ask)
    }

    pub fn answer(&self, session_id: &str, params: Option<&Value>) -> CallResult<Value> {
        let input = record(params)?;
        let id = text(&input, "id")?;
        let answer = text(&input, "answer")?;
        let ask = self.current(&id)?;
        let by = if ask.to.starts_with(THREAD_ASK) {
            let thread = self
                .storage
                .session(session_id)?
                .and_then(|session| session.thread)
                .unwrap_or_default();
            format!("{THREAD_ASK}{thread}")
        } else {
            session_agent_of(&self.storage, session_id, "")?.1
        };
        if ask.to != by {
            return Err(CallError::refused(format!(
                "only {} may answer {id}",
                ask.to
            )));
        }
        if ask.to.starts_with(THREAD_ASK) {
            self.thread_caller(session_id, &[ThreadState::Working, ThreadState::Blocked])?;
        }
        if let Some(turn) = self.storage.private_message(&id)? {
            return Err(CallError::refused(format!(
                "Reply through fleet inbox {} --file <path>",
                turn.operation
            )));
        }
        bytes_between(&answer, MAX_ASK_BYTES, "answer")?;
        let recorded = self.storage.snapshot(true, || -> CallResult<bool> {
            let recorded = self
                .storage
                .answer_ask(&id, &answer, session_id, &self.iso_now())?;
            if recorded && let Some(batch) = self.storage.review_assignment(&id)? {
                super::proofs::tracking::answer(&self.storage, &batch, &by, &answer)?;
            }
            Ok(recorded)
        })?;
        let after = self.current(&id)?;
        if recorded {
            (self.log)(&format!("ask {id} answered"));
            self.wake(&id);
        }
        Ok(json!({ "recorded": recorded, "ask": compact_ask_reply(&after, recorded) }))
    }

    pub fn question(&self, session_id: &str, params: Option<&Value>) -> CallResult<Value> {
        let (from, project, chain) = self.asker(session_id)?;
        let input = record(params)?;
        let body = text(&input, "text")?;
        bytes_between(&body, MAX_QUESTION_BYTES, "question text")?;
        let choices = options(input.get("options"))?;
        let asking = match &from {
            QuestionFrom::Thread(thread) => self.storage.thread(thread)?,
            QuestionFrom::Agent(_) => None,
        };
        let plan = match input.get("plan") {
            None | Some(Value::Null) => false,
            Some(Value::Bool(flag)) => *flag,
            Some(_) => return Err(CallError::other("plan must be a boolean")),
        };
        if plan && !asking.as_ref().is_some_and(|thread| thread.plan) {
            return Err(CallError::refused(
                "question refused: --plan is for a thread started with --plan",
            ));
        }
        if plan
            && let Some(thread) = &asking
            && let Some(order) = self.storage.open_order_of(&thread.id)?
        {
            return Err(CallError::refused(format!(
                "question refused: nobody approves the plan of order {}; write PLAN.md, then run `fleet order plan`",
                order.id
            )));
        }
        let managed = asking
            .as_ref()
            .map(|t| self.storage.mission_binding(&t.id))
            .transpose()?
            .flatten()
            .is_some();
        let coordinator = match asking.as_ref() {
            _ if plan || managed => false,
            Some(thread) => match thread.parent.as_deref() {
                Some(_) => self.storage.has_open_coordinator(thread)?,
                None => {
                    thread.kind != ThreadKind::Discussion
                        && self.storage.specialist_of(thread)?.is_some()
                }
            },
            None => false,
        };
        let for_owner = managed
            || plan
            || from == QuestionFrom::Agent(INTERLOCUTOR.to_string())
            || asking
                .as_ref()
                .is_some_and(|thread| thread.kind == ThreadKind::Discussion);
        let mut sorted = choices.clone();
        sorted.sort_by(|a, b| a.key.cmp(&b.key));
        let mut digested = json!({
            "text": body,
            "options": to_json(&sorted),
        });
        if coordinator {
            digested["coordinator"] = Value::Bool(true);
        }
        if plan {
            digested["plan"] = Value::Bool(true);
        }
        let digest = sha256_hex(&js_stringify(&digested));
        let (question, created) = self.storage.ask_question(
            &NewQuestion {
                id: ulid((self.now)()),
                from,
                project,
                chain,
                digest,
                session_id: Some(session_id.to_string()),
                text: body,
                options: choices,
                created_at: self.iso_now(),
            },
            coordinator,
            plan,
        )?;
        let question = if for_owner
            && question.status == QuestionStatus::Open
            && question.escalated_at.is_none()
            && self.storage.escalate_question(
                &question.id,
                &if plan {
                    format!("{PLAN_REVIEW}{}", question.text)
                } else {
                    question.text.clone()
                },
                None,
                &self.iso_now(),
            )? {
            self.storage.question(&question.id)?.unwrap_or(question)
        } else {
            question
        };
        if let (QuestionFrom::Thread(thread), Some(hook)) =
            (&question.from, &self.on_thread_question)
        {
            hook(thread, &question.id)?;
        }
        Ok(with_created(&question, created))
    }

    /// `answerWorker`: a coordinator's answer to a question one of its
    /// workers handed it; any other question waits for the owner.
    pub fn answer_worker(
        &self,
        session_id: &str,
        params: Option<&Value>,
    ) -> CallResult<QuestionRecord> {
        let mut input = record(params)?;
        let id = text(&input, "id")?;
        let Some(question) = self.storage.question(&id)? else {
            return Err(CallError::range(format!("unknown question {id}")));
        };
        let refused = |why: String| CallError::refused(format!("answer-worker refused: {why}"));
        let worker = match &question.from {
            QuestionFrom::Thread(worker) if question.coordinator => worker,
            _ => {
                return Err(refused(format!(
                    "question {id} is not a worker's question for its coordinator"
                )));
            }
        };
        let worker_thread = self.storage.thread(worker)?;
        let specialist = match &worker_thread {
            Some(thread) if thread.parent.is_none() => self.storage.specialist_of(thread)?,
            _ => None,
        };
        if let Some(thread) = &worker_thread
            && thread.parent.is_some()
            && !self.storage.has_open_coordinator(thread)?
        {
            return Err(refused(format!(
                "the coordinator of thread {worker} is not open; the owner or chief-of-staff answers with `fleet answer-question`"
            )));
        }
        let parent = worker_thread.and_then(|thread| thread.parent);
        let caller = self
            .storage
            .session(session_id)?
            .filter(|session| session.ended_at.is_none());
        let by = match (parent, specialist) {
            (Some(parent), _)
                if caller.as_ref().and_then(|session| session.thread.as_ref()) == Some(&parent) =>
            {
                format!("thread:{parent}")
            }
            (None, Some(specialist))
                if caller.as_ref().and_then(|session| session.agent.as_ref())
                    == Some(&specialist) =>
            {
                format!("specialist:{specialist}")
            }
            _ => {
                return Err(refused(format!(
                    "session {session_id} is not the coordinator of thread {worker}"
                )));
            }
        };
        input.remove("shows");
        input.remove("seen");
        self.answer_as(&by, Some(&Value::Object(input)))
    }

    /// The caller's pane session and its thread: the session is open and is
    /// the one the thread runs, the thread is in one of `states`.
    pub fn thread_caller(
        &self,
        session_id: &str,
        states: &[ThreadState],
    ) -> CallResult<(SessionRecord, ThreadRecord)> {
        let session = self
            .storage
            .session(session_id)?
            .filter(|session| session.kind == SessionKind::Pane && session.ended_at.is_none());
        let thread = match session
            .as_ref()
            .and_then(|session| session.thread.as_deref())
        {
            Some(id) if !id.is_empty() => self.storage.thread(id)?,
            _ => None,
        };
        match (session, thread) {
            (Some(session), Some(thread))
                if thread.session_id.as_deref() == Some(session.id.as_str())
                    && states.contains(&thread.state) =>
            {
                Ok((session, thread))
            }
            _ => Err(CallError::refused(format!(
                "session {session_id} is not the open session of a thread"
            ))),
        }
    }

    pub fn private_inbox(&self, session_id: &str, params: Option<&Value>) -> CallResult<Value> {
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Input {
            operation: String,
            reply: Option<String>,
        }
        let refused = || CallError::refused("Private message unavailable");
        let input: Input =
            serde_json::from_value(params.cloned().unwrap_or_default()).map_err(|_| refused())?;
        self.storage.snapshot(true, || {
            let (_, thread) =
                self.thread_caller(session_id, &[ThreadState::Working, ThreadState::Blocked])?;
            let db = &self.storage;
            let turn = db.agent_message(&input.operation)?.ok_or_else(refused)?;
            if thread.id != turn.thread
                || super::conversation::agent::generation(&thread) != turn.generation
                || super::conversation::agent::private_root(&thread) != turn.mission
            {
                return Err(refused());
            }
            if let Some(reply) = input.reply {
                // The text can reach the pane while the runtime reports a failure.
                if turn.received.is_none() {
                    return Err(CallError::refused(format!(
                        "Read this message first with `fleet inbox {}`, then send the reply again",
                        turn.operation
                    )));
                }
                if reply.trim().is_empty()
                    || reply.len() > 8192
                    || turn
                        .reply
                        .as_ref()
                        .is_some_and(|previous| previous != &reply)
                {
                    return Err(refused());
                }
                db.answer_agent_message(&turn.operation, &reply, now_ms())?;
                db.answer_ask(
                    &turn.wake,
                    "Answered privately",
                    session_id,
                    &self.iso_now(),
                )?;
                return Ok(json!({"answered":true}));
            }
            db.receive_agent_message(&turn.operation, now_ms())?;
            Ok(json!({"message":turn.message,"reply":turn.reply}))
        })
    }

    pub fn report_work(&self, session_id: &str, params: Option<&Value>) -> CallResult<Value> {
        use crate::storage::db::work_results::WorkUpdate;
        let bad = |why: &str| CallError::range(format!("Invalid activity report: {why}"));
        let work: WorkUpdate =
            serde_json::from_value(params.cloned().ok_or_else(|| bad("missing JSON object"))?)
                .map_err(|error| bad(&format!("malformed payload ({error})")))?;
        let text = |s: &str| !s.trim().is_empty() && s.len() <= 240 && s == clean(s);
        let now = now_ms();
        if !matches!(work.phase.as_str(), "code" | "tests" | "review" | "waiting") {
            return Err(bad("phase must be one of code, tests, review, waiting"));
        }
        if !text(&work.next_step) {
            return Err(bad(
                "nextStep must be a non-empty normalized single line up to 240 UTF-8 bytes",
            ));
        }
        if work.correction.as_deref().is_some_and(|s| !text(s)) {
            return Err(bad(
                "correction must be a non-empty normalized single line up to 240 UTF-8 bytes",
            ));
        }
        if work.dependencies.len() > 12 {
            return Err(bad("at most 12 dependencies are allowed"));
        }
        if work.phase == "waiting" && work.dependencies.is_empty() {
            return Err(bad("waiting phase requires at least one dependency"));
        }
        if let Some(s) = &work.success {
            if !text(&s.reference) || !text(&s.label) || !text(&s.revision) {
                return Err(bad(
                    "success reference, label and revision must be non-empty normalized single lines up to 240 UTF-8 bytes",
                ));
            }
            if s.completed <= 0 || s.completed > now {
                return Err(bad(
                    "success completed must be a Unix millisecond timestamp in the past",
                ));
            }
        }
        self.storage.snapshot(true, || {
            let (_, thread) =
                self.thread_caller(session_id, &[ThreadState::Working, ThreadState::Blocked])?;
            if let Some(check) = &work.success {
                let started = parse_ms(&thread.created_at)
                    .ok_or_else(|| bad("thread creation timestamp unreadable"))?;
                if check.completed < started {
                    return Err(bad("success completed predates thread creation"));
                }
            }
            let mut seen = std::collections::BTreeSet::new();
            for dep in &work.dependencies {
                if !text(&dep.reason) || !text(&dep.target) {
                    return Err(bad("each dependency target and reason must be a non-empty normalized single line up to 240 UTF-8 bytes"));
                }
                if !seen.insert((&dep.kind, &dep.target)) {
                    return Err(bad("duplicate dependency kind and target"));
                }
                match dep.kind.as_str() {
                    "agent" if dep.target == thread.id => {
                        return Err(bad("agent dependency cannot target your own thread"));
                    }
                    "agent" => {
                        let same_mission = match self.storage.thread(&dep.target)? {
                            Some(other) => {
                                super::desktop::mission(&self.storage, &thread.id)?["id"]
                                    == super::desktop::mission(&self.storage, &other.id)?["id"]
                            }
                            None => false,
                        };
                        if !same_mission {
                            return Err(bad("agent dependency target must be another thread in the same mission (use kind \"external\" for another order or thread)"));
                        }
                    }
                    "owner" => {
                        let belongs = self
                            .storage
                            .question(&dep.target)?
                            .is_some_and(|q| q.from == QuestionFrom::Thread(thread.id.clone()));
                        if !belongs {
                            return Err(bad(
                                "owner dependency target must be a question belonging to this thread",
                            ));
                        }
                    }
                    "external" => {}
                    _ => return Err(bad("dependency kind must be one of agent, owner, external")),
                }
            }
            self.storage.replace_work(&thread.id, &work, now)?;
            Ok(json!({"thread":thread.id,"observed":now}))
        })
    }

    /// `note`: the caller's own thread keeps a one-line progress note, or
    /// clears it with `clear`. Refused unless the caller is the open session of
    /// a working or blocked thread; the note is always that thread's.
    pub fn note(&self, session_id: &str, params: Option<&Value>) -> CallResult<Value> {
        let params = record(params)?;
        let (_, thread) = self
            .thread_caller(session_id, &[ThreadState::Working, ThreadState::Blocked])
            .map_err(|error| CallError::refused(format!("note refused: {}", error.message())))?;
        if params.get("clear") == Some(&Value::Bool(true)) {
            if params.contains_key("text") {
                return Err(CallError::other("give a note or clear, not both"));
            }
            self.storage.set_thread_note(&thread.id, None)?;
            return Ok(json!({ "thread": thread.id, "note": null }));
        }
        let note = clean(&text(&params, "text")?);
        if note.is_empty() {
            return Err(CallError::range("a note cannot be empty"));
        }
        let length = note.chars().count();
        if length > MAX_NOTE_CHARS {
            return Err(CallError::range(format!(
                "a note is at most {MAX_NOTE_CHARS} characters, this one has {length}"
            )));
        }
        let at = iso_string((self.now)());
        self.storage
            .set_thread_note(&thread.id, Some((&note, &at)))?;
        Ok(json!({ "thread": thread.id, "note": note, "at": at }))
    }

    /// `withdrawQuestion`: a thread takes back one of its own open questions.
    pub fn withdraw_question(
        &self,
        session_id: &str,
        params: Option<&Value>,
    ) -> CallResult<QuestionRecord> {
        let id = text(&record(params)?, "id")?;
        let (_, thread) = self.own_question(session_id, &id, "withdraw-question")?;
        let changed = self.storage.withdraw_question(&id)?;
        self.settled(&thread.id, &id, changed)
    }

    /// The question `id` of the caller's own thread, for `verb`: refused
    /// unless the caller is that thread's open session and the question is
    /// not a breaker's.
    fn own_question(
        &self,
        session_id: &str,
        id: &str,
        verb: &str,
    ) -> CallResult<(QuestionRecord, ThreadRecord)> {
        let Some(question) = self.storage.question(id)? else {
            return Err(CallError::range(format!("unknown question {id}")));
        };
        let refused = |why: String| CallError::refused(format!("{verb} refused: {why}"));
        let (_, thread) = self
            .thread_caller(
                session_id,
                &[
                    ThreadState::Working,
                    ThreadState::Blocked,
                    ThreadState::Sleeping,
                ],
            )
            .map_err(|error| refused(error.message().to_string()))?;
        if question.from != QuestionFrom::Thread(thread.id.clone()) {
            return Err(refused(format!(
                "question {id} is not a question of thread {}",
                thread.id
            )));
        }
        if self
            .storage
            .question_chain(id)?
            .is_some_and(|chain| chain.starts_with("breaker:") || chain.starts_with("relay:"))
        {
            return Err(refused(format!("question {id} is the owner's to answer")));
        }
        Ok((question, thread))
    }

    /// After a conditional change of the question `id`: its status when
    /// nothing changed, else the thread settles and the question is read
    /// back.
    fn settled(&self, thread: &str, id: &str, changed: bool) -> CallResult<QuestionRecord> {
        let gone = || CallError::other(format!("question {id} is gone"));
        if !changed {
            let question = self.storage.question(id)?.ok_or_else(gone)?;
            return Err(CallError::other(format!(
                "question {id} is {}",
                question.status
            )));
        }
        if let Some(hook) = &self.on_thread_question {
            hook(thread, id)?;
        }
        self.storage.question(id)?.ok_or_else(gone)
    }

    /// The owner's answer, from their shell.
    pub fn answer_question(&self, params: Option<&Value>) -> CallResult<QuestionRecord> {
        self.answer_as("owner", params)
    }

    /// An answer by the verified `caller`, recorded as who it is.
    pub fn answer_by(&self, caller: &Caller, params: Option<&Value>) -> CallResult<QuestionRecord> {
        let by = actor_label(&actor(
            &self.storage,
            caller,
            "answer-question",
            "answers a question",
        )?);
        self.answer_as(&by, params)
    }

    /// `escalate`: an open question handed to the owner with its rephrasing
    /// and a required option key or free-text recommendation.
    pub fn escalate(&self, params: Option<&Value>) -> CallResult<QuestionRecord> {
        let input = record(params)?;
        let id = text(&input, "id")?;
        let body = text(&input, "text")?;
        bytes_between(&body, MAX_ESCALATION_BYTES, "escalation text")?;
        let recommend = optional_text(&input, "recommend")?;
        let recommend_text = optional_text(&input, "recommendText")?;
        let Some(question) = self.storage.question(&id)? else {
            return Err(CallError::range(format!("unknown question {id}")));
        };
        if question.status != QuestionStatus::Open {
            return Err(CallError::other(format!("question {id} is not open")));
        }
        if recommend.is_some() == recommend_text.is_some() {
            return Err(CallError::range(
                "escalate needs exactly one of --recommend or --recommend-text",
            ));
        }
        if let Some(advice) = &recommend_text {
            bytes_between(advice, MAX_ESCALATION_BYTES, "recommendation text")?;
            // Advice the board cannot show would be accepted unseen.
            if !crate::board::json::shows_advice(advice) {
                return Err(CallError::range(
                    "recommendation text must be visible, with no hidden characters",
                ));
            }
        }
        if let Some(key) = &recommend {
            if question.options.is_empty() {
                return Err(CallError::range(format!(
                    "question {id} has no options to recommend"
                )));
            }
            if !question.options.iter().any(|option| &option.key == key) {
                return Err(CallError::range(format!(
                    "recommend must be one of the options of question {id}: {}",
                    question
                        .options
                        .iter()
                        .map(|option| option.key.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                )));
            }
        }
        if !self.storage.escalate_question_with_recommendation(
            &id,
            &body,
            recommend.as_deref(),
            recommend_text.as_deref(),
            &self.iso_now(),
        )? {
            return Err(CallError::other(format!("question {id} is not open")));
        }
        self.storage
            .question(&id)?
            .ok_or_else(|| CallError::other(format!("question {id} is gone")))
    }

    fn answer_as(&self, by: &str, params: Option<&Value>) -> CallResult<QuestionRecord> {
        let input = record(params)?;
        let id = text(&input, "id")?;
        let key = optional_text(&input, "key")?;
        let answer_text = optional_text(&input, "text")?;
        let Some(question) = self.storage.question(&id)? else {
            return Err(CallError::range(format!("unknown question {id}")));
        };
        // Reuse the preflight read for the journal. A second chain lookup
        // after committing the answer could prevent the thread wake-up.
        let chain = if by == "owner" {
            None
        } else {
            self.storage.question_chain(&id)?
        };
        if chain
            .as_deref()
            .is_some_and(|chain| chain.starts_with("ticket:"))
        {
            return Err(CallError::refused(format!(
                "answer-question refused: question {id} authorizes a Linear start; only the owner answers it"
            )));
        }
        if let QuestionFrom::Thread(thread) = &question.from
            && by == format!("thread:{thread}")
        {
            return Err(CallError::refused(format!(
                "answer-question refused: question {id} is thread {thread}'s own; the owner or the interlocutor answers it"
            )));
        }
        if let QuestionFrom::Agent(agent) = &question.from
            && by == format!("specialist:{agent}")
        {
            return Err(CallError::refused(format!(
                "answer-question refused: question {id} is specialist {agent}'s own; the owner or the interlocutor answers it"
            )));
        }
        if by != "owner"
            && let QuestionFrom::Thread(thread) = &question.from
            && self.storage.mission_binding(thread)?.is_some()
        {
            return Err(CallError::refused(
                "Only the owner can answer a managed mission question.",
            ));
        }
        if by != "owner" && self.storage.is_plan_question(&id)? {
            return Err(CallError::refused(format!(
                "answer-question refused: question {id} is a plan review; only the owner answers it"
            )));
        }
        if self.storage.membership(&id)?.is_some_and(|g| {
            g.active
                && g.definition
                    .members
                    .iter()
                    .any(|m| m.id == id && m.mode == "multiple")
        }) {
            return Err(CallError::range(
                "Answer this multiple-choice decision in Fleet Desktop. To return to individual answers, use fleet escalate with a changed question text",
            ));
        }
        check_answer(
            &question,
            "answer-question",
            key.as_deref(),
            answer_text.as_deref(),
        )?;
        if let Some(seen) = optional_text(&input, "seen")?
            && seen != question_seen(&question)
        {
            return Err(CallError::other(format!(
                "question {id} changed since you opened it; open it again"
            )));
        }
        if let Some(shows) = optional_text(&input, "shows")? {
            let line = match &key {
                Some(key) => question
                    .options
                    .iter()
                    .find(|option| &option.key == key)
                    .and_then(|option| option_shows(&question, option)),
                None => question_shows(&question),
            }
            .filter(|_| {
                answer_text
                    .as_ref()
                    .is_none_or(|text| shown(text.clone()).is_some())
            });
            check_shows(&format!("question {id}"), line, &shows)?;
        }
        let answer = QuestionAnswer {
            key,
            text: answer_text,
            at: self.iso_now(),
        };
        if !self.storage.answer_question_by(&id, &answer, by)? {
            let status = self.storage.question(&id)?.map_or_else(
                || "gone".to_string(),
                |question| question.status.to_string(),
            );
            return Err(CallError::other(format!("question {id} is {status}")));
        }
        let Some(answered) = self.storage.question(&id)? else {
            return Err(CallError::other(format!("question {id} is gone")));
        };
        if by == "interlocutor" && !matches!(chain.as_deref(), Some("watchdog" | "failed-group")) {
            let thread = match &answered.from {
                QuestionFrom::Thread(t) => Some(t.as_str()),
                QuestionFrom::Agent(_) => None,
            };
            let _ = self.storage.record_autonomous(
                "question",
                &id,
                "answered",
                thread,
                "Question réglée par Fleet",
            );
        }
        if let (QuestionFrom::Thread(thread), Some(hook)) = (&answered.from, &self.on_thread_answer)
        {
            hook(thread, &answered)?;
        }
        Ok(answered)
    }

    pub fn context(&self, caller: &Caller, params: Option<&Value>) -> CallResult<Value> {
        self.context_view(caller, params, false)
    }

    pub fn context_view(
        &self,
        caller: &Caller,
        params: Option<&Value>,
        with_totals: bool,
    ) -> CallResult<Value> {
        let slug = optional_text(&record(params)?, "project")?;
        let project = match &slug {
            Some(slug) => match self.project(slug) {
                Some(project) => Some(project),
                None => return Err(CallError::range(format!("unknown project {slug}"))),
            },
            None => None,
        };
        self.expire()?;
        self.storage.expire_proposals(&self.iso_now())?;
        let mut listed = Vec::new();
        let mut names = Vec::new();
        for agent in self
            .fleet
            .agents
            .iter()
            .filter(|agent| slug.is_none() || agent.project == slug)
        {
            let tick = self.storage.last_tick(&agent.name)?;
            names.push(agent.name.clone());
            let mut entry = json!({
                "name": agent.name,
                "project": agent.project,
                "lastTick": tick.map(|tick| json!({
                    "id": tick.tick.id,
                    "trigger": tick.tick.trigger,
                    "slot": tick.tick.slot,
                    "admittedAt": tick.tick.admitted_at,
                    "outcome": to_json(&tick.outcome),
                    "endedAt": tick.ended_at,
                })),
            });
            if let Some(specialist) = &agent.specialist {
                entry["specialist"] = json!({
                    "repos": specialist.repos,
                    "routing": specialist.routing,
                });
            }
            listed.push(entry);
        }
        let session = match caller {
            Caller::Session { session_id } => self.storage.session(session_id)?,
            _ => None,
        };
        let mut view = Map::new();
        view.insert("paused".into(), Value::Bool(self.storage.paused()?));
        view.insert(
            "project".into(),
            project.map_or(Value::Null, |project| {
                json!({
                    "slug": project.slug,
                    "goal": project.goal,
                    "dir": project.dir,
                    "repos": project.repos,
                })
            }),
        );
        if slug.is_none() {
            view.insert(
                "projects".into(),
                Value::Array(
                    self.fleet
                        .projects
                        .snapshot()
                        .iter()
                        .map(|entry| {
                            json!({
                                "slug": entry.slug,
                                "goal": entry.goal,
                                "repos": entry.repos,
                            })
                        })
                        .collect(),
                ),
            );
        }
        view.insert("agents".into(), Value::Array(listed));
        // Specialists are consultants (ADR 0028): this names who knows
        // which repo, as advice. It never refuses a start.
        view.insert(
            "consultants".into(),
            Value::Array(
                self.fleet
                    .agents
                    .iter()
                    .filter(|agent| slug.is_none() || agent.project == slug)
                    .filter_map(|agent| {
                        let specialist = agent.specialist.as_ref()?;
                        Some(json!({
                            "agent": agent.name,
                            "repos": specialist.repos,
                            "routing": specialist.routing,
                            "advice": format!(
                                "optional: ask `fleet ask {}`; you may also start the thread yourself",
                                agent.name
                            ),
                        }))
                    })
                    .collect(),
            ),
        );
        let ask_scope = slug.as_ref().map(|_| names.as_slice());
        let asks = self.storage.open_asks(ask_scope, i64::MAX)?;
        let mut visible = Vec::new();
        for ask in asks {
            if super::routing::can_read_ask(&self.storage, caller, &ask.id)? {
                visible.push(ask);
            }
        }
        visible.truncate(LIST_LIMIT as usize);
        view.insert("asks".into(), to_json(&visible));
        view.insert(
            "questions".into(),
            Value::Array(
                self.storage
                    .open_questions(slug.as_deref(), LIST_LIMIT)?
                    .iter()
                    .map(question_view)
                    .collect(),
            ),
        );
        view.insert(
            "proposals".into(),
            Value::Array(
                self.storage
                    .decision_queue(slug.as_deref(), LIST_LIMIT)?
                    .iter()
                    .map(|proposal| listed_proposal(&self.storage, caller, proposal))
                    .collect::<CallResult<_>>()?,
            ),
        );
        let live = self.storage.live_threads(slug.as_deref(), LIST_LIMIT)?;
        if with_totals {
            view.insert(
                "indexTotals".into(),
                json!({
                    "threads": live.total,
                    "questions": self.storage.open_question_count(slug.as_deref())?,
                }),
            );
        }
        let threads = live
            .items
            .iter()
            .map(|thread| thread_view(&self.storage, thread))
            .collect::<CallResult<Vec<_>>>()?;
        view.insert("threads".into(), Value::Array(threads));
        view.insert(
            "tickets".into(),
            Value::Array(super::linear::ticket_views(&self.storage, slug.as_deref())?),
        );
        view.insert(
            "reviews".into(),
            self.reviews
                .as_ref()
                .and_then(|reviews| reviews())
                .map_or(Value::Null, |watch| to_json(&watch)),
        );
        view.insert(
            "prReviews".into(),
            self.pr_reviews
                .as_ref()
                .and_then(|reviews| reviews())
                .map_or(Value::Null, |records| to_json(&records)),
        );
        view.insert(
            "reviewFollowups".into(),
            Value::Array(self.review_followup_views(slug.as_deref())?),
        );
        if let Some(routines) = self.routines.as_ref().and_then(|routines| routines()) {
            view.insert("routines".into(), to_json(&routines));
        }
        view.insert(
            "handovers".into(),
            Value::Array(self.handover_views(caller, slug.as_deref())?),
        );
        view.insert("self".into(), self.self_view(session.as_ref())?);
        Ok(Value::Object(view))
    }

    /// Open PR review follow-ups (both Slack and local `fleet review` requests),
    /// filtered to `project` when one is given.
    fn review_followup_views(&self, project: Option<&str>) -> CallResult<Vec<Value>> {
        let mut views = Vec::new();
        for row in self.storage.open_review_followups()? {
            let thread = self.storage.thread(&row.thread)?;
            if let Some(project) = project
                && thread
                    .as_ref()
                    .is_none_or(|thread| thread.project != project)
            {
                continue;
            }
            let slack = !row.channel.is_empty();
            views.push(json!({
                "repo": row.repo,
                "number": row.number,
                "url": format!("https://github.com/{}/pull/{}", row.repo, row.number),
                "thread": row.thread,
                "project": thread.map(|thread| thread.project),
                "source": if slack { "slack" } else { "local" },
                "channel": slack.then_some(row.channel),
                "rootTs": slack.then_some(row.root_ts),
                "head": row.head,
                "verifiedHead": row.verified_head,
                "verifiedAt": iso_string(row.verified_at),
                "lastEventAt": iso_string(row.last_event_at),
                "runs": row.runs,
            }));
            if views.len() >= LIST_LIMIT as usize {
                break;
            }
        }
        Ok(views)
    }

    /// The handovers waiting and those ended in the last 24 hours, for the
    /// threads the caller may read, in `project` when one is given.
    fn handover_views(&self, caller: &Caller, project: Option<&str>) -> CallResult<Vec<Value>> {
        let mut rows = self.storage.waiting_handovers()?;
        rows.extend(
            self.storage
                .ended_handovers((self.now)() - ENDED_HANDOVERS_MS)?,
        );
        let mut views = Vec::new();
        for row in rows {
            if let Some(project) = project
                && self
                    .storage
                    .thread(&row.thread)?
                    .is_none_or(|thread| thread.project != project)
            {
                continue;
            }
            if !super::routing::can_read_thread(&self.storage, caller, &row.thread)? {
                continue;
            }
            views.push(json!({
                "id": row.id,
                "thread": row.thread,
                "by": row.author_label(),
                "state": row.state,
                "waitsOn": row.waits_on,
                "expiresAt": row.expires_at,
                "error": row.error,
            }));
        }
        views.truncate(LIST_LIMIT as usize);
        Ok(views)
    }

    fn self_view(&self, session: Option<&SessionRecord>) -> CallResult<Value> {
        let Some(session) = session else {
            return Ok(Value::Null);
        };
        let agent = session.agent.as_deref().filter(|agent| !agent.is_empty());
        let thread_id = session.thread.as_deref().filter(|id| !id.is_empty());
        let mut view = Map::new();
        view.insert("session".into(), json!(session.id));
        view.insert("agent".into(), json!(session.agent));
        let since = iso_string((self.now)() - SENT_ASKS_MS);
        view.insert(
            "asks".into(),
            match (agent, thread_id) {
                (Some(agent), _) => to_json(&self.storage.recent_asks_from(
                    agent,
                    &since,
                    SELF_LIST_LIMIT,
                )?),
                (None, Some(thread)) => to_json(&self.storage.recent_asks_from_thread(
                    thread,
                    &since,
                    SELF_LIST_LIMIT,
                )?),
                (None, None) => json!([]),
            },
        );
        let questions = match (agent, thread_id) {
            (Some(agent), _) => to_json(&self.storage.recent_questions_from(
                agent,
                &since,
                SELF_LIST_LIMIT,
            )?),
            (None, Some(thread)) => to_json(&self.storage.recent_questions_from_thread(
                thread,
                &since,
                SELF_LIST_LIMIT,
            )?),
            (None, None) => json!([]),
        };
        view.insert("questions".into(), questions);
        view.insert(
            "proposals".into(),
            match agent {
                Some(agent) => to_json(&self.storage.recent_proposals_from(
                    agent,
                    &since,
                    SELF_LIST_LIMIT,
                )?),
                None => json!([]),
            },
        );
        view.insert(
            "memory".into(),
            match agent {
                Some(agent) => self.memory_of(agent)?,
                None => Value::Null,
            },
        );
        if let Some(Value::Object(thread)) = self.thread_of(thread_id)? {
            view.insert("thread".into(), Value::Object(thread));
        }
        if let Some(thread) = thread_id {
            // Its workers in every project: a project's context lists only its own.
            let mut workers = Vec::new();
            if self
                .storage
                .thread(thread)?
                .is_some_and(|t| !matches!(t.state, ThreadState::Resolved | ThreadState::Failed))
            {
                for child in self.storage.thread_children(thread)? {
                    if !matches!(child.state, ThreadState::Resolved | ThreadState::Failed) {
                        workers.push(thread_view(&self.storage, &child)?);
                    }
                }
            }
            view.insert("workers".into(), Value::Array(workers));
        }
        Ok(Value::Object(view))
    }

    pub fn release(&self) {
        let notifies: Vec<_> = self
            .waiters
            .borrow()
            .values()
            .flat_map(|list| list.iter().map(|(_, notify)| Rc::clone(notify)))
            .collect();
        for notify in notifies {
            notify.notify_one();
        }
    }
}
