//! The idle ladder ([ADR 0039](../../../../docs/adr/0039-the-daemon-hands-the-chief-what-it-cannot-settle.md)):
//! a working thread whose pane stays idle gets one nudge, then one handover,
//! then one question for the chief, 30 minutes apart. The step never moves
//! backwards within 24 hours, so a thread gets each of them once a day.
//! An idle discussion with a report gets no nudge: after the same 30 minutes
//! the chief gets one question to resolve it.

use super::call_guard::named_loop;
use super::followups;
use super::panes::{PanePromptResult, PaneStateFn, PaneStatus};
use super::socket::{CallError, CallResult};
use super::tasks::{Done, spawn_eager};
use crate::runtime::AgentStatus;
use crate::storage::db::{
    LadderRow, NewQuestion, QuestionFrom, SessionKind, Storage, StorageError, ThreadKind,
    ThreadRecord, ThreadState,
};
use crate::time::{iso_string, now_ms, parse_ms};
use crate::tools::registry::LocalFuture;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Duration;
use tokio::task::JoinHandle;

const DEFAULT_SWEEP_MS: u64 = 60_000;
/// The idle time before each step: the same 30 minutes as the idle notification.
const IDLE_MS: i64 = 30 * 60_000;
const WINDOW_MS: i64 = 24 * 60 * 60_000;
const TASK_CHARS: usize = 300;
/// How long a plan waits for the owner before the one reminder.
pub const PLAN_REMIND_MS: i64 = 2 * 60 * 60_000;

pub const NUDGE: &str = "Fleet: your pane has been idle for 30 minutes while your thread is still working. Continue your task. If you are waiting on something, ask it with `fleet question`; if your work is finished, say so in your report.";

/// Types a text into a pane session: `(session, text)`.
pub type PromptFn =
    Rc<dyn Fn(String, String) -> LocalFuture<'static, CallResult<PanePromptResult>>>;
/// Hands a thread over to a fresh session: `(thread, step)`.
pub type HandoverFn = Rc<dyn Fn(String, String) -> LocalFuture<'static, CallResult<()>>>;

pub struct LadderDeps {
    pub storage: Rc<Storage>,
    pub pane_state: PaneStateFn,
    pub prompt: PromptFn,
    pub handover: HandoverFn,
    /// Whether a project's `idle-ladder` rule is on.
    pub rule_on: Rc<dyn Fn(&str) -> bool>,
    /// Whether a discussion has written a non-empty report.
    pub has_report: Rc<dyn Fn(&ThreadRecord) -> bool>,
    pub log: Rc<dyn Fn(&str)>,
    pub on_fatal: Rc<dyn Fn(&StorageError)>,
    pub sweep_ms: Option<u64>,
    pub now: Option<Rc<dyn Fn() -> i64>>,
}

pub struct Ladder {
    deps: LadderDeps,
    sweep_ms: u64,
    now: Rc<dyn Fn() -> i64>,
    inflight: RefCell<Option<Done>>,
    timer: RefCell<Option<JoinHandle<()>>>,
    stopped: Cell<bool>,
}

pub fn create_ladder(deps: LadderDeps) -> Rc<Ladder> {
    Rc::new(Ladder {
        sweep_ms: deps.sweep_ms.unwrap_or(DEFAULT_SWEEP_MS),
        now: deps.now.clone().unwrap_or_else(|| Rc::new(now_ms)),
        deps,
        inflight: RefCell::new(None),
        timer: RefCell::new(None),
        stopped: Cell::new(false),
    })
}

impl Ladder {
    fn log(&self, line: &str) {
        (self.deps.log)(line);
    }

    fn storage(&self) -> &Storage {
        &self.deps.storage
    }

