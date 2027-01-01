//! What another Fleet asks of this one before it places a thread here, and
//! the start itself (`[balancer]`). One dispatch starts one thread at most.

use super::asks::{Params, record, text};
use super::board::{
    BoardPaneState, PANE_READ_MS, add_signals, expire, proposal_row, read_pane_state,
};
use super::machine_link::MAX_REPLY;
use super::panes::PaneStateFn;
use super::placement::Reading;
use super::socket::{CallError, CallResult};
use super::threads::{Threads, github_origin};
use crate::config::schema::{HarnessKind, ProjectCatalog, ProjectSpec};
use crate::exec::join_all;
use crate::harness::trust::TrustReader;
use crate::host::load::{self, Load};
use crate::runtime::AgentStatus;
use crate::storage::db::board_rows::BoardRows;
use crate::storage::db::{QuestionFrom, Receipt, Storage, ThreadRecord};
use crate::time::{iso_string, now_ms};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;

pub const READ: &str = "machine-read";
pub const START: &str = "machine-start";
pub const SETTLE: &str = "machine-settle";
pub const CALL: &str = "machine-call";
pub const VIEW: &str = "machine-view";
/// The methods of the owner that `machine-call` runs on a thread placed here,
/// or on a question or a proposal it left to the owner.
pub const RELAYED: [&str; 11] = [
    "thread-steer",
    "thread-resolve",
    "thread-sleep",
    "thread-cost",
    "context",
    "item",
    "answer-question",
    "approve",
    "reject",
    "settle",
    super::draft_change::METHOD,
];
/// The refusal of a call meant for another database.
pub const OTHER_FLEET: &str = "this is not the Fleet that was read";
/// Dispatches one `machine-settle` may ask about.
pub const SETTLE_MAX: usize = 64;
/// Dispatches one `machine-view` may ask about.
pub const VIEW_MAX: usize = 16;
/// What the threads and the ids of one `machine-view` may weigh, below what the
/// link takes. An id counts three times: it can name a thread, a cut one and the
/// one of the question.
const VIEW_BYTES: usize = MAX_REPLY as usize - 64 * 1024;
/// What the proposals of one `machine-view` may weigh, taken from the above.
const PROPOSAL_BYTES: usize = 512 * 1024;
/// The fields of a thread start that another machine may run.
pub const START_FIELDS: [&str; 10] = [
    "project",
    "slug",
    "task",
    "repo",
    "discussion",
    "model",
    "effort",
    "harness",
    "done",
    "branch",
];

/// What a hub adds for a project that starts its threads on a relay: the
/// profiles and the `go` of that relay.
pub const RELAY_FIELDS: [&str; 3] = ["profile", "implementProfile", "relayGo"];

pub type BlockedSince = Rc<dyn Fn(&str) -> Option<i64>>;

pub struct Machine {
    pub threads: Rc<Threads>,
    pub storage: Rc<Storage>,
    pub projects: ProjectCatalog,
    pub git: String,
    pub proc: PathBuf,
    pub data: PathBuf,
    pub trust: TrustReader,
    pub pane_state: PaneStateFn,
    /// Since when the terminal of a session waits for a key, as last noted.
    pub blocked_since: BlockedSince,
}

impl Machine {
    /// This machine as a target for a start in `project`.
    pub async fn reading(&self, name: &str, project: &str) -> CallResult<Reading> {
        Ok(Reading {
            name: name.to_string(),
            load: self.load()?,
            paused: self.storage.paused()?,
            running: self.storage.running_threads()?,
            projects: self.origins(project).await,
        })
    }

    fn load(&self) -> CallResult<Load> {
        load::read(&self.proc, &self.data).map_err(CallError::Other)
    }

    /// The project with its repos as `owner/name`, or nothing when it is
    /// unknown here. A repo without a GitHub origin is left out, and so is one
    /// that Claude Code would stop on to ask whether it is trusted, or whose
    /// trust cannot be read.
    async fn origins(&self, project: &str) -> BTreeMap<String, Vec<String>> {
        let Some(spec) = self.projects.get(project) else {
            return BTreeMap::new();
        };
        let claude = spec.thread_harness.kind == HarnessKind::Claude;
        BTreeMap::from([(project.to_string(), self.startable(&spec, claude).await)])
    }

