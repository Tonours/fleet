use super::call_guard::named_loop;
use super::socket::{CallError, CallResult};
use super::tasks::{Done, spawn_eager};
use crate::config::schema::{AutomationMode, AutomationOn, AutomationSpec};
use crate::peer::caller::Caller;
use crate::storage::db::{
    AutomationResult, AutomationRun, ORDER_SUBJECT, OwnerEvent, Storage, StorageError,
};
use crate::time::{iso_string, now_ms};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Waker};
use std::time::Duration;
use tokio::task::JoinHandle;

const POLL_MS: u64 = 30_000;
const DAY_MS: i64 = 24 * 60 * 60_000;
const SLACK_CLAIM_MS: i64 = 10 * 60_000;
const KEPT_MS: i64 = 7 * DAY_MS;

#[derive(Debug)]
pub enum DispatchError {
    Refused(String),
    Uncertain(String),
    /// Nothing was done and the reason is temporary: a rule tries again later.
    Deferred(String),
}

impl DispatchError {
    pub fn message(&self) -> &str {
        match self {
            Self::Refused(message) | Self::Uncertain(message) | Self::Deferred(message) => message,
        }
    }
}

/// The thread holding a conflict event's branch, read from local state.
pub type HeldEvent =
    Rc<dyn Fn(OwnerEvent) -> Pin<Box<dyn Future<Output = Result<Option<String>, StorageError>>>>>;

pub type DispatchEvent =
    Rc<dyn Fn(OwnerEvent, String) -> Pin<Box<dyn Future<Output = Result<(), DispatchError>>>>>;

pub struct AutomationsDeps {
    pub storage: Rc<Storage>,
    pub rules: Vec<AutomationSpec>,
    pub act: DispatchEvent,
    pub held: HeldEvent,
    pub log: Rc<dyn Fn(&str)>,
    pub on_fatal: Rc<dyn Fn(&StorageError)>,
    pub poll_ms: Option<u64>,
    pub now: Option<Rc<dyn Fn() -> i64>>,
}

pub struct Automations {
    deps: AutomationsDeps,
    now: Rc<dyn Fn() -> i64>,
    inflight: RefCell<Option<Done>>,
    timer: RefCell<Option<JoinHandle<()>>>,
    stopped: Cell<bool>,
    waiting: RefCell<HashMap<(String, String), String>>,
}

pub fn create_automations(deps: AutomationsDeps) -> Rc<Automations> {
    Rc::new(Automations {
        now: deps.now.clone().unwrap_or_else(|| Rc::new(now_ms)),
        deps,
        inflight: RefCell::new(None),
        timer: RefCell::new(None),
        stopped: Cell::new(false),
        waiting: RefCell::new(HashMap::new()),
    })
}

fn pr_event_has_its_thread(rule: &AutomationSpec, event: &OwnerEvent) -> bool {
    matches!(
        rule.on,
        AutomationOn::Feedback | AutomationOn::Red | AutomationOn::Conflict
    ) && event.thread.is_some()
}

fn matches(rule: &AutomationSpec, event: &OwnerEvent, since: &str) -> bool {
    event.kind.as_str() == rule.on.as_str()
        && event.created_at.as_str() >= since
        && (rule.repos.is_empty() || rule.repos.contains(&event.text("repo").to_lowercase()))
        && !pr_event_has_its_thread(rule, event)
        && !(rule.on == AutomationOn::Thread
            && (event.subject.starts_with(ORDER_SUBJECT) || event.text("why") == "order"))
}

impl Automations {
    fn storage(&self) -> &Storage {
        &self.deps.storage
    }

    /// A specialist tick already took this PR event, or a live tick holds
    /// its sibling. An event on a specialist's repo that no tick took is the
    /// rule's: the specialist only gets what no live start rule covers.
    fn ticked(&self, event: &OwnerEvent) -> Result<bool, StorageError> {
        Ok(self
            .storage()
            .specialist_pr_owner(event)?
            .is_some_and(|owner| owner.tick.is_some() || owner.covered_by_live_sibling()))
    }

