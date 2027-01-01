//! The owner's commands on a thread that the balancer placed on another
//! machine, or on a question or a proposal it left to them: the same command,
//! run by the Fleet that has the thread.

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
    /// The parameter that names the thread, then those that name a question or
    /// a proposal.
    thread: Option<&'static str>,
    items: &'static [&'static str],
    /// Shorter than what the command waits for its answer, and than the 8 s
    /// after which it reads again.
    within: Duration,
    changes: bool,
}

const RELAYED: [Relayed; 10] = [
    relayed("thread-steer", Some("id"), &[], 9, true),
    relayed("thread-resolve", Some("id"), &[], 290, true),
    relayed("thread-sleep", Some("id"), &[], 290, true),
    relayed("thread-cost", Some("id"), &[], 290, false),
    relayed(
        "context",
        Some("thread"),
        &["question", "proposal"],
        7,
        false,
    ),
    relayed("item", None, &["id"], 7, false),
    relayed("answer-question", None, &["id"], 9, true),
    relayed("approve", None, &["id"], 9, true),
    relayed("reject", None, &["id"], 9, true),
    relayed("settle", None, &["id"], 9, true),
];

const fn relayed(
    method: &'static str,
    thread: Option<&'static str>,
    items: &'static [&'static str],
    within: u64,
    changes: bool,
) -> Relayed {
    Relayed {
        method,
        thread,
        items,
        within: Duration::from_secs(within),
        changes,
    }
}

/// What a call names that is not here.
enum Target {
    Thread(Box<DispatchRecord>),
    Item(String),
}

/// Sends each relayed method to the machine of its thread, when the owner asks
/// and what it names is not here. Any other call runs as before.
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
                let there = target(&storage, relayed, params.as_ref());
                if matches!(there, Ok(None)) || !matches!((ctx.caller)(), Caller::Owner) {
                    return here(params, ctx);
                }
                let dispatcher = Rc::clone(&dispatcher);
                Box::pin(async move {
                    let (there, item) = match there? {
                        None => return Ok(Value::Null),
                        Some(Target::Thread(there)) => (*there, None),
                        Some(Target::Item(id)) => match dispatcher.holder(&id).await? {
                            Some(there) => (there, Some(id)),
                            None => {
                                return Err(CallError::range(format!(
                                    "{id} is not here; it may be on a machine that does not answer, or over"
                                )));
                            }
                        },
                    };
                    let params = params.as_ref();
                    send(
                        &dispatcher,
                        relayed,
                        &there,
                        item.as_deref(),
                        params,
                        ctx.since,
                    )
                    .await
                })
            }),
        };
    }
}

/// The thread, the question or the proposal of another machine that the call
/// names, if any. The last two are only known not to be here, once a thread was
/// placed.
fn target(
    storage: &Storage,
    relayed: &Relayed,
    params: Option<&Value>,
) -> CallResult<Option<Target>> {
    let named = |key: &str| params?.get(key)?.as_str();
    if let Some(thread) = relayed.thread.and_then(named) {
        let there = thread_elsewhere(storage, thread)?;
        return Ok(there.map(|there| Target::Thread(Box::new(there))));
    }
    let Some(id) = relayed.items.iter().find_map(|key| named(key)) else {
        return Ok(None);
    };
    let here = storage.question(id)?.is_some()
        || storage.proposal(id)?.is_some()
        || storage.dispatch_places()?.is_empty();
    Ok((!here).then(|| Target::Item(id.to_string())))
}

async fn send(
    dispatcher: &Dispatcher,
    relayed: &Relayed,
    there: &DispatchRecord,
    item: Option<&str>,
    params: Option<&Value>,
    since: Instant,
) -> CallResult<Value> {
    let name = format!("{}/{}", there.project, there.slug);
    let mut params = record(params)?;
    let read = match (item, relayed.thread) {
        (None, Some(key)) => {
            params.insert(key.into(), json!(there.thread));
            format!("--thread {}", text(&params, key)?)
        }
        _ if relayed.method == "answer-question" => {
            format!("--question {}", item.unwrap_or_default())
        }
        _ => format!("--proposal {}", item.unwrap_or_default()),
    };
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
            if relayed.changes
                && !matches!(
                    error,
                    LinkError::NotSent(_) | LinkError::Busy | LinkError::Local(_)
                )
            {
                dispatcher.views.acted(there, None);
            }
            return Err(match error {
                LinkError::Busy => CallError::other(format!(
                    "{name}: nothing was sent, its machine's SSH sessions are busy; try again"
                )),
                LinkError::Local(why) => {
                    CallError::other(format!("{name}: nothing was sent, {why}"))
                }
                LinkError::NotSent(_) => CallError::other(format!(
                    "{name}: nothing was sent, its machine does not answer; try again later"
                )),
                LinkError::Unknown(_) if relayed.changes => CallError::other(format!(
                    "{name}: not confirmed; read it with `fleet context {read}` before you send it again"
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
    if relayed.changes {
        dispatcher.views.acted(there, item);
    }
    if relayed.method == "thread-resolve" {
        dispatcher.settle_now(there).await;
    }
    Ok(answer)
}
