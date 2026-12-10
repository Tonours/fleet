//! The brief of what changed while the owner was away, and its synthesis by the
//! interlocutor.

use super::call_guard::named_loop;
use super::daemon::{DaemonOneShotResult, OneShotRequest, outcome_name};
use super::exchange::INTERLOCUTOR;
use super::socket::{CallError, LocalFuture};
use super::tasks::{Done, spawn_eager};
use super::ticks::RunOneShot;
use crate::board::render::{clean, hours_away};
use crate::config::schema::AgentSpec;
use crate::harness::run::OneShotOutcome;
use crate::ids::uuid_v4;
use crate::json::js_stringify;
use crate::storage::db::{
    BriefRecord, BriefStatus, BriefSynthesis, NewBrief, Storage, StorageError, ThreadResolution,
    TickOutcome,
};
use crate::time::{iso_string, now_ms, parse_ms};
use serde_json::Value;
use std::cell::{Cell, RefCell};
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Waker};
use std::time::Duration;
use tokio::task::JoinHandle;

const SWEEP_MS: u64 = 60_000;
const AWAY_MS: i64 = 4 * 3_600_000;
const LIST_LINES: i64 = 100;
const TEXT_CHARS: usize = 200;
const SYNTHESIS_LINES: usize = 3;
const SYNTHESIS_TIMEOUT_MS: i64 = 120_000;
const OUTCOMES: [TickOutcome; 5] = [
    TickOutcome::Ok,
    TickOutcome::Error,
    TickOutcome::Timeout,
    TickOutcome::SpawnFailed,
    TickOutcome::OutputTooLarge,
];
const NOTHING: &str = "Nothing changed while you were away.";
const PENDING: &str = "synthesis pending";
const WAIT_PAUSED: &str = "synthesis waits: the fleet is paused";
const WAIT_STOPPED: &str = "synthesis waits: the daemon stopped";

fn no_interlocutor() -> String {
    format!("no synthesis: add agents/{INTERLOCUTOR}.md")
}

pub type HidIdle = Rc<dyn Fn() -> LocalFuture<'static, Result<i64, String>>>;

pub struct BriefDeps {
    pub storage: Rc<Storage>,
    pub agent: Option<AgentSpec>,
    pub cwd: Rc<dyn Fn(&AgentSpec) -> Result<String, String>>,
    pub run_one_shot: RunOneShot,
    pub hid_idle: HidIdle,
    pub log: Rc<dyn Fn(&str)>,
    pub on_fatal: Rc<dyn Fn(&StorageError)>,
    pub sweep_ms: Option<u64>,
    pub away_ms: Option<i64>,
    pub now: Option<Rc<dyn Fn() -> i64>>,
}

fn text(value: &str) -> String {
    clean(value).chars().take(TEXT_CHARS).collect()
}

fn capped(mut lines: Vec<String>, total: i64) -> Vec<String> {
    let shown = i64::try_from(lines.len()).unwrap_or(0);
    if total > shown {
        lines.push(format!("… and {} more", total - shown));
    }
    lines
}