    pub async fn pass(&self) -> Result<(), StorageError> {
        let now = (self.now)();
        let at = iso_string(now);
        self.storage().reconcile_automation_runs(&at)?;
        if self.storage().paused()? {
            return Ok(());
        }
        self.storage()
            .prune_automation_runs(&iso_string(now - KEPT_MS))?;
        let rules: Vec<&AutomationSpec> = self
            .deps
            .rules
            .iter()
            .filter(|rule| rule.mode != AutomationMode::Off)
            .collect();
        let names: Vec<&str> = rules.iter().map(|rule| rule.name.as_str()).collect();
        self.storage().keep_automation_rules(&names)?;
        let mut since = Vec::with_capacity(rules.len());
        for rule in &rules {
            since.push(self.storage().automation_since(&rule.name, &at)?);
        }
        let open = self.storage().open_events()?;
        // An event that closed while a rule waited on it never comes back.
        self.waiting
            .borrow_mut()
            .retain(|(_, event), _| open.iter().any(|listed| listed.id == *event));
        for listed in open {
            if self.storage().delegated_event(&listed)? {
                continue;
            }
            for (rule, since) in rules.iter().zip(&since) {
                if self.stopped.get() {
                    return Ok(());
                }
                let Some(event) = self
                    .storage()
                    .event(&listed.id)?
                    .filter(|event| event.closed_at.is_none())
                else {
                    break;
                };
                if matches(rule, &event, since)
                    && !self.storage().automation_ran(&rule.name, &event.id)?
                    && match event.kind {
                        crate::storage::db::EventKind::Feedback => {
                            !self.ticked(&event)? && event.has_trusted_wake()
                        }
                        crate::storage::db::EventKind::Red
                        | crate::storage::db::EventKind::Conflict => !self.ticked(&event)?,
                        _ => self.storage().event_specialist(&event)?.is_none(),
                    }
                {
                    self.run(rule, &event).await?;
                }
            }
        }
        Ok(())
    }

    async fn run(&self, rule: &AutomationSpec, event: &OwnerEvent) -> Result<(), StorageError> {
        let now = (self.now)();
        let subject = event.subject.to_lowercase();
        let action = rule.on.action();
        let run = AutomationRun {
            automation: rule.name.clone(),
            event: event.id.clone(),
            subject: subject.clone(),
            outcome: if rule.mode == AutomationMode::Shadow {
                "shadowed"
            } else {
                "reserved"
            }
            .into(),
            detail: None,
            created_at: iso_string(now),
            action: Some(
                match rule.on {
                    AutomationOn::Feedback | AutomationOn::Red | AutomationOn::Conflict => "start",
                    AutomationOn::Thread => "retry-thread",
                    AutomationOn::Ticket => "retry-ticket",
                }
                .to_string(),
            ),
            settled_at: None,
        };
        if rule.mode == AutomationMode::Shadow {
            if self.storage().shadow_automation(&run)? {
                self.log(&format!(
                    "automation {}: would {action} on {} {}",
                    rule.name,
                    rule.on.as_str(),
                    event.subject
                ));
            }
            return Ok(());
        }
        if rule.on == AutomationOn::Conflict
            && let Some(holder) = (self.deps.held)(event.clone()).await?
        {
            let reason = format!("branch held by thread {holder}");
            if self.note_waiting(&rule.name, &event.id, &reason) {
                self.log(&format!(
                    "automation {}: waiting on {} {}: {reason}",
                    rule.name,
                    rule.on.as_str(),
                    event.subject
                ));
            }
            return Ok(());
        }
        if self.stopped.get()
            || self.storage().paused()?
            || !self.storage().reserve_automation(
                &run,
                &iso_string(now - SLACK_CLAIM_MS),
                &iso_string(now - DAY_MS),
                rule.per_day,
                rule.per_subject,
            )?
        {
            return Ok(());
        }
        if !self.is_waiting(&rule.name, &event.id) {
            self.log(&format!(
                "automation {}: {action} on {} {}",
                rule.name,
                rule.on.as_str(),
                event.subject
            ));
        }
        let dispatched = (self.deps.act)(event.clone(), action.to_string()).await;
        let result = match &dispatched {
            Ok(()) => AutomationResult::Completed,
            Err(error) => {
                let say = match error {
                    DispatchError::Deferred(reason) => {
                        self.note_waiting(&rule.name, &event.id, reason)
                    }
                    _ => true,
                };
                if say {
                    self.log(&format!(
                        "automation {}: {action} on {}: {}",
                        rule.name,
                        event.subject,
                        error.message()
                    ));
                }
                match error {
                    DispatchError::Refused(reason) => AutomationResult::Refused(reason),
                    DispatchError::Uncertain(reason) => AutomationResult::Uncertain(reason),
                    DispatchError::Deferred(reason) => AutomationResult::Deferred(reason),
                }
            }
        };
        if matches!(result, AutomationResult::Deferred(_)) {
            return self
                .storage()
                .finish_automation_run(&run, result, &iso_string((self.now)()));
        }
        self.waiting
            .borrow_mut()
            .remove(&(rule.name.clone(), event.id.clone()));
        self.storage()
            .finish_automation_run(&run, result, &iso_string((self.now)()))
    }

