use super::asks::{MAX_ASK_BYTES, bytes_between, record, text, thread_of_ref, to_json};
use super::exchange::{Actor, INTERLOCUTOR, actor, actor_label, owner_or_chief, owner_or_pane};
use super::socket::{CallError, CallResult};
use crate::json::sha256_hex;
use crate::peer::caller::Caller;
use crate::storage::db::{
    SessionKind, SourceEvent, Storage, Subscription, THREAD_ASK, ThreadRecord, ThreadState,
};
use crate::time::{iso_string, now_ms};
use serde_json::{Value, json};

pub fn trusted_reader(storage: &Storage, caller: &Caller) -> CallResult<bool> {
    Ok(match caller {
        Caller::Owner => true,
        Caller::Session { session_id } => storage.session(session_id)?.is_some_and(|session| {
            session.ended_at.is_none()
                && session.agent.as_deref() == Some(super::exchange::INTERLOCUTOR)
        }),
        Caller::Unknown { .. } => false,
    })
}

pub fn can_read_thread(storage: &Storage, caller: &Caller, id: &str) -> CallResult<bool> {
    if trusted_reader(storage, caller)? {
        return Ok(true);
    }
    let Some(thread) = storage.thread(id)? else {
        return Ok(false);
    };
    match controls_thread(storage, caller, &thread) {
        Ok(()) => Ok(true),
        Err(CallError::Storage(error)) => Err(CallError::Storage(error)),
        Err(_) => Ok(false),
    }
}

/// A source ask is read by who reads its recipient thread; a thread's ask by
/// who reads the asking thread or, sent to a thread, that thread, and, sent
/// to an agent, by that agent's open sessions.
pub fn can_read_ask(storage: &Storage, caller: &Caller, id: &str) -> CallResult<bool> {
    if let Some(thread) = storage.source_ask_thread(id)? {
        return can_read_thread(storage, caller, &thread);
    }
    let Some(ask) = storage.ask(id)? else {
        return Ok(true);
    };
    let Some(asking) = ask.from.strip_prefix(THREAD_ASK) else {
        return Ok(true);
    };
    if can_read_thread(storage, caller, asking)? {
        return Ok(true);
    }
    match ask.to.strip_prefix(THREAD_ASK) {
        Some(asked) => can_read_thread(storage, caller, asked),
        None => Ok(match caller {
            Caller::Session { session_id } => storage.session(session_id)?.is_some_and(|session| {
                session.ended_at.is_none() && session.agent.as_deref() == Some(ask.to.as_str())
            }),
            _ => false,
        }),
    }
}

pub fn source_id(source: &str, key: &str, generation: &str) -> String {
    format!(
        "e{}",
        sha256_hex(&json!([source, key, generation]).to_string())
    )
}

pub fn controls_thread(
    storage: &Storage,
    caller: &Caller,
    target: &ThreadRecord,
) -> CallResult<()> {
    if let Caller::Session { session_id } = caller
        && target.session_id.as_deref() == Some(session_id)
        && storage.session(session_id)?.is_some_and(|session| {
            session.ended_at.is_none() && session.thread.as_deref() == Some(&target.id)
        })
        && matches!(target.state, ThreadState::Working | ThreadState::Blocked)
    {
        return Ok(());
    }
    if actor_controls(
        storage,
        &actor(storage, caller, "thread control", "controls this thread")?,
        target,
    )? {
        return Ok(());
    }
    Err(CallError::refused(
        "thread control refused: only its current session, its coordinator, its specialist or the owner controls a thread",
    ))
}

/// Whether an actor controls a thread: the owner and the chief-of-staff any
/// thread, a coordinator its own workers, a specialist the threads its
/// sessions started.
pub fn actor_controls(storage: &Storage, actor: &Actor, target: &ThreadRecord) -> CallResult<bool> {
    Ok(match actor {
        Actor::Owner | Actor::Exchange(_) => true,
        Actor::Coordinator { thread, .. } => target.parent.as_deref() == Some(thread),
        Actor::Specialist { agent, .. } => storage.specialist_of(target)?.as_ref() == Some(agent),
    })
}

pub(super) fn check_resolve_target(
    storage: &Storage,
    actor: &Actor,
    target: &ThreadRecord,
) -> CallResult<()> {
    if actor_controls(storage, actor, target)? {
        return Ok(());
    }
    let (who, what) = match actor {
        Actor::Coordinator { thread, .. } => (format!("coordinator {thread}"), "its workers"),
        Actor::Specialist { agent, .. } => {
            (format!("specialist {agent}"), "the threads it started")
        }
        Actor::Owner | Actor::Exchange(_) => return Ok(()),
    };
    Err(CallError::refused(format!(
        "thread resolve refused: {who} resolves only {what}; ask chief-of-staff or the owner with `fleet question`"
    )))
}