pub fn changelog(storage: &Storage, since: &str, until: &str) -> Result<Vec<String>, StorageError> {
    let proposals = storage.proposal_changes(since, until, LIST_LINES)?;
    let questions = storage.answered_questions(since, until, LIST_LINES)?;
    let threads = storage.resolved_threads(since, until, LIST_LINES)?;
    let mut ticks: Vec<(String, Vec<(TickOutcome, i64)>)> = Vec::new();
    for count in storage.tick_counts(since, until)? {
        let index = match ticks.iter().position(|(agent, _)| *agent == count.agent) {
            Some(index) => index,
            None => {
                ticks.push((count.agent.clone(), Vec::new()));
                ticks.len() - 1
            }
        };
        let counts = &mut ticks[index].1;
        match counts
            .iter_mut()
            .find(|(outcome, _)| *outcome == count.outcome)
        {
            Some(entry) => entry.1 = count.count,
            None => counts.push((count.outcome, count.count)),
        }
    }
    let tick_lines: Vec<String> = ticks
        .iter()
        .map(|(agent, counts)| {
            let parts: Vec<String> = OUTCOMES
                .iter()
                .filter_map(|outcome| {
                    counts
                        .iter()
                        .find(|(found, _)| found == outcome)
                        .map(|(_, count)| format!("{count} {outcome}"))
                })
                .collect();
            let total: i64 = counts.iter().map(|(_, count)| count).sum();
            format!("{}: {total} ticks ({})", text(agent), parts.join(", "))
        })
        .collect();
    let tick_total = i64::try_from(tick_lines.len()).unwrap_or(0);
    let mut lines = capped(
        proposals
            .items
            .iter()
            .map(|change| {
                let outcome = &change.outcome;
                let reason = outcome.reason.map_or(String::new(), |reason| {
                    format!(" ({})", text(reason.as_str()))
                });
                let failure = outcome
                    .failure
                    .as_deref()
                    .map_or(String::new(), |failure| format!(": {}", text(failure)));
                format!(
                    "{}: {} {} {} — {}{reason}{failure}",
                    text(&change.agent),
                    outcome.status,
                    text(&outcome.tool),
                    text(&outcome.id),
                    text(&outcome.summary)
                )
            })
            .collect(),
        proposals.total,
    );
    lines.extend(capped(
        questions
            .items
            .iter()
            .map(|question| -> Result<String, StorageError> {
                let answer = question.answer.as_ref();
                let shown = answer
                    .and_then(|answer| answer.key.as_deref().or(answer.text.as_deref()))
                    .unwrap_or("");
                Ok(format!(
                    "{}: answered — {} → {}",
                    text(&storage.asker_label(&question.from)?),
                    text(&question.text),
                    text(shown)
                ))
            })
            .collect::<Result<_, _>>()?,
        questions.total,
    ));
    lines.extend(capped(
        tick_lines.into_iter().take(LIST_LINES as usize).collect(),
        tick_total,
    ));
    lines.extend(capped(
        threads
            .items
            .iter()
            .map(|thread| {
                let resolution = thread
                    .resolution
                    .map_or("resolved", ThreadResolution::as_str);
                let pr = thread
                    .pr
                    .as_ref()
                    .map_or(String::new(), |pr| format!(", PR #{}", pr.number));
                format!(
                    "{}/{}: {resolution}{pr}",
                    text(&thread.project),
                    text(&thread.slug)
                )
            })
            .collect(),
        threads.total,
    ));
    let changes = storage.changed_ci(since, until, LIST_LINES)?;
    lines.extend(capped(
        changes.items.iter().map(|c| c.timeline(until)).collect(),
        changes.total,
    ));
    Ok(lines)
}

pub fn synthesis_prompt(role: &str, brief: &BriefRecord) -> String {
    let changes = Value::Array(brief.changes.iter().cloned().map(Value::String).collect());
    [
        role.to_string(),
        String::new(),
        format!(
            "You are {INTERLOCUTOR}, writing the brief for the owner, back after {} h away (since {}).",
            hours_away(&brief.since, &brief.until),
            brief.since
        ),
        "Write exactly three short lines that synthesize the changes below for the owner: plain text, no heading, no list markers.".to_string(),
        "Reply with the three lines only; do not run commands.".to_string(),
        format!("Changes, as JSON: {}", js_stringify(&changes)),
    ]
    .join("\n")
}

pub fn synthesis_of(result: &DaemonOneShotResult) -> BriefSynthesis {
    let retry = |note: &str| BriefSynthesis {
        status: BriefStatus::Retry,
        synthesis: None,
        note: Some(note.to_string()),
    };
    let DaemonOneShotResult::Done { result, .. } = result else {
        return retry(WAIT_PAUSED);
    };
    if result.outcome == OneShotOutcome::Interrupted {
        return retry(WAIT_STOPPED);
    }
    if result.outcome != OneShotOutcome::Ok {
        let detail = result
            .error
            .as_deref()
            .map_or(String::new(), |error| format!(": {error}"));
        return BriefSynthesis {
            status: BriefStatus::Failed,
            synthesis: None,
            note: Some(format!(
                "synthesis failed: {}{detail}",
                outcome_name(result.outcome)
            )),
        };
    }
    let lines: Vec<String> = result
        .text
        .as_deref()
        .unwrap_or("")
        .split('\n')
        .map(text)
        .filter(|line| !line.is_empty())
        .take(SYNTHESIS_LINES)
        .collect();
    if lines.is_empty() {
        BriefSynthesis {
            status: BriefStatus::Failed,
            synthesis: None,
            note: Some("synthesis failed: empty reply".to_string()),
        }
    } else {
        BriefSynthesis {
            status: BriefStatus::Done,
            synthesis: Some(lines),
            note: None,
        }
    }
}

