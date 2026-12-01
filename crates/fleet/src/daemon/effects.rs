//! Port of `src/daemon/effects.ts`: runs approved proposals through their
//! effect tools with intent logged first, then reconciles on a retry.
//!
//! A tool whose `check` result is `Failed("")` or whose `apply` returns an
//! empty external ref is the TS `TypeError` case and ends the same way.

use super::tasks::{Done, spawn_eager};
use crate::storage::db::{EffectEnd, EffectFields, ProposalRecord, Storage, StorageError};
use crate::time::{iso_string, now_ms};
use crate::tools::registry::{
    ApplyResult, CheckResult, EffectTool, ReconcileResult, ToolEntry, ToolRegistry,
};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Duration;

const DEFAULT_STOP_WAIT_MS: u64 = 2000;
const RESERVED_PREFIX: &str = "fleet.";

pub struct EffectsOptions {
    pub storage: Rc<Storage>,
    pub registry: Rc<ToolRegistry>,
    pub log: Rc<dyn Fn(&str)>,
    pub on_fatal: Rc<dyn Fn(&StorageError)>,
    pub stop_wait_ms: Option<u64>,
}

pub struct Effects {
    storage: Rc<Storage>,
    registry: Rc<ToolRegistry>,
    log: Rc<dyn Fn(&str)>,
    on_fatal: Rc<dyn Fn(&StorageError)>,
    stop_wait_ms: u64,
    inflight: RefCell<HashMap<String, Done>>,
    reported: RefCell<HashSet<String>>,
    stopping: Cell<bool>,
    abandoned: Cell<bool>,
}

fn marker_of(id: &str) -> String {
    format!("fleet:proposal:{id}")
}

fn is_ref(result: &ApplyResult) -> bool {
    !result.external_ref.is_empty()
}

pub fn create_effects(options: EffectsOptions) -> Rc<Effects> {
    Rc::new(Effects {
        storage: options.storage,
        registry: options.registry,
        log: options.log,
        on_fatal: options.on_fatal,
        stop_wait_ms: options.stop_wait_ms.unwrap_or(DEFAULT_STOP_WAIT_MS),
        inflight: RefCell::new(HashMap::new()),
        reported: RefCell::new(HashSet::new()),
        stopping: Cell::new(false),
        abandoned: Cell::new(false),
    })
}

enum Reconciled {
    Absent,
    Found(ApplyResult),
    CannotTell(String),
}

async fn reconciled(tool: &dyn EffectTool, proposal: &ProposalRecord) -> Reconciled {
    let marker = marker_of(&proposal.id);
    let Some(future) = tool.reconcile(&proposal.args, &marker) else {
        return Reconciled::CannotTell(format!("{} cannot reconcile", tool.name()));
    };
    match future.await {
        Ok(ReconcileResult::Absent) => Reconciled::Absent,
        Ok(ReconcileResult::Applied(found)) if is_ref(&found) => Reconciled::Found(found),
        Ok(ReconcileResult::CannotTell) => {
            Reconciled::CannotTell("reconcile cannot tell".to_string())
        }
        Ok(ReconcileResult::Applied(_)) => {
            Reconciled::CannotTell("reconcile returned an invalid result".to_string())
        }
        Err(error) => Reconciled::CannotTell(format!("reconcile: {error}")),
    }
}

impl Effects {
    fn log(&self, line: &str) {
        (self.log)(line);
    }

    fn fail(&self, error: &StorageError) {
        if self.abandoned.get() {
            self.log(&format!("effects: {}", error.message()));
        } else {
            (self.on_fatal)(error);
        }
    }

    fn end(
        &self,
        id: &str,
        status: EffectEnd,
        fields: &EffectFields,
        detail: &str,
    ) -> Result<(), StorageError> {
        if self.abandoned.get() {
            return Ok(());
        }
        let recorded = self
            .storage
            .end_effect(id, status, fields, &iso_string(now_ms()))?;
        let detail = if detail.is_empty() {
            String::new()
        } else {
            format!(": {detail}")
        };
        let suffix = if recorded {
            ""
        } else {
            " (not recorded: no longer executing)"
        };
        self.log(&format!("effect {id} {status}{detail}{suffix}"));
        Ok(())
    }

    async fn settled(
        &self,
        proposal: &ProposalRecord,
        tool: &dyn EffectTool,
    ) -> Result<bool, StorageError> {
        let result = reconciled(tool, proposal).await;
        if self.abandoned.get() {
            return Ok(true);
        }
        match result {
            Reconciled::Absent => return Ok(false),
            Reconciled::CannotTell(why) => {
                self.end(
                    &proposal.id,
                    EffectEnd::Unknown,
                    &EffectFields::default(),
                    &why,
                )?;
            }
            Reconciled::Found(found) => {
                let detail = format!("found {}", found.external_ref);
                self.end(
                    &proposal.id,
                    EffectEnd::Done,
                    &EffectFields {
                        external_ref: Some(found.external_ref),
                        failure: None,
                    },
                    &detail,
                )?;
            }
        }
        Ok(true)
    }