pub fn subscription(
    storage: &Storage,
    caller: &Caller,
    params: Option<&Value>,
    following: bool,
) -> CallResult<Value> {
    let input = record(params)?;
    if input
        .keys()
        .any(|key| !["id", "source", "key"].contains(&key.as_str()))
    {
        return Err(CallError::range(
            "thread follow/handback takes only id, source and key",
        ));
    }
    let thread = thread_of_ref(storage, &text(&input, "id")?)?;
    controls_thread(storage, caller, &thread)?;
    if !matches!(
        thread.state,
        ThreadState::Working | ThreadState::Blocked | ThreadState::Sleeping
    ) {
        return Err(CallError::range("only active threads follow a source"));
    }
    let source = text(&input, "source")?;
    let key = text(&input, "key")?;
    if !["slack", "github", "linear"].contains(&source.as_str()) {
        return Err(CallError::range("source must be slack, github or linear"));
    }
    bytes_between(&key, 1024, "source key")?;
    if key.chars().any(char::is_control) || key.trim().is_empty() {
        return Err(CallError::range(
            "source key must be nonempty and contain no control characters",
        ));
    }
    if source == "slack" {
        let (channel, root) = key
            .split_once(':')
            .ok_or_else(|| CallError::range("Slack key must be channel:root-timestamp"))?;
        if !crate::config::schema::is_slack_conversation(channel)
            || root.is_empty()
            || root.chars().any(|c| !c.is_ascii_digit() && c != '.')
        {
            return Err(CallError::range("Slack key must be channel:root-timestamp"));
        }
        if !owner_or_pane(storage, caller, "thread follow")? {
            if storage.slack_inbox(channel, root)?.is_some() {
                return Err(CallError::refused(
                    "only the owner or chief-of-staff binds a chief conversation to a Fleet thread",
                ));
            }
            if !trusted_reader(storage, caller)?
                && !storage.slack_post(channel, root)?.is_some_and(|post| {
                    post.thread.as_deref() == Some(&thread.id)
                        && post.kind != crate::storage::db::SlackKind::Question
                })
            {
                return Err(CallError::refused(
                    "Slack follow refused: the source root is not linked to this thread",
                ));
            }
        }
    }
    let sub = Subscription {
        thread: thread.id,
        source,
        key,
        following,
    };
    storage.set_subscription(&sub)?;
    Ok(to_json(&sub))
}

pub fn owner_reply(
    storage: &Storage,
    channel: &str,
    root: &str,
    ts: &str,
    body: &str,
    implicit: Option<&str>,
    at: &str,
) -> CallResult<usize> {
    bytes_between(body, MAX_ASK_BYTES, "owner request")?;
    let key = format!("{channel}:{root}");
    let targets = storage.subscribers("slack", &key, implicit)?;
    let event = SourceEvent {
        id: source_id("slack", &key, ts),
        source: "slack".into(),
        key,
        generation: ts.into(),
        text: body.into(),
        mode: "auto".into(),
        state: "done".into(),
        policy_version: 1,
        created_at: at.into(),
        decision: Some("owner pass-through".into()),
    };
    storage.record_source_event(&event, &targets, Some("owner"))?;
    Ok(storage.source_links(Some(&event.id), None)?.len())
}

const STEER_REFUSED: &str = "thread steer refused: only the owner, chief-of-staff, the specialist that started the thread or its coordinator steers it";