pub struct Briefs {
    deps: BriefDeps,
    sweep_ms: u64,
    away_ms: i64,
    now: Rc<dyn Fn() -> i64>,
    last_failure: RefCell<Option<String>>,
    synthesizing: RefCell<Option<Done>>,
    inflight: RefCell<Option<Done>>,
    timer: RefCell<Option<JoinHandle<()>>>,
    stopped: Cell<bool>,
}

pub fn create_briefs(deps: BriefDeps) -> Rc<Briefs> {
    Rc::new(Briefs {
        sweep_ms: deps.sweep_ms.unwrap_or(SWEEP_MS),
        away_ms: deps.away_ms.unwrap_or(AWAY_MS),
        now: deps.now.clone().unwrap_or_else(|| Rc::new(now_ms)),
        deps,
        last_failure: RefCell::new(None),
        synthesizing: RefCell::new(None),
        inflight: RefCell::new(None),
        timer: RefCell::new(None),
        stopped: Cell::new(false),
    })
}

impl Briefs {
    fn log(&self, line: &str) {
        (self.deps.log)(line);
    }

    fn fail(&self, error: &CallError) {
        match error {
            CallError::Storage(error) => {
                self.stopped.set(true);
                (self.deps.on_fatal)(error);
            }
            other => self.log(&format!("brief: {}", other.message())),
        }
    }

    fn wait(&self, brief: &BriefRecord, note: &str) -> Result<(), StorageError> {
        if brief.status != BriefStatus::Retry || brief.note.as_deref() != Some(note) {
            self.deps.storage.set_brief_synthesis(
                &brief.id,
                &BriefSynthesis {
                    status: BriefStatus::Retry,
                    synthesis: None,
                    note: Some(note.to_string()),
                },
            )?;
        }
        Ok(())
    }

    async fn synthesize(&self, agent: &AgentSpec, brief: &BriefRecord) -> Result<(), CallError> {
        let cwd = (self.deps.cwd)(agent).map_err(CallError::Other)?;
        let request = OneShotRequest {
            label: Default::default(),
            ask: None,
            harness: agent.harness.clone(),
            prompt: synthesis_prompt(&agent.role, brief),
            cwd,
            timeout_ms: SYNTHESIS_TIMEOUT_MS,
            agent: Some(INTERLOCUTOR.to_string()),
            chain: Some(brief.id.clone()),
            stack: None,
        };
        let result = match (self.deps.run_one_shot)(request).await {
            Ok(result) => result,
            Err(CallError::Storage(error)) => return Err(CallError::Storage(error)),
            Err(error) => DaemonOneShotResult::Done {
                result: crate::harness::run::OneShotResult {
                    outcome: OneShotOutcome::Error,
                    exit_code: None,
                    text: None,
                    usage: None,
                    error: Some(error.message().to_string()),
                },
                session_id: None,
            },
        };
        let interrupted = matches!(
            &result,
            DaemonOneShotResult::Done { result, .. } if result.outcome == OneShotOutcome::Interrupted
        );
        let synthesis = if interrupted && self.deps.storage.paused()? {
            synthesis_of(&DaemonOneShotResult::Paused)
        } else {
            synthesis_of(&result)
        };
        if self
            .deps
            .storage
            .set_brief_synthesis(&brief.id, &synthesis)?
        {
            self.log(&format!(
                "brief {}: {}",
                brief.id,
                synthesis.note.as_deref().unwrap_or("synthesis done")
            ));
        }
        Ok(())
    }

