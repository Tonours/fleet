//! Proposals of effects and memory, the owner's decisions and the digest that
//! makes a repeat a no-op.
//!
//! Differences: the clock is a seam (`now`); `appliers` return a
//! [`CallResult`] so an applier can throw a `RangeError`; the date check of
//! `ticket-updated` accepts ISO 8601 (the stored form) rather than every
//! format `Date.parse` takes.

use super::asks::{
    Params, bytes_between, optional_text, record, session_agent_of, text, to_json, with_created,
};
use super::exchange::{Actor, INTERLOCUTOR_LABEL, actor, actor_label};
use super::shows::{check_shows, proposal_shows};
use super::socket::{CallError, CallResult};
use crate::board::render::clean;
use crate::config::schema::{AutonomyLevel, FleetSpec, autonomy_of};
use crate::ids::ulid;
use crate::json::{js_stringify, sha256_hex};
use crate::peer::caller::Caller;
use crate::storage::db::{
    MemoryChange, MemoryScope, NewProposal, OPS, Precondition, ProposalDecision, ProposalRecord,
    ProposalStatus, RejectReason, SHARED, SessionRecord, Storage,
};
use crate::time::{iso_string, now_ms, parse_ms};
use crate::tools::registry::{ToolKind, ToolRegistry};
use regex::Regex;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::LazyLock;

pub const MAX_ARGS_BYTES: usize = 128 * 1024;
pub const MAX_ARGS_DEPTH: usize = 32;
pub const MAX_MEMORY_BYTES: usize = 4096;
const MAX_SUMMARY: usize = 200;
const MEMORY_PREVIEW: usize = 80;
const MAX_PRECONDITIONS: usize = 10;
const MAX_NOTE: usize = 1000;
const MAX_TICKET_KEY: usize = 100;
const DEFAULT_TTL_MS: i64 = 24 * 60 * 60 * 1000;
pub const PROPOSER: &str = "proposer";
const SLACK: &str = "slack";
pub const MEMORY_TOOL: &str = "fleet.remember";
pub const PROJECT_TOOL: &str = "fleet.project";
pub const CONFIG_TOOL: &str = "fleet.config";
const RESERVED_PREFIX: &str = "fleet.";
pub const REJECT_REASONS: [&str; 4] = ["wrong", "unneeded", "style", "other"];
const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;

static REPO: LazyLock<Regex> = LazyLock::new(|| {
    // The pattern is a constant, valid by construction.
    Regex::new(r"^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$").expect("valid pattern")
});
static SHA: LazyLock<Regex> = LazyLock::new(|| {
    // The pattern is a constant, valid by construction.
    Regex::new(r"^[0-9a-f]{40}$").expect("valid pattern")
});

pub fn memory_summary(change: &MemoryChange) -> String {
    let chars: Vec<char> = clean(&change.text).chars().collect();
    let preview = if chars.len() > MEMORY_PREVIEW {
        format!("{}…", chars[..MEMORY_PREVIEW].iter().collect::<String>())
    } else {
        chars.iter().collect()
    };
    format!(
        "remember for {} {}: {preview}",
        change.scope.as_str(),
        change.owner
    )
}

pub fn deeper_than(value: &Value, limit: usize) -> bool {
    let mut stack = vec![(value, 0usize)];
    while let Some((node, depth)) = stack.pop() {
        let children: Vec<&Value> = match node {
            Value::Object(map) => map.values().collect(),
            Value::Array(items) => items.iter().collect(),
            _ => continue,
        };
        if depth >= limit {
            return true;
        }
        stack.extend(children.into_iter().map(|child| (child, depth + 1)));
    }
    false
}

