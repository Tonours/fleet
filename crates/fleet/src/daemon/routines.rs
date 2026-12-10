//! The incident rule of the scheduled routines (`[sources] routines`), run every
//! minute over the rows the reader returns. One report opens an incident (a
//! failed or interrupted run, or two missed slots), one closes it (a run that
//! succeeds again); nothing else is recorded while it is open.
//!
//! The state is the last recorded report of the routine, read by insertion
//! order and by exact subject prefix: it survives a restart and no date can
//! move it. The rule compares run identities (`<run>:<state>`), never times.
//! Only the ten-minute confirmation of `late` lives in memory.

use super::call_guard::named_loop;
use super::slack::redact::redact;
use super::tasks::{Done, spawn_eager};
use crate::sources::routines::{RoutineRow, Routines};
use crate::storage::db::{ROUTINE_SUBJECT, Storage, StorageError};
use crate::time::{iso_string, now_ms};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Duration;
use tokio::task::JoinHandle;

const DEFAULT_SWEEP_MS: u64 = 60_000;
/// How long two missed slots must have been seen before `late` is reported.
pub const LATE_CONFIRM_MS: i64 = 10 * 60_000;
/// A longer pause between two sweeps (sleep, restart) starts the count again.
pub const SWEEP_GAP_MS: i64 = 5 * 60_000;
const SUMMARY_CHARS: usize = 200;

pub struct RoutineWatchOptions {
    pub storage: Rc<Storage>,
    /// The reader of the run records; `None` when `[sources] routines` is unset.
    pub routines: Rc<dyn Fn() -> Option<Routines>>,
    pub log: Rc<dyn Fn(&str)>,
    pub on_fatal: Rc<dyn Fn(&StorageError)>,
    pub sweep_ms: Option<u64>,
    pub now: Option<Rc<dyn Fn() -> i64>>,
}

pub struct RoutineWatch {
    storage: Rc<Storage>,
    routines: Rc<dyn Fn() -> Option<Routines>>,
    log: Rc<dyn Fn(&str)>,
    on_fatal: Rc<dyn Fn(&StorageError)>,
    sweep_ms: u64,
    now: Rc<dyn Fn() -> i64>,
    /// Since when each routine (name, label) has been seen with two slots missed.
    late: RefCell<HashMap<(String, String), i64>>,
    last_sweep: Cell<Option<i64>>,
    inflight: RefCell<Option<Done>>,
    timer: RefCell<Option<JoinHandle<()>>>,
    stopped: Cell<bool>,
}

pub fn create_routine_watch(options: RoutineWatchOptions) -> Rc<RoutineWatch> {
    Rc::new(RoutineWatch {
        storage: options.storage,
        routines: options.routines,
        log: options.log,
        on_fatal: options.on_fatal,
        sweep_ms: options.sweep_ms.unwrap_or(DEFAULT_SWEEP_MS),
        now: options.now.unwrap_or_else(|| Rc::new(now_ms)),
        late: RefCell::new(HashMap::new()),
        last_sweep: Cell::new(None),
        inflight: RefCell::new(None),
        timer: RefCell::new(None),
        stopped: Cell::new(false),
    })
}

/// The state part of an identity `<run>:<state>`; a run may hold `:` itself.
fn state_of(identity: &str) -> &str {
    identity.rsplit_once(':').map_or("", |(_, state)| state)
}

fn clip(text: &str) -> String {
    redact(text).chars().take(SUMMARY_CHARS).collect()
}

fn failed_text(row: &RoutineRow, label: &str, state: &str) -> String {
    let how = match (row.exit, row.signal.as_deref()) {
        _ if state == "interrupted" => "was interrupted".to_string(),
        (_, Some(signal)) => format!("was killed by {signal}"),
        (Some(code), _) => format!("failed with exit code {code}"),
        _ => "failed".to_string(),
    };
    let mut text = format!(
        "Routine {} ({label}) {how}, run started {}.",
        row.name,
        row.started.as_deref().unwrap_or("at an unknown time")
    );
    if let Some(summary) = row.summary.as_deref().filter(|s| !s.is_empty()) {
        text.push_str(&format!(" {}", clip(summary)));
    }
    text
}

fn late_text(row: &RoutineRow, label: &str) -> String {
    let last = match (&row.started, row.identity.as_deref().map(state_of)) {
        (Some(started), Some(state)) => format!("last run started {started}, {state}"),
        _ => "no run yet".to_string(),
    };
    format!(
        "Routine {} ({label}) is late: missed {} and {}; {last}.",
        row.name, row.missed_at[0], row.missed_at[1]
    )
}

fn recovered_text(row: &RoutineRow, label: &str) -> String {
    format!(
        "Routine {} ({label}) recovered: the run started {} ended ok.",
        row.name,
        row.started.as_deref().unwrap_or("at an unknown time")
    )
}

