//! The scripted `ThreadPanes` stub of `thread-wake`, `thread-sleep` and
//! `thread-rotate`: global `status` and `screen`, reply queues, hooks that
//! stand for the TS tests reassigning `panes.state`, `panes.prompt` and
//! `panes.start`. Loaded after `common/threads.rs` as `scripted`.
#![allow(dead_code)]

use crate::support::{Env, setup_with};
use fleet::config::schema::ProjectSpec;
use fleet::daemon::exchange::ExchangePanes;
use fleet::daemon::panes::{PanePromptResult, PaneRequest, PaneStartResult, PaneStatus};
use fleet::daemon::socket::{CallError, CallResult, LocalFuture};
use fleet::daemon::tasks::Done;
use fleet::daemon::threads::ThreadDeps;
use fleet::runtime::AgentStatus;
use fleet::storage::db::{PaneFields, SessionEnd, SessionOutcome, Storage};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prompt {
    pub id: String,
    pub text: String,
    pub wait: Option<bool>,
}

/// A promise `state` awaits: settled by `finish`, rejected when `error` is set.
#[derive(Clone, Default)]
pub struct Gate {
    pub done: Done,
    pub error: Rc<RefCell<Option<CallError>>>,
}

impl Gate {
    pub fn open(&self) {
        self.done.finish();
    }

    pub fn reject(&self, error: CallError) {
        *self.error.borrow_mut() = Some(error);
        self.done.finish();
    }
}

pub type StateFn = Rc<dyn Fn() -> LocalFuture<'static, CallResult<PaneStatus>>>;
pub type ReplyWith = Rc<dyn Fn(&str) -> CallResult<PanePromptResult>>;
pub type PromptFn = Rc<dyn Fn() -> LocalFuture<'static, CallResult<PanePromptResult>>>;

pub struct Scripted {
    pub storage: Rc<Storage>,
    pub run_id: Cell<i64>,
    pub count: Cell<u32>,
    pub starts: RefCell<Vec<PaneRequest>>,
    pub start_replies: RefCell<VecDeque<CallResult<PaneStartResult>>>,
    pub on_start: RefCell<Option<Rc<dyn Fn()>>>,
    pub prompts: RefCell<Vec<Prompt>>,
    pub prompt_replies: RefCell<VecDeque<CallResult<PanePromptResult>>>,
    pub reply_with: RefCell<Option<ReplyWith>>,
    pub prompt_fn: RefCell<Option<PromptFn>>,
    pub status: RefCell<CallResult<PaneStatus>>,
    pub state_fn: RefCell<Option<StateFn>>,
    pub state_gate: RefCell<Option<Gate>>,
    pub screen: RefCell<String>,
    pub ended: RefCell<Vec<String>>,
    pub end_error: RefCell<Option<CallError>>,
    pub on_end: RefCell<Option<Rc<dyn Fn()>>>,
    pub ends_session: Cell<bool>,
    pub reads: Cell<u32>,
}

pub const IDLE: PaneStatus = PaneStatus::Agent(AgentStatus::Idle);
pub const WORKING: PaneStatus = PaneStatus::Agent(AgentStatus::Working);
pub const BLOCKED: PaneStatus = PaneStatus::Agent(AgentStatus::Blocked);
pub const UNKNOWN: PaneStatus = PaneStatus::Agent(AgentStatus::Unknown);
pub const DONE: PaneStatus = PaneStatus::Agent(AgentStatus::Done);

impl Scripted {
    pub fn set_status(&self, status: PaneStatus) {
        *self.status.borrow_mut() = Ok(status);
    }

    pub fn fail_status(&self, message: &str) {
        *self.status.borrow_mut() = Err(CallError::other(message));
    }

    pub fn set_screen(&self, screen: &str) {
        *self.screen.borrow_mut() = screen.to_string();
    }

    pub fn texts(&self) -> Vec<String> {
        self.prompts
            .borrow()
            .iter()
            .map(|prompt| prompt.text.clone())
            .collect()
    }

    pub fn prompt_ids(&self) -> Vec<String> {
        self.prompts
            .borrow()
            .iter()
            .map(|prompt| prompt.id.clone())
            .collect()
    }

    pub fn ended(&self) -> Vec<String> {
        self.ended.borrow().clone()
    }

    pub fn start_count(&self) -> usize {
        self.starts.borrow().len()
    }

    pub fn prompt_count(&self) -> usize {
        self.prompts.borrow().len()
    }
}

pub struct Handle(pub Rc<Scripted>);