/// Who decided: the owner's shell keeps the `via` it sends (`default` when
/// none), a session is recorded as itself whatever it sends.
fn decided_by(
    storage: &Storage,
    caller: &Caller,
    input: &Params,
    action: &str,
    default: &str,
) -> CallResult<String> {
    match actor(storage, caller, action, "decides proposals")? {
        Actor::Owner => match optional_text(input, "via")? {
            Some(value) if value == "cli" || value == "board" => Ok(value),
            Some(_) => Err(CallError::range("via must be cli or board")),
            None => Ok(default.to_string()),
        },
        other => Ok(actor_label(&other)),
    }
}

fn is_control(char: char) -> bool {
    let mut units = [0u16; 2];
    let code = char.encode_utf16(&mut units)[0];
    code < 0x20 || code == 0x7f
}

fn safe_positive(value: Option<&Value>) -> Option<i64> {
    let number = value?.as_f64()?;
    (number.fract() == 0.0 && (1.0..=MAX_SAFE_INTEGER).contains(&number)).then_some(number as i64)
}

fn date_parses(text: &str) -> bool {
    if parse_ms(text).is_some() {
        return true;
    }
    let format = |pattern: &str| jiff::civil::DateTime::strptime(pattern, text).is_ok();
    format("%Y-%m-%dT%H:%M:%S%.f") || format("%Y-%m-%dT%H:%M") || {
        jiff::civil::Date::strptime("%Y-%m-%d", text).is_ok()
    }
}

fn precondition(entry: &Value) -> Result<Precondition, String> {
    let Value::Object(fields) = entry else {
        return Err("must be an object".to_string());
    };
    let only = |keys: &[&str]| -> Result<(), String> {
        match fields.keys().find(|key| !keys.contains(&key.as_str())) {
            Some(extra) => Err(format!("unexpected field {extra}")),
            None => Ok(()),
        }
    };
    let repo = || match fields.get("repo") {
        Some(Value::String(repo)) if REPO.is_match(repo) => Ok(repo.clone()),
        _ => Err("repo must be <owner>/<name>".to_string()),
    };
    let sha = || match fields.get("sha") {
        Some(Value::String(sha)) if SHA.is_match(sha) => Ok(sha.clone()),
        _ => Err("sha must be 40 lowercase hex characters".to_string()),
    };
    let number = || {
        safe_positive(fields.get("number"))
            .ok_or_else(|| "number must be a positive integer".to_string())
    };
    match fields.get("kind").and_then(Value::as_str) {
        Some("pr-head") => {
            only(&["kind", "repo", "number", "sha"])?;
            Ok(Precondition::PrHead {
                repo: repo()?,
                number: number()?,
                sha: sha()?,
            })
        }
        Some("pr-open") => {
            only(&["kind", "repo", "number"])?;
            Ok(Precondition::PrOpen {
                repo: repo()?,
                number: number()?,
            })
        }
        Some("ticket-updated") => {
            only(&["kind", "key", "updatedAt"])?;
            let key = match fields.get("key") {
                Some(Value::String(key)) if (1..=MAX_TICKET_KEY).contains(&key.chars().count()) => {
                    key.clone()
                }
                _ => {
                    return Err(format!("key must be 1 to {MAX_TICKET_KEY} characters"));
                }
            };
            let updated_at = match fields.get("updatedAt") {
                Some(Value::String(text)) if date_parses(text) => text.clone(),
                _ => return Err("updatedAt must be a date".to_string()),
            };
            Ok(Precondition::TicketUpdated { key, updated_at })
        }
        _ => Err("kind must be pr-head, pr-open or ticket-updated".to_string()),
    }
}

fn preconditions(value: Option<&Value>) -> CallResult<Vec<Precondition>> {
    let Some(value) = value else {
        return Ok(Vec::new());
    };
    let Value::Array(entries) = value else {
        return Err(CallError::other("preconditions must be an array"));
    };
    if entries.len() > MAX_PRECONDITIONS {
        return Err(CallError::range(format!(
            "a proposal has at most {MAX_PRECONDITIONS} preconditions"
        )));
    }
    entries
        .iter()
        .enumerate()
        .map(|(index, entry)| {
            precondition(entry)
                .map_err(|message| CallError::range(format!("precondition {index}: {message}")))
        })
        .collect()
}