pub fn steer(storage: &Storage, caller: &Caller, params: Option<&Value>) -> CallResult<Value> {
    let (from, decision, controller) =
        match owner_or_chief(storage, caller, "thread steer", "steers it") {
            Ok(actor)
                if actor != "owner"
                    && storage
                        .session(&actor)?
                        .is_some_and(|session| session.kind != SessionKind::Pane) =>
            {
                let from_desktop = storage.session(&actor)?.is_some_and(|session| {
                    session
                        .chain
                        .as_deref()
                        .is_some_and(|chain| chain.starts_with(super::exchange::DESKTOP_CHAIN))
                });
                (
                    INTERLOCUTOR.to_string(),
                    if from_desktop {
                        "chief steer from the owner's Desktop message".to_string()
                    } else {
                        "chief steer from the owner's Slack message".to_string()
                    },
                    None,
                )
            }
            Ok(_) => ("owner".to_string(), "owner steer".to_string(), None),
            Err(CallError::Refused(_)) => match actor(storage, caller, "thread steer", "steers it")
            {
                Ok(actor @ (Actor::Coordinator { .. } | Actor::Specialist { .. })) => {
                    let from = actor_label(&actor);
                    let decision = format!("{from} steer");
                    (from, decision, Some(actor))
                }
                Ok(_) | Err(CallError::Refused(_)) => {
                    return Err(CallError::refused(STEER_REFUSED));
                }
                Err(error) => return Err(error),
            },
            Err(error) => return Err(error),
        };
    if from != "owner" && storage.paused()? {
        return Err(CallError::other("fleet is paused"));
    }
    let input = record(params)?;
    if input
        .keys()
        .any(|key| !["id", "request"].contains(&key.as_str()))
    {
        return Err(CallError::range("thread steer takes only id and request"));
    }
    let thread = thread_of_ref(storage, &text(&input, "id")?)?;
    if let Some(actor) = &controller
        && !actor_controls(storage, actor, &thread)?
    {
        return Err(CallError::refused(STEER_REFUSED));
    }
    if !matches!(
        thread.state,
        ThreadState::Working | ThreadState::Blocked | ThreadState::Sleeping
    ) {
        return Err(CallError::range("only active threads receive steering"));
    }
    let request = text(&input, "request")?;
    bytes_between(&request, MAX_ASK_BYTES, "owner request")?;
    let generation = crate::ids::ulid(now_ms());
    let event = SourceEvent {
        id: source_id("owner", &thread.id, &generation),
        source: "owner".into(),
        key: thread.id.clone(),
        generation,
        text: request,
        mode: "auto".into(),
        state: "done".into(),
        policy_version: 1,
        created_at: iso_string(now_ms()),
        decision: Some(decision),
    };
    storage.record_source_event(&event, &[thread.id], Some(from.as_str()))?;
    Ok(json!({ "event": event.id, "queued": true }))
}

fn is_active_agent(storage: &Storage, caller: &Caller, agent: &str) -> CallResult<bool> {
    Ok(match caller {
        Caller::Session { session_id } => storage.session(session_id)?.is_some_and(|session| {
            session.ended_at.is_none() && session.agent.as_deref() == Some(agent)
        }),
        _ => false,
    })
}

pub fn can_read_proposal(
    storage: &Storage,
    caller: &Caller,
    proposal: &crate::storage::db::ProposalRecord,
) -> CallResult<bool> {
    if trusted_reader(storage, caller)? {
        return Ok(true);
    }
    if storage.thread(&proposal.agent)?.is_some()
        && can_read_thread(storage, caller, &proposal.agent)?
    {
        return Ok(true);
    }
    is_active_agent(storage, caller, &proposal.agent)
}

/// Whether a list shows this caller what the proposal would run: to who may
/// recall it, and to who may decide it, since a decision is on the arguments.
/// Every other session sees that it waits, not what it holds.
pub fn sees_arguments(
    storage: &Storage,
    caller: &Caller,
    proposal: &crate::storage::db::ProposalRecord,
) -> CallResult<bool> {
    if can_read_proposal(storage, caller, proposal)? {
        return Ok(true);
    }
    match super::proposals::check_decides(storage, caller, proposal, "context") {
        Ok(()) => Ok(true),
        Err(CallError::Storage(error)) => Err(CallError::Storage(error)),
        Err(_) => Ok(false),
    }
}

/// The same rule for the message Fleet writes to a thread, whose session may
/// not exist yet.
pub(super) fn thread_sees_arguments(
    storage: &Storage,
    thread: &str,
    proposal: &crate::storage::db::ProposalRecord,
) -> CallResult<bool> {
    if proposal.agent == thread {
        return Ok(true);
    }
    if let Some(author) = storage.thread(&proposal.agent)?
        && author.parent.as_deref() == Some(thread)
    {
        return Ok(true);
    }
    let Some(record) = storage.thread(thread)? else {
        return Ok(false);
    };
    let coordinates = record.parent.is_none() && storage.specialist_of(&record)?.is_none();
    Ok(coordinates && !super::proposals::above_coordinators(proposal))
}

/// An open question is readable by the owner and by any open session; a
/// closed one only by its author and controllers.
pub fn can_read_question(
    storage: &Storage,
    caller: &Caller,
    question: &crate::storage::db::QuestionRecord,
) -> CallResult<bool> {
    if trusted_reader(storage, caller)? {
        return Ok(true);
    }
    if question.status == crate::storage::db::QuestionStatus::Open
        && let Caller::Session { session_id } = caller
        && storage
            .session(session_id)?
            .is_some_and(|session| session.ended_at.is_none())
    {
        return Ok(true);
    }
    match &question.from {
        crate::storage::db::QuestionFrom::Thread(thread) => {
            can_read_thread(storage, caller, thread)
        }
        crate::storage::db::QuestionFrom::Agent(agent) => is_active_agent(storage, caller, agent),
    }
}

