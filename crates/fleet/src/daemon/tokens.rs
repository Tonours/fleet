//! Reports each pane session's project, thread and state to herdr as metadata
//! tokens.

use super::call_guard::named_loop;
use super::panes::{PaneStateFn, PaneStatus};
use super::socket::CallError;
use super::tasks::{Done, spawn_tracked};
use crate::board::render::clean;
use crate::runtime::{AgentStatus, MetadataReport, PaneRuntime};
use crate::storage::db::{SessionKind, Storage, StorageError};
use crate::time::{iso_string, now_ms};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Duration;
use tokio::task::JoinHandle;

const DEFAULT_SWEEP_MS: u64 = 15_000;
const TTL_MS: i64 = 60_000;
const MAX_VALUE_CHARS: usize = 64;
const SOURCE: &str = "fleet";

pub struct TokensOptions {
    pub storage: Rc<Storage>,
    pub herdr: Rc<dyn PaneRuntime>,
    pub pane_state: PaneStateFn,
    pub project_of: Rc<dyn Fn(&str) -> Option<String>>,
    pub log: Rc<dyn Fn(&str)>,
    pub on_fatal: Rc<dyn Fn(&StorageError)>,
    pub sweep_ms: Option<u64>,
    pub now: Option<Rc<dyn Fn() -> i64>>,
}

pub struct Tokens {
    storage: Rc<Storage>,
    herdr: Rc<dyn PaneRuntime>,
    pane_state: PaneStateFn,
    project_of: Rc<dyn Fn(&str) -> Option<String>>,
    log: Rc<dyn Fn(&str)>,
    on_fatal: Rc<dyn Fn(&StorageError)>,
    sweep_ms: u64,
    now: Rc<dyn Fn() -> i64>,
    seq: Cell<i64>,
    last_failure: RefCell<Option<String>>,
    sent: RefCell<HashMap<String, (u64, Report)>>,
    inflight: RefCell<Option<Done>>,
    timer: RefCell<Option<JoinHandle<()>>>,
    stopped: Cell<bool>,
}

pub fn create_tokens(options: TokensOptions) -> Rc<Tokens> {
    Rc::new(Tokens {
        storage: options.storage,
        herdr: options.herdr,
        pane_state: options.pane_state,
        project_of: options.project_of,
        log: options.log,
        on_fatal: options.on_fatal,
        sweep_ms: options.sweep_ms.unwrap_or(DEFAULT_SWEEP_MS),
        now: options.now.unwrap_or_else(|| Rc::new(now_ms)),
        seq: Cell::new(0),
        last_failure: RefCell::new(None),
        sent: RefCell::default(),
        inflight: RefCell::new(None),
        timer: RefCell::new(None),
        stopped: Cell::new(false),
    })
}

fn value(text: &str) -> String {
    let shown: String = clean(text).chars().take(MAX_VALUE_CHARS).collect();
    if shown.is_empty() {
        "-".to_string()
    } else {
        shown
    }
}

#[derive(PartialEq, Eq)]
struct Report {
    pane_id: String,
    session: String,
    agent: String,
    display_agent: String,
    tokens: Vec<(String, String)>,
}