/// The digest of a proposal (`proposals.ts:211`): sha256 of
/// `JSON.stringify({ tool, args, preconditions, salt? })`.
pub fn proposal_digest(
    tool: &str,
    args: &Value,
    preconditions: &Value,
    salt: Option<&str>,
) -> String {
    let mut body = Map::new();
    body.insert("tool".into(), json!(tool));
    body.insert("args".into(), args.clone());
    body.insert("preconditions".into(), preconditions.clone());
    if let Some(salt) = salt {
        body.insert("salt".into(), json!(salt));
    }
    sha256_hex(&js_stringify(&Value::Object(body)))
}

pub type Applier = Rc<dyn Fn(&Value) -> CallResult<String>>;

pub struct ProposalsOptions {
    pub storage: Rc<Storage>,
    pub fleet: FleetSpec,
    pub registry: Rc<ToolRegistry>,
    pub ttl_ms: Option<i64>,
    pub on_approved: Option<Rc<dyn Fn()>>,
    pub appliers: HashMap<String, Applier>,
    pub now: Option<Rc<dyn Fn() -> i64>>,
}

impl ProposalsOptions {
    pub fn new(storage: Rc<Storage>, fleet: FleetSpec, registry: Rc<ToolRegistry>) -> Self {
        Self {
            storage,
            fleet,
            registry,
            ttl_ms: None,
            on_approved: None,
            appliers: HashMap::new(),
            now: None,
        }
    }
}

/// A stored proposal and whether this call created it.
pub struct Created {
    pub proposal: ProposalRecord,
    pub created: bool,
}

impl Created {
    pub fn to_value(&self) -> Value {
        with_created(&self.proposal, self.created)
    }
}

pub struct Proposals {
    storage: Rc<Storage>,
    fleet: FleetSpec,
    registry: Rc<ToolRegistry>,
    ttl_ms: i64,
    on_approved: Option<Rc<dyn Fn()>>,
    appliers: HashMap<String, Applier>,
    now: Rc<dyn Fn() -> i64>,
}

pub fn create_proposals(options: ProposalsOptions) -> Rc<Proposals> {
    Rc::new(Proposals {
        storage: options.storage,
        fleet: options.fleet,
        registry: options.registry,
        ttl_ms: options.ttl_ms.unwrap_or(DEFAULT_TTL_MS),
        on_approved: options.on_approved,
        appliers: options.appliers,
        now: options.now.unwrap_or_else(|| Rc::new(now_ms)),
    })
}

struct Fields {
    agent: String,
    project: Option<String>,
    chain: Option<String>,
    tool: String,
    args: Value,
    summary: String,
    preconditions: Vec<Precondition>,
    acting: bool,
    salt: Option<String>,
}

impl Proposals {
    fn project_of(&self, agent: &str) -> Option<String> {
        self.fleet
            .agents
            .iter()
            .find(|spec| spec.name == agent)
            .and_then(|spec| spec.project.clone())
    }

    fn iso_now(&self) -> String {
        iso_string((self.now)())
    }

    fn store(&self, session: &SessionRecord, fields: Fields) -> CallResult<Created> {
        let created = (self.now)();
        let at = iso_string(created);
        let digest = proposal_digest(
            &fields.tool,
            &fields.args,
            &to_json(&fields.preconditions),
            fields.salt.as_deref(),
        );
        let (proposal, is_new) = self.storage.record_proposal(&NewProposal {
            id: ulid(created),
            project: fields
                .project
                .clone()
                .or_else(|| self.project_of(&fields.agent)),
            agent: fields.agent,
            chain: fields
                .chain
                .unwrap_or_else(|| session.chain.clone().unwrap_or_else(|| session.id.clone())),
            digest,
            session_id: session.id.clone(),
            tool: fields.tool,
            args: fields.args,
            summary: fields.summary,
            preconditions: fields.preconditions,
            status: if fields.acting {
                ProposalStatus::Approved
            } else {
                ProposalStatus::Pending
            },
            created_at: at.clone(),
            expires_at: iso_string(created + self.ttl_ms),
            decision: fields.acting.then(|| ProposalDecision {
                at,
                via: "act".to_string(),
                reason: None,
                note: None,
            }),
        })?;
        Ok(Created {
            proposal,
            created: is_new,
        })
    }

