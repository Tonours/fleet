//! Focus the pane session that needs the owner.

use super::asks::{optional_text, record};
use super::panes::{PaneStateFn, PaneStatus};
use super::socket::{CallError, CallResult};
use crate::runtime::{AgentStatus, PaneRuntime};
use crate::storage::db::{SessionKind, Storage};
use crate::time::{iso_string, now_ms};
use serde_json::{Value, json};
use std::rc::Rc;

pub struct JumpDeps {
    pub storage: Rc<Storage>,
    pub herdr: Rc<dyn PaneRuntime>,
    pub pane_state: PaneStateFn,
    pub now: Option<Rc<dyn Fn() -> i64>>,
}

pub struct Jump {
    storage: Rc<Storage>,
    herdr: Rc<dyn PaneRuntime>,
    pane_state: PaneStateFn,
    now: Rc<dyn Fn() -> i64>,
}

#[derive(Clone)]
struct Pane {
    id: String,
    pane_id: String,
    name: String,
}

#[derive(PartialEq, Eq)]
enum State {
    Gone,
    Unreadable,
    Blocked,
    Other,
}

pub fn create_jump(deps: JumpDeps) -> Jump {
    Jump {
        storage: deps.storage,
        herdr: deps.herdr,
        pane_state: deps.pane_state,
        now: deps.now.unwrap_or_else(|| Rc::new(now_ms)),
    }
}

impl Jump {
    async fn state_of(&self, id: &str) -> CallResult<State> {
        match (self.pane_state)(id).await {
            Ok(PaneStatus::Gone) => Ok(State::Gone),
            Ok(PaneStatus::Agent(AgentStatus::Blocked)) => Ok(State::Blocked),
            Ok(PaneStatus::Agent(_)) => Ok(State::Other),
            Err(error @ CallError::Storage(_)) => Err(error),
            Err(CallError::Range(_)) => Ok(State::Gone),
            Err(_) => Ok(State::Unreadable),
        }
    }

    async fn needing(&self, panes: &[Pane]) -> CallResult<Option<Pane>> {
        let mut states = Vec::new();
        for pane in panes {
            states.push(self.state_of(&pane.id).await?);
        }
        for question in self.storage.pane_questions(&iso_string((self.now)()))? {
            let found = panes.iter().position(|pane| pane.id == question.session_id);
            if let Some(index) = found
                && states[index] != State::Gone
            {
                return Ok(Some(panes[index].clone()));
            }
        }
        Ok(states
            .iter()
            .position(|state| *state == State::Blocked)
            .map(|index| panes[index].clone()))
    }

    pub async fn jump(&self, params: Option<&Value>) -> CallResult<Value> {
        let session = optional_text(&record(params)?, "session")?;
        let runtime = self.herdr.name();
        let panes: Vec<Pane> = self
            .storage
            .open_sessions()?
            .into_iter()
            .filter(|row| row.runtime.as_deref() == Some(runtime))
            .filter_map(|row| match (row.kind, row.pane_id, row.agent_name) {
                (SessionKind::Pane, Some(pane_id), Some(name)) => Some(Pane {
                    id: row.id,
                    pane_id,
                    name,
                }),
                _ => None,
            })
            .collect();
        let target = match session {
            None => match self.needing(&panes).await? {
                Some(target) => target,
                None => return Err(CallError::range("no pane session needs you")),
            },
            Some(session) => {
                let target = panes.iter().find(|pane| pane.id == session).cloned();
                match target {
                    Some(target) if self.state_of(&target.id).await? != State::Gone => target,
                    _ => {
                        return Err(CallError::range(format!(
                            "no open pane session {session}; `fleet topo` lists them"
                        )));
                    }
                }
            }
        };
        self.herdr.agent_focus(&target.pane_id).await?;
        Ok(json!({ "session": target.id, "name": target.name }))
    }
}