    /// The GitHub `owner/name` of each repo of the project that a session can
    /// start in, with or without Claude Code.
    async fn startable(&self, spec: &ProjectSpec, claude: bool) -> Vec<String> {
        let untrusted = if claude {
            let known = self.trust.trust(&spec.repos);
            known.unwrap_or_else(|| spec.repos.clone())
        } else {
            Vec::new()
        };
        let mut origins = Vec::new();
        for repo in spec.repos.iter().filter(|repo| !untrusted.contains(repo)) {
            origins.extend(github_origin(&self.git, repo).await);
        }
        origins
    }

    /// Whether a profile of the relay runs Claude Code in a repo that it would
    /// first ask to trust: `machine-read` only knows the project's harness.
    async fn relay_stops(&self, fields: &Params) -> bool {
        let named = |key: &str| fields.get(key).and_then(Value::as_str);
        let claude = ["profile", "implementProfile"]
            .into_iter()
            .filter_map(named)
            .any(|profile| self.threads.runs_claude(profile));
        let (true, Some(project), Some(repo)) = (claude, named("project"), named("repo")) else {
            return false;
        };
        let Some(spec) = self.projects.get(project) else {
            return false;
        };
        !self
            .startable(&spec, true)
            .await
            .iter()
            .any(|one| one == repo)
    }

    /// `machine-read`: what the balancer weighs for a start in `project`, and
    /// the identity of this Fleet's database, which the later calls name.
    pub async fn read(&self, params: Option<&Value>) -> CallResult<Value> {
        let fields = record(params)?;
        only(&fields, &["project"], READ)?;
        let target = self.reading("local", &text(&fields, "project")?).await?;
        Ok(json!({ "fleet": self.storage.journal_epoch()?, "target": target_view(&target) }))
    }

    /// `machine-start`: `{ started }` when the start went through, `{ receipt }`
    /// when its thread exists but the start failed or is an earlier one,
    /// `{ refused }` when there is no thread and never will be one: that answer
    /// settles the dispatch.
    pub async fn start(&self, params: Option<&Value>) -> CallResult<Value> {
        let mut fields = record(params)?;
        let allowed: Vec<&str> = START_FIELDS
            .into_iter()
            .chain(RELAY_FIELDS)
            .chain(["fleet", "dispatch"])
            .collect();
        only(&fields, &allowed, START)?;
        self.same_fleet(&fields)?;
        let dispatch = text(&fields, "dispatch")?;
        fields.remove("fleet");
        fields.remove("dispatch");
        if let Some(receipt) = self.storage.dispatch_receipt(&dispatch)? {
            return Ok(json!({ "receipt": receipt_view(&receipt) }));
        }
        let started = if self.relay_stops(&fields).await {
            Err(CallError::refused("Claude Code does not trust this repository here").into())
        } else {
            self.threads.start_dispatched(fields, &dispatch).await
        };
        let error = match started {
            Ok(started) => return Ok(json!({ "started": started.to_value() })),
            Err(error) => error,
        };
        if let Some(receipt) = self.storage.dispatch_receipt(&dispatch)? {
            return Ok(json!({ "receipt": receipt_view(&receipt) }));
        }
        if error.is_storage() {
            return Err(error.into());
        }
        self.storage
            .settle_dispatches(std::slice::from_ref(&dispatch))?;
        Ok(json!({ "refused": error.message() }))
    }

    /// `machine-settle`: the thread of each dispatch, or `null` for one that has
    /// none and never will, a start still on its way included.
    pub fn settle(&self, params: Option<&Value>) -> CallResult<Value> {
        let fields = record(params)?;
        only(&fields, &["fleet", "dispatches"], SETTLE)?;
        self.same_fleet(&fields)?;
        let ids = dispatch_ids(&fields, SETTLE_MAX)?;
        let settled = self.storage.settle_dispatches(&ids)?;
        let threads: BTreeMap<&String, Value> = ids
            .iter()
            .map(|id| (id, settled.get(id).map_or(Value::Null, receipt_view)))
            .collect();
        Ok(json!({ "threads": threads }))
    }