    fn current(&self, id: &str) -> CallResult<ProposalRecord> {
        self.storage.expire_proposals(&self.iso_now())?;
        self.storage
            .proposal(id)?
            .ok_or_else(|| CallError::range(format!("unknown proposal {id}")))
    }

    fn decided(&self, id: &str, done: bool) -> CallResult<ProposalRecord> {
        let proposal = self.storage.proposal(id)?;
        match proposal {
            Some(proposal) if done => Ok(proposal),
            other => Err(CallError::other(format!(
                "proposal {id} is {}",
                other.map_or_else(
                    || "gone".to_string(),
                    |proposal| proposal.status.to_string()
                )
            ))),
        }
    }

    fn approved(&self) {
        if let Some(hook) = &self.on_approved {
            hook();
        }
    }

    pub fn propose(&self, session_id: &str, params: Option<&Value>) -> CallResult<Created> {
        let (session, agent) = session_agent_of(&self.storage, session_id, "")?;
        if self.storage.paused()? {
            return Err(CallError::other("fleet is paused"));
        }
        let input = record(params)?;
        let tool = text(&input, "tool")?;
        if tool.starts_with(RESERVED_PREFIX) {
            return Err(CallError::range(format!("tool {tool} is reserved")));
        }
        let spec = self.fleet.agents.iter().find(|spec| spec.name == agent);
        let effect = self
            .registry
            .get(&tool)
            .is_some_and(|entry| entry.kind() == ToolKind::Effect);
        let spec = match spec {
            Some(spec) if spec.tools.contains(&tool) && effect => spec,
            _ => {
                return Err(CallError::range(format!(
                    "{agent} has no effect tool {tool}"
                )));
            }
        };
        let level = autonomy_of(spec, &tool);
        if level != AutonomyLevel::Propose && level != AutonomyLevel::Act {
            return Err(CallError::range(format!(
                "{tool} is at {} for {agent}; it cannot be proposed",
                level.as_str()
            )));
        }
        let args = input.get("args");
        if args.is_some_and(|args| deeper_than(args, MAX_ARGS_DEPTH)) {
            return Err(CallError::range(format!(
                "proposal args nest deeper than {MAX_ARGS_DEPTH} levels"
            )));
        }
        bytes_between(
            &args.map_or_else(String::new, js_stringify),
            MAX_ARGS_BYTES,
            "proposal args",
        )?;
        let summary = text(&input, "summary")?;
        let length = summary.chars().count();
        if !(1..=MAX_SUMMARY).contains(&length) || summary.chars().any(is_control) {
            return Err(CallError::range(format!(
                "summary must be one line of 1 to {MAX_SUMMARY} characters without control characters"
            )));
        }
        let checked = preconditions(input.get("preconditions"))?;
        bytes_between(
            &js_stringify(&to_json(&checked)),
            MAX_ARGS_BYTES,
            "preconditions",
        )?;
        let stored = self.store(
            &session,
            Fields {
                agent,
                project: None,
                chain: None,
                tool,
                args: args.cloned().unwrap_or(Value::Null),
                summary,
                preconditions: checked,
                acting: level == AutonomyLevel::Act,
                salt: None,
            },
        )?;
        if stored.created && stored.proposal.status == ProposalStatus::Approved {
            self.approved();
        }
        self.proposed(session_id, stored)
    }