    /// The working threads that sit idle, by thread, with the pane to type into;
    /// the threads whose pane could not be read are left out of both sets.
    async fn idle_threads(
        &self,
        now: i64,
    ) -> Result<(HashMap<String, (ThreadRecord, String)>, HashSet<String>), StorageError> {
        let mut idle = HashMap::new();
        let mut unread = HashSet::new();
        let mut candidates = Vec::new();
        for session in self.storage().open_sessions()? {
            let (SessionKind::Pane, Some(_), Some(id)) =
                (session.kind, &session.agent_name, &session.thread)
            else {
                continue;
            };
            let Some(thread) = self.storage().thread(id)? else {
                continue;
            };
            if !self.waits_for_nothing(&thread, now)? {
                continue;
            }
            candidates.push((thread, session.id));
        }
        let statuses = futures_util::future::join_all(
            candidates
                .iter()
                .map(|(_, session_id)| (self.deps.pane_state)(session_id)),
        )
        .await;
        for ((thread, session_id), status) in candidates.into_iter().zip(statuses) {
            match status {
                Ok(PaneStatus::Agent(AgentStatus::Idle | AgentStatus::Done)) => {
                    let Some(fresh) = self.storage().thread(&thread.id)? else {
                        continue;
                    };
                    let still_open = self.storage().session(&session_id)?.is_some_and(|session| {
                        session.ended_at.is_none()
                            && session.thread.as_deref() == Some(fresh.id.as_str())
                    });
                    if still_open && self.waits_for_nothing(&fresh, now)? {
                        idle.insert(fresh.id.clone(), (fresh, session_id));
                    }
                }
                Ok(_) => {}
                Err(CallError::Storage(error)) => return Err(error),
                Err(_) => {
                    unread.insert(thread.id);
                }
            }
        }
        Ok((idle, unread))
    }

    /// A working thread that waits for nothing, not a discussion that is done.
    /// A done claim waits as an open question; once answered, the thread is
    /// back on the ladder.
    fn waits_for_nothing(&self, thread: &ThreadRecord, now: i64) -> Result<bool, StorageError> {
        if thread.state != ThreadState::Working
            || thread.done_at.is_some()
            || thread.pr.as_ref().is_some_and(|pr| pr.waiting.is_some())
            || thread
                .limited_until
                .as_deref()
                .is_some_and(|until| parse_ms(until).is_none_or(|until| until > now))
            || !(self.deps.rule_on)(&thread.project)
        {
            return Ok(false);
        }
        Ok(!self.storage().watchdog_held(&thread.id)?
            && self.storage().open_thread_question(&thread.id)?.is_none())
    }