pub fn recall(
    storage: &Storage,
    caller: &Caller,
    params: Option<&Value>,
) -> CallResult<Option<Value>> {
    let input = record(params)?;
    let event = input.get("event").and_then(Value::as_str);
    let thread = input.get("thread").and_then(Value::as_str);
    let proposal = input.get("proposal").and_then(Value::as_str);
    let question = input.get("question").and_then(Value::as_str);
    let supplied = ["event", "thread", "proposal", "question"]
        .iter()
        .filter(|key| input.contains_key(**key))
        .count();
    if supplied == 0 {
        return Ok(None);
    }
    let chosen = usize::from(event.is_some())
        + usize::from(thread.is_some())
        + usize::from(proposal.is_some())
        + usize::from(question.is_some());
    if input
        .keys()
        .any(|key| !["event", "thread", "proposal", "question"].contains(&key.as_str()))
        || supplied != 1
        || chosen != 1
    {
        return Err(CallError::range(
            "context takes one of project, thread, event, proposal or question",
        ));
    }
    if let Some(id) = proposal {
        if matches!(caller, Caller::Unknown { .. }) {
            return Err(CallError::refused(
                "proposal recall is private to its author and controllers",
            ));
        }
        storage.expire_proposals(&iso_string(now_ms()))?;
        let record = storage.proposal(id)?;
        let allowed = match &record {
            Some(record) => can_read_proposal(storage, caller, record)?,
            None => trusted_reader(storage, caller)?,
        };
        if !allowed {
            return Err(CallError::refused(
                "proposal recall is private to its author and controllers",
            ));
        }
        let Some(record) = record else {
            return Err(CallError::range(format!("unknown proposal {id}")));
        };
        return Ok(Some(json!({
            "proposal": super::asks::proposal_view(&record),
        })));
    }
    if let Some(id) = question {
        if matches!(caller, Caller::Unknown { .. }) {
            return Err(CallError::refused(
                "question recall is private to its author and controllers",
            ));
        }
        let record = storage.question(id)?;
        let allowed = match &record {
            Some(record) => can_read_question(storage, caller, record)?,
            None => trusted_reader(storage, caller)?,
        };
        if !allowed {
            return Err(CallError::refused(
                "question recall is private to its author and controllers",
            ));
        }
        let Some(record) = record else {
            return Err(CallError::range(format!("unknown question {id}")));
        };
        let mut view = super::asks::question_view(&record);
        view["seen"] = json!(super::shows::question_seen(&record));
        super::decisions::annotate(storage, &record, &mut view)?;
        return Ok(Some(json!({"question":view})));
    }
    if let Some(id) = event {
        let event = storage
            .source_event(id)?
            .ok_or_else(|| CallError::range(format!("unknown source event {id}")))?;
        let mut links = storage.source_links(Some(id), None)?;
        let owner = event
            .decision
            .as_deref()
            .and_then(|decision| serde_json::from_str::<Value>(decision).ok())
            .and_then(|decision| decision["ownedBy"].as_str().map(str::to_string));
        let mut allowed = trusted_reader(storage, caller)?;
        for target in links
            .iter()
            .filter_map(|link| link["thread"].as_str())
            .chain(owner.as_deref())
        {
            allowed |= can_read_thread(storage, caller, target)?;
        }
        if !allowed {
            return Err(CallError::refused(
                "source event is private to its recipients and controllers",
            ));
        }
        if let Some(owner) = owner {
            links.push(json!({"event":id,"thread":owner,"session":storage.thread(&owner)?.and_then(|thread|thread.session_id),"delivery":"source-owned wake"}));
        }
        let sessions:Vec<Value>=links.iter().filter_map(|link|link["thread"].as_str()).map(|thread| {
            storage.thread_sessions(thread).map(|sessions|json!({"thread":thread,"sessions":sessions.iter().rev().take(20).map(|session|json!({"id":session.id,"chain":session.chain,"startedAt":session.started_at,"outcome":session.outcome})).collect::<Vec<_>>() }))
        }).collect::<Result<_,_>>()?;
        return Ok(Some(
            json!({ "event": event, "links": links, "sessions":sessions, "ahead": storage.ahead_for_event(id)? }),
        ));
    }
    let target = thread_of_ref(storage, thread.unwrap_or_default())?;
    if !can_read_thread(storage, caller, &target.id)? {
        return Err(CallError::refused(
            "thread recall is private to its current session and controllers",
        ));
    }
    let sessions = storage.thread_sessions(&target.id)?;
    let mut shown = to_json(&target);
    if storage.is_orphan(&target)? {
        shown["parent"] = Value::Null;
    }
    Ok(Some(
        json!({ "thread": shown, "subscriptions": storage.subscriptions(&target.id)?,
        "links": storage.source_links(None, Some(&target.id))?,
        "sessions": sessions.iter().rev().take(20).map(|s| json!({ "id": s.id, "chain": s.chain, "startedAt": s.started_at, "endedAt": s.ended_at, "outcome": s.outcome })).collect::<Vec<_>>() }),
    ))
}