    pub fn remember(&self, session_id: &str, params: Option<&Value>) -> CallResult<Created> {
        if let Some(session) = self.storage.session(session_id)?
            && session.thread.is_some()
        {
            return self.remember_for_thread(&session, params);
        }
        let (session, agent) = session_agent_of(&self.storage, session_id, "")?;
        let input = record(params)?;
        let body = text(&input, "text")?;
        bytes_between(&body, MAX_MEMORY_BYTES, "memory text")?;
        let scope = match input.get("scope") {
            None => MemoryScope::Agent,
            Some(Value::String(name)) if name == "agent" => MemoryScope::Agent,
            Some(Value::String(name)) if name == "project" => MemoryScope::Project,
            Some(Value::String(name)) if name == "shared" => MemoryScope::Shared,
            Some(_) => return Err(CallError::range("scope must be agent, project or shared")),
        };
        if scope == MemoryScope::Shared && agent != OPS {
            return Err(shared_refused());
        }
        let owner = match scope {
            MemoryScope::Agent => Some(agent.clone()),
            MemoryScope::Project => self.project_of(&agent),
            MemoryScope::Shared => Some(SHARED.to_string()),
        };
        let Some(owner) = owner else {
            return Err(CallError::range(format!("{agent} has no project")));
        };
        let change = MemoryChange {
            scope,
            owner,
            text: body,
        };
        let stored = self.store(
            &session,
            Fields {
                agent,
                project: None,
                chain: None,
                tool: MEMORY_TOOL.to_string(),
                args: memory_args(&change),
                summary: memory_summary(&change),
                preconditions: Vec::new(),
                acting: false,
                salt: None,
            },
        )?;
        if scope == MemoryScope::Shared {
            // The decider, not the proposer, approves a shared line.
            return Ok(stored);
        }
        self.proposed(session_id, stored)
    }

    fn remember_for_thread(
        &self,
        session: &SessionRecord,
        params: Option<&Value>,
    ) -> CallResult<Created> {
        let session_id = session.id.as_str();
        let thread = session.thread.as_deref().unwrap_or_default();
        let current = self
            .storage
            .thread(thread)?
            .filter(|thread| thread.session_id.as_deref() == Some(session_id))
            .filter(|_| session.ended_at.is_none());
        let Some(thread) = current else {
            return Err(CallError::refused(format!(
                "session {session_id} is no longer the session of thread {thread}"
            )));
        };
        let input = record(params)?;
        let body = text(&input, "text")?;
        match input.get("scope") {
            None => {}
            Some(Value::String(name)) if name == "project" => {}
            Some(Value::String(name)) if name == "agent" => {
                return Err(CallError::range(format!(
                    "thread {} has no agent: its memory is project {}'s, drop scope agent",
                    thread.id, thread.project
                )));
            }
            Some(Value::String(name)) if name == "shared" => return Err(shared_refused()),
            Some(_) => return Err(CallError::range("scope must be agent, project or shared")),
        }
        let stored = self.lesson(session_id, &thread.id, &thread.project, &body)?;
        self.proposed(session_id, stored)
    }

    /// A pending proposal of a session acting as owner is approved at once,
    /// by the proposer; a worker's stays pending.
    pub fn proposed(&self, session_id: &str, stored: Created) -> CallResult<Created> {
        if stored.proposal.status != ProposalStatus::Pending {
            return Ok(stored);
        }
        if is_definition(&stored.proposal) {
            // A specialist's definition goes straight to the owner (ADR 0024).
            self.storage.mark_decider(
                &[],
                std::slice::from_ref(&stored.proposal.id),
                &[],
                &self.iso_now(),
            )?;
            return Ok(Created {
                proposal: self.current(&stored.proposal.id)?,
                created: stored.created,
            });
        }
        let caller = Caller::Session {
            session_id: session_id.to_string(),
        };
        match actor(&self.storage, &caller, "propose", "decides proposals") {
            Ok(Actor::Owner) | Err(CallError::Refused(_)) => return Ok(stored),
            Err(error) => return Err(error),
            Ok(_) => {}
        }
        Ok(Created {
            proposal: self.approve_as(&stored.proposal.id, PROPOSER, None)?,
            created: stored.created,
        })
    }