impl Tokens {
    async fn sweep_once(&self) -> Result<(), StorageError> {
        if !self.herdr.capabilities().metadata {
            return Ok(());
        }
        let asking: Vec<String> = self
            .storage
            .pane_questions(&iso_string((self.now)()))?
            .into_iter()
            .map(|question| question.session_id)
            .collect();
        let mut reports = Vec::new();
        let mut open = HashSet::new();
        let runtime = self.herdr.name();
        let candidates: Vec<_> = self
            .storage
            .open_sessions()?
            .into_iter()
            .filter_map(|session| {
                if session.runtime.as_deref() != Some(runtime) {
                    return None;
                }
                let (SessionKind::Pane, Some(pane_id), Some(agent_name)) = (
                    session.kind,
                    session.pane_id.clone(),
                    session.agent_name.clone(),
                ) else {
                    return None;
                };
                open.insert(pane_id.clone());
                Some((session, pane_id, agent_name))
            })
            .collect();
        let statuses = futures_util::future::join_all(
            candidates
                .iter()
                .map(|(session, _, _)| (self.pane_state)(&session.id)),
        )
        .await;
        for ((session, pane_id, agent_name), status) in candidates.into_iter().zip(statuses) {
            let status = match status {
                Ok(status) => status,
                Err(CallError::Storage(error)) => return Err(error),
                Err(_) => continue,
            };
            if status == PaneStatus::Gone {
                open.remove(&pane_id);
                continue;
            }
            let thread = match session.thread.as_deref().filter(|id| !id.is_empty()) {
                Some(id) => self.storage.thread(id)?,
                None => None,
            };
            let from_agent = session
                .agent
                .as_deref()
                .filter(|agent| !agent.is_empty())
                .and_then(|agent| (self.project_of)(agent));
            let project = from_agent
                .or_else(|| thread.as_ref().map(|thread| thread.project.clone()))
                .unwrap_or_default();
            let state = match status {
                PaneStatus::Agent(AgentStatus::Blocked) => "needs you",
                _ if asking.contains(&session.id) => "needs you",
                PaneStatus::Agent(status) => status.as_str(),
                PaneStatus::Gone => "gone",
            };
            reports.push(Report {
                pane_id,
                session: session.id,
                agent: session.harness.clone(),
                display_agent: value(
                    thread
                        .as_ref()
                        .map_or(agent_name.as_str(), |thread| thread.slug.as_str()),
                ),
                tokens: vec![
                    ("fleet_project".into(), value(&project)),
                    ("fleet_thread".into(), value(&agent_name)),
                    ("fleet_state".into(), state.to_string()),
                ],
            });
        }
        self.sent.borrow_mut().retain(|pane, _| open.contains(pane));
        let total = reports.len();
        for (index, report) in reports.into_iter().enumerate() {
            if self.stopped.get() {
                return Ok(());
            }
            let generation = self.herdr.metadata_generation();
            if generation.is_some_and(|generation| {
                self.sent
                    .borrow()
                    .get(&report.pane_id)
                    .is_some_and(|(sent, previous)| *sent == generation && previous == &report)
            }) {
                continue;
            }
            self.seq.set((self.seq.get() + 1).max((self.now)()));
            let sent = self
                .herdr
                .pane_report_metadata(
                    &report.pane_id,
                    MetadataReport {
                        source: SOURCE,
                        seq: self.seq.get(),
                        ttl_ms: TTL_MS,
                        agent: &report.agent,
                        display_agent: &report.display_agent,
                        tokens: &report.tokens,
                    },
                )
                .await;
            if let Err(error) = sent {
                let text = error.message;
                if self.last_failure.borrow().as_deref() != Some(text.as_str()) {
                    (self.log)(&format!(
                        "tokens: {} not reported, retried next sweep: {text}",
                        total - index
                    ));
                }
                *self.last_failure.borrow_mut() = Some(text);
                return Ok(());
            }
            if let Some(generation) = generation
                && self.herdr.metadata_generation() == Some(generation)
            {
                self.sent
                    .borrow_mut()
                    .insert(report.pane_id.clone(), (generation, report));
            }
        }
        *self.last_failure.borrow_mut() = None;
        Ok(())
    }

    /// One sweep at a time: a call during a sweep waits for it.
    pub async fn sweep(self: &Rc<Self>) {
        let existing = self.inflight.borrow().clone();
        let done = match existing {
            Some(done) => done,
            None => {
                let tokens = Rc::clone(self);
                let done = spawn_tracked(async move {
                    if let Err(error) = tokens.sweep_once().await {
                        tokens.stopped.set(true);
                        (tokens.on_fatal)(&error);
                    }
                    *tokens.inflight.borrow_mut() = None;
                });
                *self.inflight.borrow_mut() = Some(done.clone());
                done
            }
        };
        done.wait().await;
    }

    pub fn start(self: &Rc<Self>) {
        if !self.herdr.capabilities().metadata {
            return;
        }
        let tokens = Rc::clone(self);
        let handle = tokio::task::spawn_local(named_loop("tokens", async move {
            loop {
                tokens.sweep().await;
                if tokens.stopped.get() {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(tokens.sweep_ms)).await;
            }
        }));
        *self.timer.borrow_mut() = Some(handle);
    }

    pub async fn stop(&self) {
        self.stopped.set(true);
        if let Some(handle) = self.timer.borrow_mut().take() {
            handle.abort();
        }
        let pending = self.inflight.borrow().clone();
        if let Some(done) = pending {
            done.wait().await;
        }
    }
}