/// One report to record: its kind, the end of its subject, its text and `seen`.
struct Incident<'a> {
    kind: &'a str,
    key: &'a str,
    text: String,
    seen: &'a str,
}

impl RoutineWatch {
    fn record(
        &self,
        row: &RoutineRow,
        label: &str,
        incident: Incident<'_>,
        now: i64,
    ) -> Result<(), StorageError> {
        let Incident {
            kind,
            key,
            text,
            seen,
        } = incident;
        let subject = format!("{ROUTINE_SUBJECT}{}:{label}:{kind}:{key}", row.name);
        let body: Value = json!({
            "agent": "routines",
            "trigger": format!("{} {kind}", row.name),
            "text": text,
            "routine": row.name,
            "label": label,
            "kind": kind,
            "seen": seen,
        });
        self.storage
            .record_report(&crate::ids::ulid(now), &subject, &body, &iso_string(now))?;
        Ok(())
    }

    /// Whether two slots have been missed for ten minutes with no gap between sweeps.
    fn late_confirmed(&self, row: &RoutineRow, label: &str, now: i64) -> bool {
        let mut late = self.late.borrow_mut();
        let since = *late
            .entry((row.name.clone(), label.to_string()))
            .or_insert(now);
        now - since >= LATE_CONFIRM_MS
    }

    /// `still_late` collects the routines this sweep saw settled and late.
    fn judge(
        &self,
        row: &RoutineRow,
        now: i64,
        still_late: &mut HashSet<(String, String)>,
    ) -> Result<(), StorageError> {
        let Some(label) = row.label.as_deref() else {
            return Ok(());
        };
        let identity = row.identity.as_deref();
        let state = identity.map(state_of);
        let last = self.storage.latest_routine_report(&row.name, label)?;
        let kind = last.as_ref().map(|report| report.text("kind"));
        let seen = last.as_ref().map(|report| report.text("seen"));
        let is_new = identity.is_some_and(|id| Some(id) != seen);
        let late = row.late && row.missed_at.len() >= 2;
        if late {
            still_late.insert((row.name.clone(), label.to_string()));
        }
        match kind {
            Some("failed" | "late") => {
                if state == Some("ok") && is_new {
                    let run = row.run.as_deref().unwrap_or_default();
                    let incident = Incident {
                        kind: "recovered",
                        key: run,
                        text: recovered_text(row, label),
                        seen: identity.unwrap_or_default(),
                    };
                    self.record(row, label, incident, now)?;
                }
            }
            _ => {
                if let (Some(identity), Some(state @ ("failed" | "interrupted"))) =
                    (identity, state)
                    && is_new
                {
                    let run = row.run.as_deref().unwrap_or_default();
                    let incident = Incident {
                        kind: "failed",
                        key: run,
                        text: failed_text(row, label, state),
                        seen: identity,
                    };
                    self.record(row, label, incident, now)?;
                } else if late && self.late_confirmed(row, label, now) {
                    let key = format!("{}:{}", identity.unwrap_or("none"), row.missed_at[1]);
                    let incident = Incident {
                        kind: "late",
                        key: &key,
                        text: late_text(row, label),
                        seen: identity.unwrap_or_default(),
                    };
                    self.record(row, label, incident, now)?;
                }
            }
        }
        Ok(())
    }

    /// One pass of the rule. A routine whose row is not `settled` waits for the next.
    pub fn sweep_once(&self) -> Result<(), StorageError> {
        let now = (self.now)();
        let Some(read) = (self.routines)() else {
            return Ok(());
        };
        let gap = self
            .last_sweep
            .replace(Some(now))
            .is_some_and(|last| now < last || now - last > SWEEP_GAP_MS);
        if gap {
            self.late.borrow_mut().clear();
        }
        let Routines::Reading { rows, .. } = read else {
            self.late.borrow_mut().clear();
            return Ok(());
        };
        let mut still_late = HashSet::new();
        for row in &rows {
            if row.settled {
                self.judge(row, now, &mut still_late)?;
            }
        }
        // Absent, unreadable, unsettled or no longer late: the ten minutes start again.
        self.late
            .borrow_mut()
            .retain(|key, _| still_late.contains(key));
        Ok(())
    }

    /// One sweep at a time: a call during a sweep waits for it.
    pub async fn sweep(self: &Rc<Self>) {
        let existing = self.inflight.borrow().clone();
        let done = match existing {
            Some(done) => done,
            None => {
                let this = Rc::clone(self);
                let done = spawn_eager(async move {
                    if let Err(error) = this.sweep_once() {
                        this.stopped.set(true);
                        (this.on_fatal)(&error);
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
        (self.log)("routines: incident rule started");
        *self.timer.borrow_mut() = Some(tokio::task::spawn_local(named_loop(
            "routines",
            async move {
                loop {
                    this.sweep().await;
                    if this.stopped.get() {
                        return;
                    }
                    tokio::time::sleep(Duration::from_millis(this.sweep_ms)).await;
                }
            },
        )));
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