    fn resume(self: &Rc<Self>) -> Result<(), StorageError> {
        if self.stopped.get() || self.synthesizing.borrow().is_some() {
            return Ok(());
        }
        let Some(brief) = self.deps.storage.latest_brief()? else {
            return Ok(());
        };
        if brief.status != BriefStatus::Pending && brief.status != BriefStatus::Retry {
            return Ok(());
        }
        let Some(agent) = self.deps.agent.clone() else {
            return self.wait(&brief, &no_interlocutor());
        };
        if self.deps.storage.paused()? {
            return self.wait(&brief, WAIT_PAUSED);
        }
        let briefs = Rc::clone(self);
        let done = spawn_eager(async move {
            if let Err(error) = briefs.synthesize(&agent, &brief).await {
                briefs.fail(&error);
            }
            *briefs.synthesizing.borrow_mut() = None;
        });
        if !done.is_done() {
            *self.synthesizing.borrow_mut() = Some(done);
        }
        Ok(())
    }

    fn record(&self, since: &str, until: &str, seen_at: &str) -> Result<(), StorageError> {
        let changes = changelog(&self.deps.storage, since, until)?;
        let id = uuid_v4();
        let empty = changes.is_empty();
        let count = changes.len();
        self.deps.storage.record_brief(&NewBrief {
            id: id.clone(),
            since: since.to_string(),
            until: until.to_string(),
            created_at: until.to_string(),
            changes,
            status: if empty {
                BriefStatus::Done
            } else {
                BriefStatus::Pending
            },
            note: if empty { NOTHING } else { PENDING }.to_string(),
            seen_at: seen_at.to_string(),
        })?;
        self.log(&format!(
            "brief {id}: back after {} h, {count} changes",
            hours_away(since, until)
        ));
        Ok(())
    }

    async fn sample(self: &Rc<Self>) -> Result<(), StorageError> {
        let idle = match (self.deps.hid_idle)().await {
            Ok(idle) => idle,
            Err(text) => {
                if self.last_failure.borrow().as_deref() != Some(text.as_str()) {
                    self.log(&format!("brief: cannot read the idle time: {text}"));
                }
                *self.last_failure.borrow_mut() = Some(text);
                return self.resume();
            }
        };
        *self.last_failure.borrow_mut() = None;
        if self.stopped.get() {
            return Ok(());
        }
        let now = (self.now)();
        let input_at = iso_string(now - idle);
        let seen = self.deps.storage.owner_seen_at()?;
        let gap = seen.as_deref().map_or(0, |seen| {
            parse_ms(&input_at).unwrap_or(0) - parse_ms(seen).unwrap_or(0)
        });
        match &seen {
            Some(seen) if gap >= self.away_ms => {
                self.record(seen, &iso_string(now), &input_at)?;
            }
            None => self.deps.storage.set_owner_seen_at(&input_at)?,
            Some(_) if gap > 0 => self.deps.storage.set_owner_seen_at(&input_at)?,
            Some(_) => {}
        }
        self.resume()
    }

    pub async fn sweep(self: &Rc<Self>) {
        if self.stopped.get() {
            return;
        }
        let existing = self.inflight.borrow().clone();
        let done = match existing {
            Some(done) => done,
            None => {
                let briefs = Rc::clone(self);
                let done = spawn_eager(async move {
                    if let Err(error) = briefs.sample().await {
                        briefs.fail(&CallError::Storage(error));
                    }
                    *briefs.inflight.borrow_mut() = None;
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
        let briefs = Rc::clone(self);
        let mut task: Pin<Box<dyn Future<Output = ()>>> = Box::pin(async move {
            loop {
                briefs.sweep().await;
                if briefs.stopped.get() {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(briefs.sweep_ms)).await;
            }
        });
        // TS `loop()` calls `run()` at once: the first sample starts before
        // `start` returns.
        let mut context = Context::from_waker(Waker::noop());
        if task.as_mut().poll(&mut context).is_pending() {
            *self.timer.borrow_mut() = Some(tokio::task::spawn_local(named_loop("briefs", task)));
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
        let synthesizing = self.synthesizing.borrow().clone();
        if let Some(done) = synthesizing {
            done.wait().await;
        }
    }
}
