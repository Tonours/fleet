//! The owner stops the answer of one message. What was written stays with the turn, and what the
//! run already did is not undone.
use super::{check, stale};
use crate::daemon::{
    daemon::Core,
    socket::{CallError, CallResult},
};
use crate::storage::db::Storage;
use serde::Deserialize;
use serde_json::{Value, json};

pub(crate) const METHOD: &str = "desktop-stop";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Stop {
    epoch: String,
    operation: String,
}

/// Ends the turn before its run: from then on that run may no longer act for the owner. A turn that
/// has ended comes back as it is.
pub(in crate::daemon) fn call(
    db: &Storage,
    core: &Core,
    params: Option<Value>,
) -> CallResult<Value> {
    let Stop { epoch, operation } = serde_json::from_value(params.unwrap_or_default())
        .map_err(|_| CallError::range("Invalid desktop parameters"))?;
    let live = core.live_turns.borrow().get(&operation).cloned();
    let written = live.as_ref().map_or("", |live| live.text.trim());
    let session = db.snapshot(true, || -> CallResult<Option<String>> {
        check(epoch == db.journal_epoch()?)?;
        let turn = db.desktop_operation(&operation)?.ok_or_else(stale)?;
        check(db.advice(&operation)?.is_none())?;
        if turn.state != "pending" {
            return Ok(None);
        }
        let session = db.desktop_operation_session(&operation)?;
        db.stop_turn(&operation, written)?;
        if let Some(steps) = live.clone().and_then(|mut live| live.finalize_steps()) {
            db.save_turn_steps(&operation, &steps)?;
        }
        Ok(session.and_then(|(_, session)| session))
    })?;
    core.live_turns.borrow_mut().remove(&operation);
    if let Some(session) = session {
        core.stop_run(&session);
    }
    Ok(json!({"version":1,"turn":db.desktop_operation(&operation)?}))
}