    pub fn reserve(
        &self,
        session_id: &str,
        tool: &str,
        args: &Value,
        summary: &str,
    ) -> CallResult<Created> {
        let (session, agent, project, chain) = self.origin_of(session_id)?;
        let fields = |salt: Option<String>| Fields {
            agent: agent.clone(),
            project: project.clone(),
            chain: chain.clone(),
            tool: tool.to_string(),
            args: args.clone(),
            summary: summary.to_string(),
            preconditions: Vec::new(),
            acting: false,
            salt,
        };
        let stored = self.store(&session, fields(None))?;
        if stored.created || stored.proposal.status == ProposalStatus::Pending {
            return Ok(stored);
        }
        self.store(&session, fields(Some(ulid((self.now)()))))
    }

    /// Who a reserved proposal comes from: an agent's session, or a thread's
    /// (the thread stands as the agent, its project and chain its own, as for
    /// a lesson).
    fn origin_of(
        &self,
        session_id: &str,
    ) -> CallResult<(SessionRecord, String, Option<String>, Option<String>)> {
        let session = self.storage.session(session_id)?;
        let thread = match session
            .as_ref()
            .and_then(|session| session.thread.as_deref())
        {
            Some(id) => self.storage.thread(id)?,
            None => None,
        };
        match (session, thread) {
            (Some(session), Some(thread)) if session.agent.as_deref().is_none_or(str::is_empty) => {
                Ok((
                    session,
                    thread.id.clone(),
                    Some(thread.project),
                    Some(thread.id),
                ))
            }
            _ => {
                let (session, agent) = session_agent_of(&self.storage, session_id, "")?;
                Ok((session, agent, None, None))
            }
        }
    }

    pub fn lesson(
        &self,
        session_id: &str,
        thread: &str,
        project: &str,
        body: &str,
    ) -> CallResult<Created> {
        let Some(session) = self.storage.session(session_id)? else {
            return Err(CallError::range(format!("unknown session {session_id}")));
        };
        bytes_between(body, MAX_MEMORY_BYTES, "memory text")?;
        let change = MemoryChange {
            scope: MemoryScope::Project,
            owner: project.to_string(),
            text: body.to_string(),
        };
        self.store(
            &session,
            Fields {
                agent: thread.to_string(),
                project: Some(project.to_string()),
                chain: Some(thread.to_string()),
                tool: MEMORY_TOOL.to_string(),
                args: memory_args(&change),
                summary: memory_summary(&change),
                preconditions: Vec::new(),
                acting: false,
                salt: None,
            },
        )
    }

    pub fn approve(&self, caller: &Caller, params: Option<&Value>) -> CallResult<ProposalRecord> {
        let input = record(params)?;
        let id = text(&input, "id")?;
        let from = decided_by(&self.storage, caller, &input, "approve", "cli")?;
        self.decides_reserved(caller, &id, "approve")?;
        let record = self.approve_as(&id, &from, optional_text(&input, "shows")?)?;
        if from == INTERLOCUTOR_LABEL {
            let _ = self.storage.record_autonomous(
                "proposal",
                &record.id,
                "approved",
                None,
                &format!("Proposition {} approuvée par le Chief", record.id),
            );
        }
        Ok(record)
    }

