//! The owner's commands on a thread that the balancer placed on another
//! machine: the same command, run by the Fleet that has the thread.

use super::asks::{record, text, thread_elsewhere};
use super::dispatch::Dispatcher;
use super::machine::CALL;
use super::machine_link::LinkError;
use super::socket::{CallError, CallResult, Method, Methods};
use crate::peer::caller::Caller;
use crate::storage::db::{DispatchRecord, Storage};
use serde_json::{Value, json};
use std::rc::Rc;
use std::time::{Duration, Instant};

/// Less than this left is too little to send anything.
const LEAST: Duration = Duration::from_secs(1);

struct Relayed {
    method: &'static str,
    /// The parameter that names the thread.
    key: &'static str,
    /// Shorter than what the command waits for its answer, and than the 8 s
    /// after which it reads again.
    within: Duration,
    changes: bool,
}

const RELAYED: [Relayed; 5] = [
    relayed("thread-steer", "id", 9, true),
    relayed("thread-resolve", "id", 290, true),
    relayed("thread-sleep", "id", 290, true),
    relayed("thread-cost", "id", 290, false),
    relayed("context", "thread", 7, false),
];

const fn relayed(method: &'static str, key: &'static str, within: u64, changes: bool) -> Relayed {
    Relayed {
        method,
        key,
        within: Duration::from_secs(within),
        changes,
    }
}

/// Sends each relayed method to the machine of its thread, when the owner asks
/// and the thread is not here. Any other call runs as before.
pub fn relay_methods(methods: &mut Methods, storage: &Rc<Storage>, dispatcher: &Rc<Dispatcher>) {
    for relayed in &RELAYED {
        let Some(method) = methods.get_mut(relayed.method) else {
            continue;
        };
        let (here, storage, dispatcher) = (
            Rc::clone(&method.handler),
            Rc::clone(storage),
            Rc::clone(dispatcher),
        );
        *method = Method {
            access: method.access,
            handler: Rc::new(move |params, ctx| {
                let there = target(&storage, relayed.key, params.as_ref());
                if matches!(there, Ok(None)) || !matches!((ctx.caller)(), Caller::Owner) {
                    return here(params, ctx);
                }
                let dispatcher = Rc::clone(&dispatcher);
                Box::pin(async move {
                    let Some(there) = there? else {
                        return Ok(Value::Null);
                    };
                    send(&dispatcher, relayed, &there, params.as_ref(), ctx.since).await
                })
            }),
        };
    }
}

/// The thread on another machine that the call names, if any.
fn target(
    storage: &Storage,
    key: &str,
    params: Option<&Value>,
) -> CallResult<Option<DispatchRecord>> {
    match params.and_then(|params| params[key].as_str()) {
        Some(reference) => thread_elsewhere(storage, reference),
        None => Ok(None),
    }
}

async fn send(
    dispatcher: &Dispatcher,
    relayed: &Relayed,
    there: &DispatchRecord,
    params: Option<&Value>,
    since: Instant,
) -> CallResult<Value> {
    let name = format!("{}/{}", there.project, there.slug);
    let mut params = record(params)?;
    params.insert(relayed.key.into(), json!(there.thread));
    let asked = json!({
        "fleet": there.fleet,
        "dispatch": there.id,
        "method": relayed.method,
        "params": params,
    });
    let left = relayed.within.saturating_sub(since.elapsed());
    if left < LEAST {
        return Err(CallError::other(format!(
            "{name}: nothing was sent, this machine was too slow to answer; try again"
        )));
    }
    let answer = match dispatcher.ask(&there.ssh, CALL, asked, left).await {
        Ok(answer) => answer,
        Err(error) => {
            dispatcher.log(&format!("{} {}: {error}", there.id, relayed.method));
            return Err(match error {
                LinkError::NotSent(_) => CallError::other(format!(
                    "{name}: nothing was sent, its machine does not answer; try again later"
                )),
                LinkError::Unknown(_) if relayed.changes => CallError::other(format!(
                    "{name}: not confirmed; read it with `fleet context --thread {}` before you send it again",
                    text(&params, relayed.key)?
                )),
                LinkError::Unknown(_) => {
                    CallError::other(format!("{name}: its machine did not answer; try again"))
                }
                // The command would send the same words again by itself, and a
                // slug may name another thread by then.
                LinkError::Answered { code, .. } if code == "unavailable" => {
                    CallError::other(format!("{name}: nothing was done; try again"))
                }
                LinkError::Answered { code, message } => CallError::Remote { code, message },
            });
        }
    };
    if relayed.method == "thread-resolve" {
        dispatcher.settle_now(there).await;
    }
    Ok(answer)
}