    async fn sweep_once(&self) -> Result<(), StorageError> {
        if self.stopped.get() || self.storage().paused()? {
            return Ok(());
        }
        let now = (self.now)();
        followups::sweep(self.storage(), now, &*self.deps.log)?;
        let at = iso_string(now);
        for id in self
            .storage()
            .remind_plan_questions(&iso_string(now - PLAN_REMIND_MS), &at)?
        {
            self.log(&format!("ladder: plan question {id} reminded to the owner"));
        }
        self.storage().ladder_prune(&iso_string(now - WINDOW_MS))?;
        let (idle, unread) = self.idle_threads(now).await?;
        let rows: HashMap<String, LadderRow> = self
            .storage()
            .ladder_rows()?
            .into_iter()
            .map(|row| (row.thread.clone(), row))
            .collect();
        let ending: Vec<_> = rows
            .iter()
            .filter(|(id, row)| {
                row.since.is_some() && !idle.contains_key(*id) && !unread.contains(*id)
            })
            .collect();
        let starting: Vec<_> = idle
            .keys()
            .filter(|id| rows.get(*id).is_none_or(|row| row.since.is_none()))
            .collect();
        if !ending.is_empty() || !starting.is_empty() {
            self.storage()
                .snapshot(true, || -> Result<(), StorageError> {
                    for (thread, _) in ending {
                        self.storage().ladder_end(thread, &at)?;
                    }
                    for thread in starting {
                        self.storage().ladder_begin(thread, &at)?;
                    }
                    Ok(())
                })?;
        }
        let mut candidates: Vec<_> = idle.into_values().collect();
        candidates.sort_by(|a, b| a.0.id.cmp(&b.0.id));
        for (thread, session) in candidates {
            if self.stopped.get() {
                return Ok(());
            }
            let Some(row) = rows.get(&thread.id).filter(|row| row.since.is_some()) else {
                continue;
            };
            let since = row.since.as_deref().and_then(parse_ms).unwrap_or(now);
            let step_at = row.step_at.as_deref().and_then(parse_ms).unwrap_or(since);
            let overdue = if thread.kind == ThreadKind::Discussion {
                now - since >= IDLE_MS && (self.deps.has_report)(&thread)
            } else {
                now - since.max(step_at) >= IDLE_MS
            };
            if !overdue {
                continue;
            }
            match (self.deps.pane_state)(&session).await {
                Ok(PaneStatus::Agent(AgentStatus::Idle | AgentStatus::Done)) => {}
                Ok(_) => {
                    self.storage().ladder_end(&thread.id, &at)?;
                    continue;
                }
                Err(CallError::Storage(error)) => return Err(error),
                Err(_) => {
                    let still_open = self.storage().session(&session)?.is_some_and(|open| {
                        open.ended_at.is_none()
                            && open.thread.as_deref() == Some(thread.id.as_str())
                    });
                    if !still_open {
                        self.storage().ladder_end(&thread.id, &at)?;
                    }
                    continue;
                }
            }
            if self.stopped.get() || self.storage().paused()? {
                return Ok(());
            }
            let Some(fresh) = self.storage().thread(&thread.id)? else {
                self.storage().ladder_end(&thread.id, &at)?;
                continue;
            };
            let still_open = self.storage().session(&session)?.is_some_and(|open| {
                open.ended_at.is_none() && open.thread.as_deref() == Some(fresh.id.as_str())
            });
            if !still_open || !self.waits_for_nothing(&fresh, now)? {
                self.storage().ladder_end(&thread.id, &at)?;
                continue;
            }
            if fresh.kind == ThreadKind::Discussion {
                if (self.deps.has_report)(&fresh) {
                    self.raise_report(&fresh, now)?;
                }
            } else {
                self.climb(&fresh, &session, row, now).await?;
            }
        }
        Ok(())
    }

    async fn climb(
        &self,
        thread: &ThreadRecord,
        session: &str,
        row: &LadderRow,
        now: i64,
    ) -> Result<(), StorageError> {
        let at = iso_string(now);
        let id = &thread.id;
        match row.step {
            0 => {
                match (self.deps.prompt)(session.to_string(), NUDGE.to_string()).await {
                    Ok(PanePromptResult::Paused) => return Ok(()),
                    Ok(PanePromptResult::RuntimeError { code, message }) => {
                        self.log(&format!(
                            "ladder: thread {id} nudge failed: {code}: {message}"
                        ));
                    }
                    Ok(PanePromptResult::Settled { .. }) => {
                        self.log(&format!("ladder: thread {id} nudged"));
                    }
                    Err(CallError::Storage(error)) => return Err(error),
                    Err(error) => {
                        self.log(&format!(
                            "ladder: thread {id} nudge failed: {}",
                            error.message()
                        ));
                    }
                }
                self.storage().ladder_advance(id, 1, &at)?;
            }
            1 => {
                let recovered = self
                    .storage()
                    .watchdog_recovered_since(id, &iso_string(now - WINDOW_MS))?;
                if let Some(recovered) = recovered {
                    self.log(&format!(
                        "ladder: thread {id} handover skipped: the watchdog recovered it at {recovered}"
                    ));
                } else {
                    let nudged = row.step_at.as_deref().unwrap_or(&row.updated_at);
                    let step = format!(
                        "Fleet idle ladder: the previous session went idle for 30 minutes, did not move after a nudge at {nudged}. Check `git status` and the thread's task, then continue it or ask what blocks you with `fleet question`."
                    );
                    match (self.deps.handover)(id.clone(), step).await {
                        Ok(()) => self.log(&format!("ladder: thread {id} handed over")),
                        Err(CallError::Storage(error)) => return Err(error),
                        Err(error) => {
                            // No fresh session to wait for: the chief decides now.
                            let failed = error.message();
                            self.log(&format!("ladder: thread {id} handover failed: {failed}"));
                            let tried =
                                format!("a nudge at {nudged}; the handover failed: {failed}");
                            self.raise(thread, &tried, now)?;
                            return self.storage().ladder_advance(id, 3, &at);
                        }
                    }
                }
                self.storage().ladder_advance(id, 2, &at)?;
            }
            2 => {
                let step_at = row.step_at.as_deref().unwrap_or(&row.updated_at);
                let recovered = self
                    .storage()
                    .watchdog_recovered_since(id, &iso_string(now - WINDOW_MS))?;
                let tried = match recovered {
                    Some(at) => {
                        format!("a nudge; handover skipped: the watchdog recovered it at {at}")
                    }
                    None => format!("a nudge and a fresh session at {step_at}"),
                };
                self.raise(thread, &tried, now)?;
                self.storage().ladder_advance(id, 3, &at)?;
            }
            _ => {}
        }
        Ok(())
    }