    fn approve_as(
        &self,
        id: &str,
        from: &str,
        shows: Option<String>,
    ) -> CallResult<ProposalRecord> {
        let proposal = self.current(id)?;
        if proposal.status != ProposalStatus::Pending {
            return Err(CallError::other(format!(
                "proposal {id} is {}",
                proposal.status
            )));
        }
        if let Some(shows) = shows {
            check_shows(&format!("proposal {id}"), proposal_shows(&proposal), &shows)?;
        }
        let decision = ProposalDecision {
            at: self.iso_now(),
            via: from.to_string(),
            reason: None,
            note: None,
        };
        let id = id.to_string();
        if proposal.tool == MEMORY_TOOL {
            let change = memory_change(&proposal.args);
            let done = self.storage.approve_memory(&id, &decision, &change)?;
            return self.decided(&id, done);
        }
        if proposal.tool.starts_with(RESERVED_PREFIX) {
            let Some(apply) = self.appliers.get(&proposal.tool) else {
                return Err(CallError::other(format!(
                    "proposal {id} needs a daemon that applies {}",
                    proposal.tool
                )));
            };
            let file = apply(&proposal.args)?;
            let done = self.storage.approve_applied(&id, &decision, &file)?;
            return self.decided(&id, done);
        }
        let done = self
            .storage
            .decide_proposal(&id, ProposalStatus::Approved, &decision)?;
        let approved = self.decided(&id, done)?;
        self.approved();
        Ok(approved)
    }

    pub fn reject(&self, caller: &Caller, params: Option<&Value>) -> CallResult<ProposalRecord> {
        let input = record(params)?;
        let id = text(&input, "id")?;
        let reason = text(&input, "reason")?;
        let from = decided_by(&self.storage, caller, &input, "reject", "cli")?;
        self.decides_reserved(caller, &id, "reject")?;
        let note = optional_text(&input, "note")?;
        if let Some(note) = &note
            && !(1..=MAX_NOTE).contains(&note.chars().count())
        {
            return Err(CallError::range(format!(
                "note must be 1 to {MAX_NOTE} characters"
            )));
        }
        let record = self.reject_as(&id, &from, &reason, note)?;
        if from == INTERLOCUTOR_LABEL {
            let _ = self.storage.record_autonomous(
                "proposal",
                &record.id,
                "rejected",
                None,
                &format!("Proposition {} rejetée par le Chief", record.id),
            );
        }
        Ok(record)
    }

    fn decides_reserved(&self, caller: &Caller, id: &str, action: &str) -> CallResult<()> {
        match self.storage.proposal(id)? {
            Some(proposal) => check_decides(&self.storage, caller, &proposal, action),
            None => Ok(()),
        }
    }

    /// The owner's approval, from their Slack DM.
    pub fn approve_from_slack(&self, id: &str) -> CallResult<ProposalRecord> {
        self.approve_as(id, SLACK, None)
    }

    /// The owner's rejection, from their Slack DM.
    pub fn reject_from_slack(&self, id: &str, reason: &str) -> CallResult<ProposalRecord> {
        self.reject_as(id, SLACK, reason, None)
    }

    fn reject_as(
        &self,
        id: &str,
        via: &str,
        reason: &str,
        note: Option<String>,
    ) -> CallResult<ProposalRecord> {
        let Some(reason) = RejectReason::parse(reason).filter(|_| REJECT_REASONS.contains(&reason))
        else {
            return Err(CallError::range(format!(
                "reason must be one of {}",
                REJECT_REASONS.join(", ")
            )));
        };
        let proposal = self.current(id)?;
        if proposal.status != ProposalStatus::Pending {
            return Err(CallError::other(format!(
                "proposal {id} is {}",
                proposal.status
            )));
        }
        let done = self.storage.decide_proposal(
            id,
            ProposalStatus::Rejected,
            &ProposalDecision {
                at: self.iso_now(),
                via: via.to_string(),
                reason: Some(reason),
                note,
            },
        )?;
        self.decided(id, done)
    }