impl ExchangePanes for Handle {
    fn start(&self, request: PaneRequest) -> LocalFuture<'static, CallResult<PaneStartResult>> {
        let stub = Rc::clone(&self.0);
        Box::pin(async move {
            let hook = stub.on_start.borrow().clone();
            if let Some(hook) = hook {
                hook();
            }
            stub.starts.borrow_mut().push(request.clone());
            let reply = stub.start_replies.borrow_mut().pop_front();
            let blocked = match reply {
                Some(Err(error)) => return Err(error),
                Some(Ok(PaneStartResult::Blocked { .. })) => true,
                Some(Ok(other @ (PaneStartResult::Paused | PaneStartResult::Failed { .. }))) => {
                    return Ok(other);
                }
                Some(Ok(PaneStartResult::Started { .. })) | None => false,
            };
            stub.count.set(stub.count.get() + 1);
            let session_id = format!("w{}", stub.count.get());
            stub.storage.begin_session(
                &session_id,
                stub.run_id.get(),
                "codex",
                Some(&PaneFields {
                    agent_name: request.name.clone(),
                    cwd: request.cwd.clone(),
                    thread: request.thread.clone(),
                }),
                None,
                None,
                None,
            )?;
            Ok(if blocked {
                PaneStartResult::Blocked { session_id }
            } else {
                PaneStartResult::Started { session_id }
            })
        })
    }

    fn prompt(
        &self,
        id: String,
        text: String,
        _timeout_ms: i64,
        wait: Option<bool>,
    ) -> LocalFuture<'static, CallResult<PanePromptResult>> {
        let stub = Rc::clone(&self.0);
        Box::pin(async move {
            stub.prompts.borrow_mut().push(Prompt {
                id,
                text: text.clone(),
                wait,
            });
            let hook = stub.prompt_fn.borrow().clone();
            if let Some(hook) = hook {
                return hook().await;
            }
            let reply_with = stub.reply_with.borrow().clone();
            if let Some(reply_with) = reply_with {
                return reply_with(&text);
            }
            let reply = stub.prompt_replies.borrow_mut().pop_front();
            reply.unwrap_or(Ok(PanePromptResult::Settled {
                status: AgentStatus::Idle,
            }))
        })
    }

    fn read(
        &self,
        _id: String,
        _source: &'static str,
        _lines: i64,
        _ansi: bool,
    ) -> LocalFuture<'static, CallResult<String>> {
        let stub = Rc::clone(&self.0);
        Box::pin(async move {
            stub.reads.set(stub.reads.get() + 1);
            Ok(stub.screen.borrow().clone())
        })
    }

    fn state(&self, _id: String) -> LocalFuture<'static, CallResult<PaneStatus>> {
        let stub = Rc::clone(&self.0);
        Box::pin(async move {
            let hook = stub.state_fn.borrow().clone();
            if let Some(hook) = hook {
                return hook().await;
            }
            let gate = stub.state_gate.borrow().clone();
            if let Some(gate) = gate {
                gate.done.wait().await;
                let error = gate.error.borrow().clone();
                if let Some(error) = error {
                    return Err(error);
                }
            }
            stub.status.borrow().clone()
        })
    }

    fn end_for_cleanup(&self, id: String) -> LocalFuture<'static, CallResult<bool>> {
        let ended = self.end(id);
        Box::pin(async move { ended.await.map(|_| true) })
    }

    fn end(&self, id: String) -> LocalFuture<'static, CallResult<&'static str>> {
        let stub = Rc::clone(&self.0);
        Box::pin(async move {
            stub.ended.borrow_mut().push(id.clone());
            let hook = stub.on_end.borrow().clone();
            if let Some(hook) = hook {
                hook();
            }
            let error = stub.end_error.borrow().clone();
            if let Some(error) = error {
                return Err(error);
            }
            if stub.ends_session.get() {
                stub.storage.end_session(
                    &id,
                    &SessionEnd {
                        outcome: SessionOutcome::Gone,
                        exit_code: None,
                        tokens: None,
                    },
                )?;
            }
            Ok("ended")
        })
    }
}

/// `setup_with` with the scripted panes in place of the shared stub.
pub fn scripted(
    projects: Vec<ProjectSpec>,
    ends_session: bool,
    extra: impl FnOnce(&mut ThreadDeps),
) -> (Env, Rc<Scripted>) {
    let slot: Rc<RefCell<Option<Rc<Scripted>>>> = Rc::default();
    let env = setup_with(projects, |deps| {
        let panes = Rc::new(Scripted {
            storage: Rc::clone(&deps.storage),
            run_id: Cell::new(0),
            count: Cell::new(0),
            starts: RefCell::default(),
            start_replies: RefCell::default(),
            on_start: RefCell::default(),
            prompts: RefCell::default(),
            prompt_replies: RefCell::default(),
            reply_with: RefCell::default(),
            prompt_fn: RefCell::default(),
            status: RefCell::new(Ok(IDLE)),
            state_fn: RefCell::default(),
            state_gate: RefCell::default(),
            // An input box that reads empty on Pi (its editor) and Codex (`›`).
            screen: RefCell::new("────\n \x1b[7m \x1b[0m\n────\n\n›".to_string()),
            ended: RefCell::default(),
            end_error: RefCell::default(),
            on_end: RefCell::default(),
            ends_session: Cell::new(ends_session),
            reads: Cell::new(0),
        });
        deps.panes = Rc::new(Handle(Rc::clone(&panes)));
        *slot.borrow_mut() = Some(panes);
        extra(deps);
    });
    let panes = slot.borrow_mut().take().expect("panes");
    panes.run_id.set(env.run_id);
    (env, panes)
}