    /// `machine-view`: the thread of each dispatch as its owner sees it, or
    /// `null` for one that has none now. It settles nothing. `cut` names the
    /// threads that did not fit in the reply. `proposals` are those of every
    /// thread placed here, over or not. With `item`, also the dispatch and the
    /// status of that question or proposal, decided or not.
    pub async fn view(&self, params: Option<&Value>) -> CallResult<Value> {
        let fields = record(params)?;
        only(&fields, &["fleet", "dispatches", "item"], VIEW)?;
        self.same_fleet(&fields)?;
        let mut ids = dispatch_ids(&fields, VIEW_MAX)?;
        let mut once = HashSet::new();
        ids.retain(|id| once.insert(id.clone()));
        let at = iso_string(now_ms());
        expire(&self.storage, &at)?;
        let mut receipts = Vec::new();
        for id in &ids {
            receipts.push((id, self.storage.dispatch_receipt(id)?));
        }
        let records: Vec<&ThreadRecord> = receipts
            .iter()
            .filter_map(|(_, receipt)| receipt.as_ref()?.record.as_ref())
            .collect();
        let rows = self.storage.board_rows(&records)?;
        let asking: HashSet<&str> = records.iter().map(|thread| thread.id.as_str()).collect();
        let questions = super::decisions::questions_of(&self.storage, &asking)?;
        let mut left = VIEW_BYTES.saturating_sub(3 * json!(ids).to_string().len());
        let waiting = self.storage.placed_proposals()?;
        let (mut proposals, mut room) = (Vec::new(), PROPOSAL_BYTES);
        for (dispatch, proposal) in &waiting {
            let mut row = proposal_row(proposal, false);
            row["dispatch"] = json!(dispatch);
            row["status"] = json!(proposal.status);
            let bytes = row.to_string().len();
            if bytes > room {
                continue;
            }
            room -= bytes;
            proposals.push(row);
        }
        left = left.saturating_sub(PROPOSAL_BYTES - room);
        let panes = join_all(
            receipts
                .iter()
                .map(|(_, receipt)| self.pane_of(&rows, receipt.as_ref()))
                .collect(),
        )
        .await;
        let (mut threads, mut cut) = (BTreeMap::new(), Vec::new());
        for ((id, receipt), pane) in receipts.iter().zip(panes) {
            let Some(thread) = receipt.as_ref().and_then(|receipt| receipt.record.as_ref()) else {
                threads.insert(*id, Value::Null);
                continue;
            };
            let mut view = thread_view(&rows, thread, questions.get(&thread.id));
            let pane = pane?;
            let blocked = match (&thread.session_id, pane) {
                (Some(session), Some(BoardPaneState::Agent(AgentStatus::Blocked))) => {
                    (self.blocked_since)(session)
                }
                _ => None,
            };
            view["pane"] = json!(pane.map(BoardPaneState::as_str));
            view["blocked"] = json!(blocked.map(iso_string));
            let bytes = view.to_string().len();
            if bytes > left {
                cut.push(*id);
                continue;
            }
            left -= bytes;
            threads.insert(*id, view);
        }
        let mut answer = json!({
            "at": at,
            "threads": threads,
            "cut": cut,
            "proposals": { "items": proposals, "total": waiting.len() },
        });
        if fields.contains_key("item") {
            let item = self.placed_item(&text(&fields, "item")?)?;
            answer["item"] = item
                .map(|(dispatch, status)| json!({ "dispatch": dispatch, "status": status }))
                .unwrap_or_default();
        }
        Ok(answer)
    }

    /// What the agent of a thread does, while its session is open.
    async fn pane_of(
        &self,
        rows: &BoardRows,
        receipt: Option<&Receipt>,
    ) -> CallResult<Option<BoardPaneState>> {
        let thread = receipt.and_then(|receipt| receipt.record.as_ref());
        let open = thread.filter(|thread| rows.session(thread).is_some());
        match open.and_then(|thread| thread.session_id.as_deref()) {
            Some(session) => read_pane_state(&self.pane_state, session, Some(PANE_READ_MS))
                .await
                .map(Some),
            None => Ok(None),
        }
    }

    /// The dispatch of the thread that left this question or proposal to the
    /// owner, and its status.
    fn placed_item(&self, id: &str) -> CallResult<Option<(String, Value)>> {
        let (thread, status) = match (self.storage.question(id)?, self.storage.proposal(id)?) {
            (Some(question), None) if question.escalated_at.is_some() => match question.from {
                QuestionFrom::Thread(asker) => (asker, json!(question.status)),
                _ => return Ok(None),
            },
            (None, Some(proposal)) if proposal.decider_at.is_some() => {
                (proposal.agent, json!(proposal.status))
            }
            _ => return Ok(None),
        };
        let dispatch = self.storage.placed_by(&thread)?;
        Ok(dispatch.map(|dispatch| (dispatch, status)))
    }