    pub fn settle(&self, caller: &Caller, params: Option<&Value>) -> CallResult<ProposalRecord> {
        let input = record(params)?;
        let via = decided_by(&self.storage, caller, &input, "settle", "board")?;
        let id = text(&input, "id")?;
        let outcome = text(&input, "outcome")?;
        let status = match outcome.as_str() {
            "done" => ProposalStatus::Done,
            "failed" => ProposalStatus::Failed,
            _ => return Err(CallError::range("outcome must be done or failed")),
        };
        let proposal = self.current(&id)?;
        if proposal.tool.starts_with(RESERVED_PREFIX) {
            return Err(CallError::other(format!(
                "proposal {id} is a {} proposal; it cannot be settled",
                proposal.tool
            )));
        }
        if proposal.status != ProposalStatus::Unknown {
            return Err(CallError::other(format!(
                "proposal {id} is {}; only unknown proposals can be settled",
                proposal.status
            )));
        }
        let done = self
            .storage
            .settle_proposal(&id, status, &self.iso_now(), &via)?;
        let record = self.decided(&id, done)?;
        if via == INTERLOCUTOR_LABEL {
            let _ = self.storage.record_autonomous(
                "proposal",
                &record.id,
                "settled",
                None,
                &format!("Proposition {} réglée ({outcome}) par le Chief", record.id),
            );
        }
        Ok(record)
    }
}

fn is_shared_memory(proposal: &ProposalRecord) -> bool {
    proposal.tool == MEMORY_TOOL && memory_change(&proposal.args).scope == MemoryScope::Shared
}

/// Whether a coordinator is kept from deciding this proposal (`check_decides`).
pub(super) fn above_coordinators(proposal: &ProposalRecord) -> bool {
    is_definition(proposal) || is_shared_memory(proposal)
}

/// The summary for a session that may not see the arguments: the one Fleet
/// writes for a memory line starts with the text of that line.
pub(super) fn bare_summary(proposal: &ProposalRecord) -> String {
    if proposal.tool != MEMORY_TOOL {
        return proposal.summary.clone();
    }
    let change = memory_change(&proposal.args);
    format!("remember for {} {}", change.scope.as_str(), change.owner)
}

/// Who may decide this proposal. A shared memory line is decided by the decider
/// (the chief) or the owner, never by a specialist, `ops` included, or a
/// coordinator; a specialist's definition by the owner alone.
pub(super) fn check_decides(
    storage: &Storage,
    caller: &Caller,
    proposal: &ProposalRecord,
    action: &str,
) -> CallResult<()> {
    let shared = is_shared_memory(proposal);
    match actor(storage, caller, action, "decides proposals")? {
        Actor::Owner => Ok(()),
        _ if is_definition(proposal) => Err(CallError::refused(format!(
            "{action} refused: only the owner decides a specialist's definition"
        ))),
        Actor::Specialist { .. } | Actor::Coordinator { .. } if shared => Err(CallError::refused(
            format!("{action} refused: only the decider or the owner decides a shared memory line"),
        )),
        _ => Ok(()),
    }
}

/// A `fleet.config` change of a specialist's agent file, which only the owner decides.
fn is_definition(proposal: &ProposalRecord) -> bool {
    proposal.tool == CONFIG_TOOL && proposal.args.get("owner") == Some(&Value::Bool(true))
}

fn shared_refused() -> CallError {
    CallError::refused(format!(
        "remember refused: only {OPS} writes the shared memory"
    ))
}

fn memory_args(change: &MemoryChange) -> Value {
    json!({
        "scope": change.scope.as_str(),
        "owner": change.owner,
        "text": change.text,
    })
}

fn memory_change(args: &Value) -> MemoryChange {
    let field = |name: &str| {
        args.get(name)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    };
    MemoryChange {
        scope: MemoryScope::parse(&field("scope")).unwrap_or(MemoryScope::Agent),
        owner: field("owner"),
        text: field("text"),
    }
}

/// Whether approval wrote a project or config file.
pub fn applied_config(proposal: &ProposalRecord) -> bool {
    (proposal.tool == PROJECT_TOOL || proposal.tool == CONFIG_TOOL)
        && proposal.status == ProposalStatus::Done
}