    fn is_waiting(&self, rule: &str, event: &str) -> bool {
        self.waiting
            .borrow()
            .contains_key(&(rule.to_string(), event.to_string()))
    }

    /// Records why a rule waits on an event, and tells whether that reason is new.
    fn note_waiting(&self, rule: &str, event: &str, reason: &str) -> bool {
        let mut waiting = self.waiting.borrow_mut();
        match waiting.entry((rule.to_string(), event.to_string())) {
            Entry::Occupied(entry) if entry.get() == reason => false,
            Entry::Occupied(mut entry) => {
                entry.insert(reason.to_string());
                true
            }
            Entry::Vacant(entry) => {
                entry.insert(reason.to_string());
                true
            }
        }
    }

    pub fn acknowledge(&self, caller: &Caller, event: &str) -> CallResult<Value> {
        if !matches!(caller, Caller::Owner) {
            return Err(CallError::refused(
                "only the OS owner can acknowledge an automation",
            ));
        }
        let outcome = self
            .storage()
            .acknowledge_automation(event, &iso_string((self.now)()))?;
        match outcome.as_deref() {
            Some("reserved") => Err(CallError::refused("automation is still in progress")),
            Some("acknowledged" | "acted" | "closed-unverified") => {
                Ok(json!({"event": event, "outcome": outcome}))
            }
            _ => Err(CallError::range(
                "event has no automation awaiting verification",
            )),
        }
    }

    fn log(&self, line: &str) {
        (self.deps.log)(line);
    }

    pub fn list(&self) -> Result<Value, StorageError> {
        let now = (self.now)();
        self.storage().reconcile_automation_runs(&iso_string(now))?;
        let runs = self
            .storage()
            .automation_runs_since(&iso_string(now - DAY_MS))?;
        let rules: Vec<Value> = self
            .deps
            .rules
            .iter()
            .map(|rule| {
                json!({
                    "name": rule.name,
                    "on": rule.on.as_str(),
                    "do": rule.on.action(),
                    "mode": rule.mode.as_str(),
                    "repos": rule.repos,
                    "limits": { "perDay": rule.per_day, "perSubject": rule.per_subject },
                    "description": rule.description,
                    "runs": runs.iter().filter(|run| run.automation == rule.name).collect::<Vec<_>>(),
                })
            })
            .collect();
        let orphan_runs: Vec<_> = runs
            .iter()
            .filter(|run| {
                !self
                    .deps
                    .rules
                    .iter()
                    .any(|rule| rule.name == run.automation)
            })
            .collect();
        Ok(json!({ "automations": rules, "orphanRuns": orphan_runs }))
    }

    pub async fn sweep(self: &Rc<Self>) {
        let existing = self.inflight.borrow().clone();
        let done = match existing {
            Some(done) => done,
            None => {
                let this = Rc::clone(self);
                let done = spawn_eager(async move {
                    if let Err(error) = this.pass().await {
                        this.stopped.set(true);
                        (this.deps.on_fatal)(&error);
                    }
                    *this.inflight.borrow_mut() = None;
                });
                if !done.is_done() {
                    *self.inflight.borrow_mut() = Some(done.clone());
                }
                done
            }
        };
        done.wait().await;
    }

    pub fn start(self: &Rc<Self>) {
        let this = Rc::clone(self);
        let mut task: Pin<Box<dyn Future<Output = ()>>> = Box::pin(async move {
            loop {
                this.sweep().await;
                if this.stopped.get() {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(this.deps.poll_ms.unwrap_or(POLL_MS)))
                    .await;
            }
        });
        let mut context = Context::from_waker(Waker::noop());
        if task.as_mut().poll(&mut context).is_pending() {
            *self.timer.borrow_mut() =
                Some(tokio::task::spawn_local(named_loop("automations", task)));
        }
    }

    pub async fn stop(&self) {
        self.stopped.set(true);
        if let Some(handle) = self.timer.borrow_mut().take() {
            handle.abort();
        }
        let inflight = self.inflight.borrow().clone();
        if let Some(done) = inflight {
            done.wait().await;
        }
    }
}