    async fn run(
        &self,
        proposal: ProposalRecord,
        tool: Rc<dyn EffectTool>,
    ) -> Result<(), StorageError> {
        let id = proposal.id.clone();
        let Some(attempt) = self.storage.begin_effect(&id)? else {
            return Ok(());
        };
        self.log(&format!("effect {id} intent committed (attempt {attempt})"));
        if attempt > 1 && self.settled(&proposal, tool.as_ref()).await? {
            return Ok(());
        }
        let verdict = match tool.check(&proposal.args, &proposal.preconditions).await {
            Ok(CheckResult::Ok) => Ok(()),
            Ok(CheckResult::Failed(failed)) if !failed.is_empty() => Err(failed),
            Ok(CheckResult::Failed(_)) => {
                Err("check: check returned neither ok nor { failed }".to_string())
            }
            Err(error) => Err(format!("check: {error}")),
        };
        if self.abandoned.get() {
            return Ok(());
        }
        if let Err(failed) = verdict {
            return self.end(
                &id,
                EffectEnd::Failed,
                &EffectFields {
                    external_ref: None,
                    failure: Some(failed.clone()),
                },
                &failed,
            );
        }
        if self.stopping.get() || self.storage.paused()? {
            let why = if self.stopping.get() {
                "daemon stopping"
            } else {
                "paused"
            };
            self.log(&format!("effect {id} left executing: {why}"));
            return Ok(());
        }
        let applied = match tool.apply(&proposal.args, &marker_of(&id)).await {
            Ok(result) if is_ref(&result) => Ok(result),
            Ok(_) => Err("apply returned no externalRef".to_string()),
            Err(error) => Err(error.to_string()),
        };
        let applied = match applied {
            Ok(applied) => applied,
            Err(message) => {
                if self.abandoned.get() {
                    return Ok(());
                }
                let failure = format!("apply: {message}");
                self.log(&format!("effect {id} {failure}; reconciling"));
                if !self.settled(&proposal, tool.as_ref()).await? {
                    self.end(
                        &id,
                        EffectEnd::Failed,
                        &EffectFields {
                            external_ref: None,
                            failure: Some(failure.clone()),
                        },
                        &failure,
                    )?;
                }
                return Ok(());
            }
        };
        if self.abandoned.get() {
            return Ok(());
        }
        self.log(&format!("effect {id} applied"));
        let detail = applied.external_ref.clone();
        self.end(
            &id,
            EffectEnd::Done,
            &EffectFields {
                external_ref: Some(applied.external_ref),
                failure: None,
            },
            &detail,
        )
    }

    fn try_dispatch(self: &Rc<Self>) -> Result<(), StorageError> {
        if self.stopping.get() || self.storage.paused()? {
            return Ok(());
        }
        for proposal in self.storage.executable_proposals()? {
            if self.inflight.borrow().contains_key(&proposal.id) {
                continue;
            }
            let tool = match self.registry.get(&proposal.tool) {
                Some(ToolEntry::Effect(tool)) if !proposal.tool.starts_with(RESERVED_PREFIX) => {
                    Rc::clone(tool)
                }
                _ => {
                    if self.reported.borrow_mut().insert(proposal.id.clone()) {
                        self.log(&format!(
                            "effect {} left {}: {} is not an effect tool of this daemon",
                            proposal.id, proposal.status, proposal.tool
                        ));
                    }
                    continue;
                }
            };
            let id = proposal.id.clone();
            let task_id = id.clone();
            let effects = Rc::clone(self);
            let done = spawn_eager(async move {
                let outcome = effects.run(proposal, tool).await;
                effects.inflight.borrow_mut().remove(&task_id);
                if let Err(error) = outcome {
                    effects.fail(&error);
                }
            });
            if !done.is_done() {
                self.inflight.borrow_mut().entry(id).or_insert(done);
            }
        }
        Ok(())
    }

    pub fn dispatch(self: &Rc<Self>) {
        if let Err(error) = self.try_dispatch() {
            self.fail(&error);
        }
    }

    pub async fn stop(&self) {
        self.stopping.set(true);
        let pending: Vec<Done> = self.inflight.borrow().values().cloned().collect();
        let all = async {
            for done in pending {
                done.wait().await;
            }
        };
        let _ = tokio::time::timeout(Duration::from_millis(self.stop_wait_ms), all).await;
        self.abandoned.set(true);
    }
}