    /// `machine-call`: the method to run and its parameters, once they are known
    /// to be about the thread of `dispatch` and nothing else.
    pub fn relayed(&self, params: Option<&Value>) -> CallResult<(String, Value)> {
        let mut fields = record(params)?;
        only(&fields, &["fleet", "dispatch", "method", "params"], CALL)?;
        self.same_fleet(&fields)?;
        let method = text(&fields, "method")?;
        let asked = record(fields.get("params"))?;
        let (item, id) = match method.as_str() {
            "context" => {
                let one = ["thread", "question", "proposal"]
                    .into_iter()
                    .find(|key| asked.len() == 1 && asked.contains_key(*key));
                let Some(key) = one else {
                    return Err(CallError::other(format!(
                        "{CALL} reads the context of one thread, one question or one proposal"
                    )));
                };
                (key != "thread", text(&asked, key)?)
            }
            "item" | "answer-question" | "approve" | "reject" | "settle" => {
                (true, text(&asked, "id")?)
            }
            super::draft_change::METHOD => (false, text(&asked, "thread")?),
            other if RELAYED.contains(&other) => (false, text(&asked, "id")?),
            other => return Err(CallError::other(format!("{CALL} does not run {other}"))),
        };
        let dispatch = text(&fields, "dispatch")?;
        let meant = if item {
            self.placed_item(&id)?.is_some_and(|(of, _)| of == dispatch)
        } else {
            let receipt = self.storage.dispatch_receipt(&dispatch)?;
            let Some(thread) = receipt.and_then(|receipt| receipt.record) else {
                return Err(CallError::refused("this start has no thread here"));
            };
            thread.id == id
        };
        if !meant {
            return Err(CallError::refused(format!(
                "{id} is not of the thread of this start"
            )));
        }
        let asked = fields.remove("params").unwrap_or_default();
        Ok((method, asked))
    }

    /// Refuses a call meant for another database: this one cannot say what
    /// became of a dispatch that it never got.
    fn same_fleet(&self, fields: &Params) -> CallResult<()> {
        if text(fields, "fleet")? == self.storage.journal_epoch()? {
            return Ok(());
        }
        Err(CallError::refused(OTHER_FLEET))
    }
}

fn only(fields: &Params, allowed: &[&str], method: &str) -> CallResult<()> {
    match fields.keys().find(|key| !allowed.contains(&key.as_str())) {
        Some(key) => Err(CallError::other(format!("{method} does not take {key}"))),
        None => Ok(()),
    }
}

fn dispatch_ids(fields: &Params, max: usize) -> CallResult<Vec<String>> {
    let ids: Option<Vec<String>> =
        fields
            .get("dispatches")
            .and_then(Value::as_array)
            .and_then(|ids| {
                ids.iter()
                    .map(|id| id.as_str().map(str::to_string))
                    .collect()
            });
    ids.filter(|ids| ids.len() <= max)
        .ok_or_else(|| CallError::other(format!("dispatches must be {max} ids at most")))
}

fn target_view(reading: &Reading) -> Value {
    json!({
        "cpus": reading.load.cpus,
        "memoryAvailableMb": reading.load.memory_available_mb,
        "memoryPressure": reading.load.memory_pressure,
        "diskFreeMb": reading.load.disk_free_mb,
        "paused": reading.paused,
        "running": reading.running,
        "projects": reading.projects,
    })
}

/// A thread placed here, without its folders: the owner reads it from another
/// machine.
fn thread_view(rows: &BoardRows, thread: &ThreadRecord, questions: Option<&Vec<Value>>) -> Value {
    let mut view = json!({
        "id": thread.id,
        "state": thread.state,
        "open": rows.session(thread).is_some(),
        "error": thread.error,
        "resolution": thread.resolution,
        "kept": thread.kept,
        "pr": thread.pr,
        "questions": questions.map_or(&[][..], Vec::as_slice),
    });
    add_signals(rows, thread, &mut view);
    view
}

fn receipt_view(receipt: &Receipt) -> Value {
    let thread = receipt.record.as_ref();
    json!({
        "thread": receipt.thread,
        "held": receipt.held(),
        "state": thread.map(|thread| thread.state),
        "error": thread.and_then(|thread| thread.error.as_ref()),
        "session": thread.and_then(|thread| thread.session_id.as_ref()),
        "dir": thread.map(|thread| &thread.dir),
        "branch": thread.and_then(|thread| thread.branch.as_ref()),
        "base": thread.and_then(|thread| thread.base.as_ref()),
        "profile": thread.and_then(|thread| thread.profile.as_ref()),
    })
}
