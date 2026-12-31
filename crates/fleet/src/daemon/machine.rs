//! What another Fleet asks of this one before it places a thread here, and
//! the start itself (`[balancer]`). One dispatch starts one thread at most.

use super::asks::{Params, record, text};
use super::board::{add_signals, expire};
use super::machine_link::MAX_REPLY;
use super::placement::Reading;
use super::socket::{CallError, CallResult};
use super::threads::{Threads, github_origin};
use crate::config::schema::ProjectCatalog;
use crate::host::load::{self, Load};
use crate::storage::db::board_rows::BoardRows;
use crate::storage::db::{QuestionFrom, Receipt, Storage, ThreadRecord};
use crate::time::{iso_string, now_ms};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;

pub const READ: &str = "machine-read";
pub const START: &str = "machine-start";
pub const SETTLE: &str = "machine-settle";
pub const CALL: &str = "machine-call";
pub const VIEW: &str = "machine-view";
/// The methods of the owner that `machine-call` runs on a thread placed here,
/// or on a question it asked the owner.
pub const RELAYED: [&str; 7] = [
    "thread-steer",
    "thread-resolve",
    "thread-sleep",
    "thread-cost",
    "context",
    "item",
    "answer-question",
];
/// Dispatches one `machine-settle` may ask about.
pub const SETTLE_MAX: usize = 64;
/// Dispatches one `machine-view` may ask about.
pub const VIEW_MAX: usize = 16;
/// What the threads and the ids of one `machine-view` may weigh, below what the
/// link takes. An id counts three times: it can name a thread, a cut one and the
/// one of the question.
const VIEW_BYTES: usize = MAX_REPLY as usize - 64 * 1024;
/// The fields of a thread start that another machine may run.
pub const START_FIELDS: [&str; 8] = [
    "project",
    "slug",
    "task",
    "repo",
    "discussion",
    "model",
    "effort",
    "harness",
];

pub struct Machine {
    pub threads: Rc<Threads>,
    pub storage: Rc<Storage>,
    pub projects: ProjectCatalog,
    pub git: String,
    pub proc: PathBuf,
    pub data: PathBuf,
}

impl Machine {
    pub fn new(
        threads: Rc<Threads>,
        storage: Rc<Storage>,
        projects: ProjectCatalog,
        git: &str,
        proc: &Path,
        data: &Path,
    ) -> Self {
        Self {
            threads,
            storage,
            projects,
            git: git.to_string(),
            proc: proc.to_path_buf(),
            data: data.to_path_buf(),
        }
    }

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
    /// unknown here. A repo without a GitHub origin is left out.
    async fn origins(&self, project: &str) -> BTreeMap<String, Vec<String>> {
        let Some(spec) = self.projects.get(project) else {
            return BTreeMap::new();
        };
        let mut origins = Vec::new();
        for repo in &spec.repos {
            origins.extend(github_origin(&self.git, repo).await);
        }
        BTreeMap::from([(project.to_string(), origins)])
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
        let started = self.threads.start_dispatched(fields, &dispatch).await;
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
    /// threads that did not fit in the reply. With `question`, also the dispatch
    /// and the status of that one, answered or not.
    pub fn view(&self, params: Option<&Value>) -> CallResult<Value> {
        let fields = record(params)?;
        only(&fields, &["fleet", "dispatches", "question"], VIEW)?;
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
        let (mut threads, mut cut) = (BTreeMap::new(), Vec::new());
        for (id, receipt) in &receipts {
            let Some(thread) = receipt.as_ref().and_then(|receipt| receipt.record.as_ref()) else {
                threads.insert(*id, Value::Null);
                continue;
            };
            let view = thread_view(&rows, thread, questions.get(&thread.id));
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
            "proposals": self.storage.placed_proposals()?,
        });
        if fields.contains_key("question") {
            let question = self.storage.question(&text(&fields, "question")?)?;
            answer["question"] = question
                .filter(|question| question.escalated_at.is_some())
                .and_then(|question| {
                    let QuestionFrom::Thread(asker) = &question.from else {
                        return None;
                    };
                    let (dispatch, _) = receipts.iter().find(|(_, receipt)| {
                        receipt
                            .as_ref()
                            .is_some_and(|receipt| receipt.thread == *asker)
                    })?;
                    Some(json!({ "dispatch": dispatch, "status": question.status }))
                })
                .unwrap_or_default();
        }
        Ok(answer)
    }

    /// `machine-call`: the method to run and its parameters, once they are known
    /// to be about the thread of `dispatch` and nothing else.
    pub fn relayed(&self, params: Option<&Value>) -> CallResult<(String, Value)> {
        let mut fields = record(params)?;
        only(&fields, &["fleet", "dispatch", "method", "params"], CALL)?;
        self.same_fleet(&fields)?;
        let method = text(&fields, "method")?;
        let asked = record(fields.get("params"))?;
        let (question, id) = match method.as_str() {
            "context" if asked.len() == 1 && asked.contains_key("thread") => {
                (false, text(&asked, "thread")?)
            }
            "context" if asked.len() == 1 && asked.contains_key("question") => {
                (true, text(&asked, "question")?)
            }
            "context" => {
                return Err(CallError::other(format!(
                    "{CALL} reads the context of one thread or one question"
                )));
            }
            "item" | "answer-question" => (true, text(&asked, "id")?),
            other if RELAYED.contains(&other) => (false, text(&asked, "id")?),
            other => return Err(CallError::other(format!("{CALL} does not run {other}"))),
        };
        let receipt = self.storage.dispatch_receipt(&text(&fields, "dispatch")?)?;
        let Some(thread) = receipt.and_then(|receipt| receipt.record) else {
            return Err(CallError::refused("this start has no thread here"));
        };
        let meant = if question {
            self.storage.question(&id)?.is_some_and(|question| {
                question.from == QuestionFrom::Thread(thread.id) && question.escalated_at.is_some()
            })
        } else {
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
        Err(CallError::refused("this is not the Fleet that was read"))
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