    /// The question for the chief, naming what was `tried`. Not escalated: the
    /// decider takes it, and its fallback escalates it when the chief leaves it.
    /// One a day per thread: the ladder reaches this step once in 24 hours.
    fn raise(&self, thread: &ThreadRecord, tried: &str, now: i64) -> Result<(), StorageError> {
        let id = &thread.id;
        let key = format!("ladder-{id}-{}", now / WINDOW_MS);
        let task: String = thread.task.chars().take(TASK_CHARS).collect();
        let text = format!(
            "Fleet idle ladder: thread {} ({id}) has been idle for 30 minutes again after {tried}. Task: {task}. Decide: hand it over with what it needs (`fleet thread handover {id} --step <text>`), resolve it if its work is done or moot (`fleet thread resolve {id}`), or answer this question (your answer is typed into its pane). Escalate it with your recommendation only if the owner alone can decide.",
            thread.slug
        );
        self.storage().record_question(&NewQuestion {
            id: format!("q{key}"),
            from: QuestionFrom::Thread(id.clone()),
            project: Some(thread.project.clone()),
            chain: "ladder".into(),
            digest: key,
            session_id: None,
            text,
            options: vec![],
            created_at: iso_string(now),
        })?;
        self.log(&format!("ladder: thread {id} raised to the chief"));
        Ok(())
    }

    /// The question for the chief about an idle discussion that has a report.
    /// One a day per thread: the id carries the day.
    fn raise_report(&self, thread: &ThreadRecord, now: i64) -> Result<(), StorageError> {
        let id = &thread.id;
        let key = format!("report-{id}-{}", now / WINDOW_MS);
        let text = format!(
            "Fleet idle ladder: discussion {} ({id}) has a report and has been idle for 30 minutes: it seems finished. Read the report (`fleet context --thread {id}`), then resolve it with `fleet thread resolve {id} --reason done`, or answer this question to continue it (your answer is typed into its pane).",
            thread.slug
        );
        let (_, created) = self.storage().record_question(&NewQuestion {
            id: format!("q{key}"),
            from: QuestionFrom::Thread(id.clone()),
            project: Some(thread.project.clone()),
            chain: "report".into(),
            digest: key,
            session_id: None,
            text,
            options: vec![],
            created_at: iso_string(now),
        })?;
        if created {
            self.log(&format!("ladder: discussion {id} raised to the chief"));
        }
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
                    if let Err(error) = this.sweep_once().await {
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
        *self.timer.borrow_mut() =
            Some(tokio::task::spawn_local(named_loop("ladder", async move {
                loop {
                    this.sweep().await;
                    if this.stopped.get() {
                        return;
                    }
                    tokio::time::sleep(Duration::from_millis(this.sweep_ms)).await;
                }
            })));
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
