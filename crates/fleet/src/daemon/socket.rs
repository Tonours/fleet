//! The daemon's newline-JSON unix socket server, access classes and caller
//! checks.
//!
//! Intentional differences: handlers return [`CallResult`] and the error
//! variant carries what the TS tests by `instanceof` (`RefusedError`,
//! `RangeError`, storage errors); `isFatal` is "the error is a storage
//! error". A connection is a reader task feeding a sequential worker, so a
//! request in flight never blocks the detection of a closed connection.

use super::call_guard::guarded;
use crate::harness::run::{AbortSignal, ProcessScanner};
use crate::peer::caller::{Caller, cannot_verify};
use crate::runtime::RuntimeError;
use crate::storage::db::StorageError;
use crate::time::now_ms;
use serde_json::{Map, Value, json};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::os::fd::{AsRawFd, RawFd};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::unix::OwnedWriteHalf;
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::{Mutex, OwnedSemaphorePermit, Semaphore, mpsc, watch};
use tokio::task::JoinHandle;

pub const MAX_LINE_BYTES: usize = 1024 * 1024;
const DRAIN_TIMEOUT_MS: u64 = 2000;
const IDLE_TIMEOUT_MS: u64 = 30_000;
const RESPONSE_WRITE_TIMEOUT_MS: u64 = 5_000;
const MAX_CONNECTIONS: usize = 64;
const MAX_PENDING_REQUESTS: usize = 16;
const MAX_QUEUED_BYTES: usize = 16 * MAX_LINE_BYTES;

pub use crate::tools::registry::LocalFuture;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    /// Does not need caller classification unless the client claims a session.
    Public,
    Any,
    /// Only the OS owner's terminal, never a fleet-managed model session.
    OwnerTerminal,
    Owner,
    Session,
}

impl Access {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Public => "public",
            Self::Any => "any",
            Self::OwnerTerminal => "owner-terminal",
            Self::Owner => "owner",
            Self::Session => "session",
        }
    }
}

/// What a handler can throw: the TS error classes the daemon tells apart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CallError {
    /// `RefusedError`: logged by the socket server.
    Refused(String),
    /// Schedule edits need to preserve source layout and match the opened file.
    ScheduleLayout,
    ScheduleConflict,
    Producer(&'static str, String),
    /// A storage failure: fatal to the daemon.
    Storage(StorageError),
    /// `RangeError`.
    Range(String),
    /// The error of the Fleet on another machine, with its code. It says
    /// nothing of this one, a storage failure included.
    Remote {
        code: String,
        message: String,
    },
    /// Any other `Error` (`TypeError`, plain `Error`): only the message matters.
    Other(String),
}

impl CallError {
    fn code(&self) -> &str {
        match self {
            Self::Remote { code, .. } => code,
            Self::Refused(_) => "refused",
            Self::ScheduleLayout => "schedule_layout",
            Self::ScheduleConflict => "schedule_conflict",
            Self::Producer(..) => "producer",
            Self::Storage(_) => "storage",
            Self::Range(_) => "invalid",
            Self::Other(_) => "error",
        }
    }

    pub fn message(&self) -> &str {
        match self {
            Self::Refused(message)
            | Self::Range(message)
            | Self::Other(message)
            | Self::Remote { message, .. }
            | Self::Producer(_, message) => message,
            Self::Storage(error) => error.message(),
            Self::ScheduleLayout => {
                "unsupported-layout: cannot edit this layout without losing formatting; edit the configuration file directly"
            }
            Self::ScheduleConflict => {
                "conflict: schedule file changed; refresh and review your draft"
            }
        }
    }

    pub fn other(message: impl Into<String>) -> Self {
        Self::Other(message.into())
    }

    pub fn range(message: impl Into<String>) -> Self {
        Self::Range(message.into())
    }

    pub fn refused(message: impl Into<String>) -> Self {
        Self::Refused(message.into())
    }
}

impl fmt::Display for CallError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for CallError {}

impl From<StorageError> for CallError {
    fn from(error: StorageError) -> Self {
        if error.is_refusal() {
            Self::Refused(error.message().into())
        } else {
            Self::Storage(error)
        }
    }
}

impl From<RuntimeError> for CallError {
    fn from(error: RuntimeError) -> Self {
        Self::Other(error.message)
    }
}

pub type CallResult<T> = Result<T, CallError>;

#[derive(Clone)]
pub struct CallContext {
    /// Classified lazily, once per request.
    pub caller: Rc<dyn Fn() -> Caller>,
    pub signal: Rc<AbortSignal>,
    /// The process scan was late, so an unknown caller may be a known one
    /// that could not be identified yet.
    pub late: bool,
    /// When the request came in: its client counts from then.
    pub since: Instant,
}

impl CallContext {
    /// Refuse an unknown caller when the scan was late. The socket answers
    /// the retryable `unavailable`; a failed scan or a fresh scan that finds
    /// no session leaves the caller unknown and the handler decides.
    pub fn refuse_if_late_and_unknown(&self) -> CallResult<()> {
        if self.late && matches!((self.caller)(), Caller::Unknown { .. }) {
            return Err(CallError::refused("caller not identified"));
        }
        Ok(())
    }
}

pub type Handler =
    Rc<dyn Fn(Option<Value>, CallContext) -> LocalFuture<'static, CallResult<Value>>>;

#[derive(Clone)]
pub struct Method {
    pub access: Access,
    pub handler: Handler,
}

pub type Methods = HashMap<String, Method>;

#[derive(Debug, Clone, Copy)]
pub struct Connection {
    pub fd: Option<RawFd>,
    pub connected_at_ms: f64,
}

pub type DesktopGate = Rc<dyn Fn(&str, &str) -> Option<String>>;
pub type Classify = Rc<dyn Fn(&Connection) -> Result<Caller, String>>;
pub type PrepareCaller = Rc<dyn Fn() -> LocalFuture<'static, Result<(), PrepareError>>>;

/// Why the caller's process table could not be made fresh.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrepareError {
    /// Discovery did not complete successfully. A later request can succeed, so the
    /// refusal is retryable (`unavailable`).
    Late(String),
    /// The scan failed. The refusal is final (`forbidden`).
    Failed(String),
}

/// Join pending discovery without starting a system-wide read. The
/// classifier then reads the caller's fresh ancestry synchronously.
pub fn scan_preparer(
    scanner: Rc<ProcessScanner>,
    health: Option<crate::health::Recorder>,
    total: Duration,
) -> PrepareCaller {
    Rc::new(move || {
        let scanner = Rc::clone(&scanner);
        let span = health.as_ref().map(|health| health.caller_scan());
        Box::pin(async move {
            use crate::health::Outcome;
            let (result, outcome) = match tokio::time::timeout(total, scanner.join_pending()).await
            {
                Ok(Ok(())) => (Ok(()), Outcome::Ok),
                // A failed background read gives no final evidence about
                // this request. Refuse it for now and let the client retry.
                Ok(Err(error)) => (Err(PrepareError::Late(error.to_string())), Outcome::Failed),
                Err(_) => (
                    Err(PrepareError::Late(format!(
                        "process scan did not answer within {} ms",
                        total.as_millis()
                    ))),
                    Outcome::Timeout,
                ),
            };
            if let Some(span) = span {
                span.finish(outcome);
            }
            result
        })
    })
}

pub struct SocketServerOptions {
    pub health: Option<crate::health::Recorder>,
    pub on_fatal: Rc<dyn Fn(&StorageError)>,
    pub classify: Classify,
    pub prepare_caller: Option<PrepareCaller>,
    /// `Access::Any` methods whose handlers never inspect `ctx.caller`; they
    /// skip preparation only without a session claim or an active gate, keeping
    /// their declared access class in the wire manifest.
    pub skip_caller_scan: HashSet<String>,
    pub acts_as_owner: Rc<dyn Fn(&str) -> bool>,
    /// Centralized session/method refusal run before handler dispatch (e.g. Desktop Chief allowlist).
    pub desktop_gate: Option<DesktopGate>,
    pub log: Rc<dyn Fn(&str)>,
    pub stopping: Rc<dyn Fn() -> bool>,
    pub max_line_bytes: usize,
}

impl SocketServerOptions {
    pub fn new(classify: Classify, on_fatal: Rc<dyn Fn(&StorageError)>) -> Self {
        Self {
            health: None,
            on_fatal,
            classify,
            prepare_caller: None,
            skip_caller_scan: HashSet::new(),
            acts_as_owner: Rc::new(|_| false),
            desktop_gate: None,
            log: Rc::new(|_| {}),
            stopping: Rc::new(|| false),
            max_line_bytes: MAX_LINE_BYTES,
        }
    }
}

struct Refusal {
    error: String,
    log: String,
}

fn same(error: String) -> Refusal {
    Refusal {
        log: error.clone(),
        error,
    }
}

/// What the caller does after `error`, when one step is right for it. Only the
/// reply carries it: the message itself is also logged and recorded as a reason.
/// What a session may run is up to its harness, so the step for one says "if".
fn next_step(
    method: &str,
    params: Option<&Value>,
    error: &CallError,
    caller: Option<&Caller>,
) -> String {
    let lists = match error {
        CallError::Refused(_)
            if method == "note" && params.is_some_and(|p| p["text"].is_string()) =>
        {
            return "; put the text in your answer instead".into();
        }
        CallError::Range(why) if why.starts_with("unknown thread ") => "lists the live threads",
        CallError::Range(why) if why.starts_with("unknown project ") => "lists the projects",
        _ => return String::new(),
    };
    match caller {
        Some(Caller::Owner) => format!("; `fleet context` {lists}"),
        Some(Caller::Session { .. }) => {
            format!("; `fleet context`, if you may run it, {lists}")
        }
        _ => String::new(),
    }
}

fn claim_refusal(claim: &str, caller: &Caller) -> Option<Refusal> {
    match caller {
        Caller::Session { session_id } => (session_id != claim).then(|| {
            same(format!(
                "caller claims session {claim} but runs in session {session_id}"
            ))
        }),
        Caller::Owner => Some(same(format!(
            "caller claims session {claim} but is not a fleet session"
        ))),
        Caller::Unknown { reason } => Some(same(format!(
            "caller claims session {claim} but cannot be verified ({reason})"
        ))),
    }
}

fn access_refusal(
    access: Access,
    caller: &dyn Fn() -> Caller,
    acts_as_owner: &dyn Fn(&str) -> bool,
) -> Option<Refusal> {
    if matches!(access, Access::Any | Access::Public) {
        return None;
    }
    let classified = caller();
    if access == Access::OwnerTerminal {
        return match classified {
            Caller::Owner => None,
            Caller::Session { session_id } => Some(Refusal {
                error: format!(
                    "owner-terminal action refused: caller descends from fleet session {session_id}; run it from a terminal outside fleet panes"
                ),
                log: format!(
                    "owner-terminal action refused: caller descends from session {session_id}"
                ),
            }),
            Caller::Unknown { reason } => Some(Refusal {
                error: cannot_verify("owner-terminal action", &reason),
                log: format!("owner-terminal action refused: {reason}"),
            }),
        };
    }
    if access == Access::Owner {
        return match classified {
            Caller::Session { session_id } => {
                if acts_as_owner(&session_id) {
                    None
                } else {
                    Some(Refusal {
                        error: format!(
                            "owner action refused: caller descends from fleet session {session_id}; run it from a terminal outside fleet panes"
                        ),
                        log: format!(
                            "owner action refused: caller descends from session {session_id}"
                        ),
                    })
                }
            }
            Caller::Unknown { reason } => Some(Refusal {
                error: cannot_verify("owner action", &reason),
                log: format!("owner action refused: {reason}"),
            }),
            Caller::Owner => None,
        };
    }
    match classified {
        Caller::Session { .. } => None,
        Caller::Owner => Some(same(
            "session command refused: the caller is not a fleet session".to_string(),
        )),
        Caller::Unknown { reason } => Some(same(format!(
            "session command refused: cannot verify the caller ({reason})"
        ))),
    }
}

/// The caller kind of a friction line: a refusal that never classified the
/// caller says so rather than classifying it for the log.
fn caller_kind(caller: Option<&Caller>) -> (&'static str, Option<&str>) {
    match caller {
        Some(Caller::Session { session_id }) => ("session", Some(session_id)),
        Some(Caller::Owner) => ("owner", None),
        Some(Caller::Unknown { .. }) => ("unknown", None),
        None => ("unclassified", None),
    }
}

/// One greppable line per refusal, `friction <source> rule=<rule> ...`, so
/// `fleet logs daemon` can count refusals by rule and caller kind. It carries
/// names the daemon or a fixed list chose, never a command, a path or a
/// message a caller wrote.
pub fn friction_line(
    source: &str,
    rule: &str,
    detail: &[(&str, &str)],
    caller: Option<&Caller>,
) -> String {
    let (kind, session) = caller_kind(caller);
    let mut line = format!("friction {source} rule={rule}");
    for (key, value) in detail {
        line.push_str(&format!(" {key}={value}"));
    }
    line.push_str(&format!(" caller={kind}"));
    if let Some(session) = session {
        line.push_str(&format!(" session={session}"));
    }
    line
}

/// `String(value)` for the `unknown method` text.
fn js_string(value: Option<&Value>) -> String {
    match value {
        None => "undefined".to_string(),
        Some(Value::Null) => "null".to_string(),
        Some(Value::Bool(flag)) => flag.to_string(),
        Some(Value::Number(number)) => match number.as_f64() {
            Some(float) if float.fract() == 0.0 && float.abs() < 1e21 => {
                format!("{float:.0}")
            }
            _ => number.to_string(),
        },
        Some(Value::String(text)) => text.clone(),
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| match item {
                Value::Null => String::new(),
                other => js_string(Some(other)),
            })
            .collect::<Vec<_>>()
            .join(","),
        Some(Value::Object(_)) => "[object Object]".to_string(),
    }
}

fn response(id: Option<&Value>, outcome: Result<Value, (&str, String)>) -> Value {
    let mut map = Map::new();
    if let Some(id) = id {
        map.insert("id".to_string(), id.clone());
    }
    match outcome {
        Ok(result) => {
            map.insert("ok".to_string(), Value::Bool(true));
            map.insert("result".to_string(), result);
        }
        Err((code, error)) => {
            map.insert("ok".to_string(), Value::Bool(false));
            map.insert("code".to_string(), Value::String(code.to_string()));
            map.insert("error".to_string(), Value::String(error));
        }
    }
    Value::Object(map)
}

enum Item {
    Line {
        text: String,
        /// When it was read, before those ahead of it were answered.
        since: Instant,
        _bytes: OwnedSemaphorePermit,
    },
    TooLong,
}

struct Conn {
    pending: Rc<watch::Sender<usize>>,
    destroy: Rc<AbortSignal>,
    worker: JoinHandle<()>,
    reader: Option<JoinHandle<()>>,
}

struct Inner {
    methods: Methods,
    options: SocketServerOptions,
    connections: RefCell<HashMap<u64, Conn>>,
    next_id: Cell<u64>,
    accept: RefCell<Option<JoinHandle<()>>>,
    path: RefCell<Option<PathBuf>>,
    queued_bytes: Arc<Semaphore>,
}

#[derive(Clone)]
pub struct SocketServer {
    inner: Rc<Inner>,
}

pub fn create_socket_server(methods: Methods, options: SocketServerOptions) -> SocketServer {
    SocketServer {
        inner: Rc::new(Inner {
            methods,
            options,
            connections: RefCell::new(HashMap::new()),
            next_id: Cell::new(0),
            accept: RefCell::new(None),
            path: RefCell::new(None),
            queued_bytes: Arc::new(Semaphore::new(MAX_QUEUED_BYTES)),
        }),
    }
}

impl Inner {
    /// A refusal is logged with the session the handler classified, if any;
    /// a handler that never asked who called is not classified for its log.
    fn failure(
        &self,
        id: Option<&Value>,
        method: &str,
        error: &CallError,
        caller: Option<Caller>,
    ) -> Value {
        if let CallError::Storage(error) = error {
            (self.options.on_fatal)(error);
        }
        if let CallError::Refused(message) = error {
            (self.options.log)(&friction_line(
                "socket",
                "handler",
                &[("method", method)],
                caller.as_ref(),
            ));
            match caller {
                Some(Caller::Session { session_id }) if !message.contains(&session_id) => {
                    (self.options.log)(&format!("{message} [session {session_id}]"));
                }
                _ => (self.options.log)(message),
            }
        }
        let mut reply = response(id, Err((error.code(), error.message().to_string())));
        match error {
            CallError::Producer(code, _) => reply["errorCode"] = json!(code),
            CallError::ScheduleLayout => reply["errorCode"] = json!("unsupported-layout"),
            CallError::ScheduleConflict => reply["errorCode"] = json!("conflict"),
            _ => {}
        }
        reply
    }

    async fn handle(
        &self,
        line: &str,
        connection: Connection,
        signal: Rc<AbortSignal>,
        since: Instant,
    ) -> Value {
        let parsed = serde_json::from_str::<Value>(line);
        let method = parsed
            .as_ref()
            .ok()
            .and_then(|message| message.get("method").and_then(Value::as_str));
        let span = self.options.health.as_ref().map(|health| {
            health.socket(
                method.unwrap_or(""),
                method.is_some_and(|name| self.methods.contains_key(name)),
            )
        });
        let result = match parsed {
            Ok(message) => {
                self.handle_inner(&message, connection, Rc::clone(&signal), since)
                    .await
            }
            Err(_) => response(None, Err(("bad_request", "malformed JSON".to_string()))),
        };
        if let Some(span) = span {
            span.finish(if result["ok"] == true {
                crate::health::Outcome::Ok
            } else {
                crate::health::Outcome::Failed
            });
        }
        result
    }

    async fn handle_inner(
        &self,
        message: &Value,
        connection: Connection,
        signal: Rc<AbortSignal>,
        since: Instant,
    ) -> Value {
        let object = match message {
            Value::Object(map) => Some(map),
            Value::Array(_) => None,
            _ => {
                return response(
                    None,
                    Err(("bad_request", "request must be a JSON object".to_string())),
                );
            }
        };
        let id = object.and_then(|map| map.get("id"));
        let method = object.and_then(|map| map.get("method"));
        let params = object.and_then(|map| map.get("params")).cloned();
        let entry = match method {
            Some(Value::String(name)) => self.methods.get(name),
            _ => None,
        };
        let Some(entry) = entry else {
            let code = if method.is_some_and(Value::is_string) {
                "unknown_method"
            } else {
                "bad_request"
            };
            return response(
                id,
                Err((code, format!("unknown method: {}", js_string(method)))),
            );
        };
        if (self.options.stopping)() {
            return response(id, Err(("error", "fleet is stopping".to_string())));
        }
        let method_name = method.and_then(Value::as_str).unwrap_or_default();
        let refuse = |code, refusal: Refusal, rule: &str, caller: Option<Caller>| {
            (self.options.log)(&refusal.log);
            (self.options.log)(&friction_line(
                "socket",
                rule,
                &[("method", method_name)],
                caller.as_ref(),
            ));
            response(id, Err((code, refusal.error)))
        };
        let claim = match object.and_then(|map| map.get("session")) {
            Some(Value::String(claim)) if !claim.is_empty() => Some(claim.as_str()),
            Some(_) => {
                return refuse(
                    "bad_request",
                    same("invalid session claim".to_string()),
                    "bad-claim",
                    None,
                );
            }
            None => None,
        };
        let mut late = false;
        // A handler may be caller-independent even though its session gate is not.
        let gate = self.options.desktop_gate.as_ref().filter(|_| {
            !matches!(method_name, "hello" | "status")
                && (entry.access != Access::Public || method_name == "mode")
        });
        let needs_prepare = claim.is_some()
            || gate.is_some()
            || (entry.access != Access::Public
                && !(entry.access == Access::Any
                    && self.options.skip_caller_scan.contains(method_name)));
        let unknown = if needs_prepare && let Some(prepare) = &self.options.prepare_caller {
            prepare().await.err().map(|error| {
                late = matches!(error, PrepareError::Late(_));
                let (PrepareError::Late(reason) | PrepareError::Failed(reason)) = error;
                Caller::Unknown { reason }
            })
        } else {
            None
        };
        // A late scan leaves the caller unclassified, not forbidden: tell the
        // client it may retry.
        let unverified = |mut refusal: Refusal, rule: &str, caller: Option<Caller>| {
            if late {
                refusal
                    .error
                    .push_str("; the process scan is late, retry shortly");
                refuse("unavailable", refusal, rule, caller)
            } else {
                refuse("forbidden", refusal, rule, caller)
            }
        };
        if (self.options.stopping)() {
            return response(id, Err(("error", "fleet is stopping".to_string())));
        }
        let classified: Rc<RefCell<Option<Caller>>> = Rc::new(RefCell::new(unknown));
        let asked = Rc::new(Cell::new(false));
        let caller: Rc<dyn Fn() -> Caller> = {
            let classified = Rc::clone(&classified);
            let asked = Rc::clone(&asked);
            let classify = Rc::clone(&self.options.classify);
            Rc::new(move || {
                asked.set(true);
                let cached = classified.borrow().clone();
                if let Some(caller) = cached {
                    return caller;
                }
                let caller = match classify(&connection) {
                    Ok(caller) => caller,
                    Err(reason) => Caller::Unknown { reason },
                };
                *classified.borrow_mut() = Some(caller.clone());
                caller
            })
        };
        if let Some(claim) = claim
            && let Some(refused) = claim_refusal(claim, &caller())
        {
            return unverified(refused, "claim", Some(caller()));
        }
        if let Some(gate) = gate {
            match caller() {
                Caller::Session { session_id } => {
                    if let Some(error) = gate(&session_id, method_name) {
                        return unverified(
                            same(error),
                            "desktop-gate",
                            Some(Caller::Session { session_id }),
                        );
                    }
                }
                Caller::Unknown { reason } if late || matches!(method_name, "mode" | "queue") => {
                    return unverified(
                        same(format!(
                            "{method_name} requires verified caller identity ({reason})"
                        )),
                        "desktop-gate",
                        Some(Caller::Unknown { reason }),
                    );
                }
                _ => {}
            }
        }
        if let Some(refused) = access_refusal(
            entry.access,
            caller.as_ref(),
            self.options.acts_as_owner.as_ref(),
        ) {
            return unverified(refused, entry.access.as_str(), classified.borrow().clone());
        }
        asked.set(false);
        let context = CallContext {
            caller,
            signal: Rc::clone(&signal),
            late,
            since,
        };
        let reply = match guarded(method_name, &entry.handler, params, context).await {
            Ok(result) => response(id, Ok(result)),
            Err(error) => {
                let mut reply = self.failure(id, method_name, &error, classified.borrow().clone());
                // The handler asked who called and refused an unverified
                // caller because the scan was late: the same retryable case.
                if late
                    && asked.get()
                    && matches!(error, CallError::Refused(_))
                    && matches!(&*classified.borrow(), Some(Caller::Unknown { .. }))
                {
                    reply["code"] = json!("unavailable");
                    reply["error"] = json!(format!(
                        "{}; the process scan is late, retry shortly",
                        error.message()
                    ));
                    return reply;
                }
                let step = next_step(
                    method_name,
                    object.and_then(|map| map.get("params")),
                    &error,
                    classified.borrow().as_ref(),
                );
                if !step.is_empty() {
                    reply["error"] = json!(format!("{}{step}", error.message()));
                }
                reply
            }
        };
        if !matches!(
            method_name,
            super::desktop_access::METHOD
                | super::desktop_blockages::METHOD
                | super::conversation::stream::METHOD
                | super::draft_change::METHOD
        ) {
            return reply;
        }
        // This handler waited for files or for the host: whoever asked may
        // have lost the right to its answer, or to its error, since the first
        // check.
        let prepared = match &self.options.prepare_caller {
            Some(prepare) => prepare().await,
            None => Ok(()),
        };
        // Nothing waits from here to the returned reply.
        if (self.options.stopping)() {
            return response(id, Err(("error", "fleet is stopping".to_string())));
        }
        if signal.is_aborted() {
            return response(
                id,
                Err((
                    "error",
                    format!("{method_name} was cancelled: the connection closed its sending side"),
                )),
            );
        }
        let (retry, caller) = match prepared {
            Err(PrepareError::Late(reason)) => (true, Caller::Unknown { reason }),
            Err(PrepareError::Failed(reason)) => (false, Caller::Unknown { reason }),
            Ok(()) => match (self.options.classify)(&connection) {
                Ok(caller) => (false, caller),
                Err(reason) => (true, Caller::Unknown { reason }),
            },
        };
        let Some(mut refused) = access_refusal(
            Access::OwnerTerminal,
            &|| caller.clone(),
            self.options.acts_as_owner.as_ref(),
        ) else {
            return reply;
        };
        if retry {
            refused
                .error
                .push_str("; the process scan is late, retry shortly");
        }
        let code = if retry { "unavailable" } else { "forbidden" };
        refuse(code, refused, "owner-recheck", Some(caller.clone()))
    }
}

type Writer = Rc<Mutex<Option<OwnedWriteHalf>>>;

async fn send(writer: &Writer, value: &Value, timeout: Duration) -> bool {
    let mut guard = writer.lock().await;
    if let Some(half) = guard.as_mut() {
        let text = format!("{value}\n");
        if matches!(
            tokio::time::timeout(timeout, half.write_all(text.as_bytes())).await,
            Ok(Ok(()))
        ) {
            return true;
        }
        guard.take();
    }
    false
}

async fn close_writer(writer: &Writer) {
    if let Some(mut half) = writer.lock().await.take() {
        let _ = tokio::time::timeout(
            Duration::from_millis(RESPONSE_WRITE_TIMEOUT_MS),
            half.shutdown(),
        )
        .await;
    }
}

fn increment_pending(pending: &watch::Sender<usize>) {
    pending.send_modify(|count| *count += 1);
}

fn decrement_pending(pending: &watch::Sender<usize>) {
    pending.send_modify(|count| *count = count.saturating_sub(1));
}

async fn send_queued(
    sender: &mpsc::Sender<Item>,
    pending: &watch::Sender<usize>,
    destroy: &AbortSignal,
    item: Item,
) -> bool {
    let sent = tokio::select! {
        () = destroy.wait_aborted() => false,
        result = sender.send(item) => result.is_ok(),
    };
    if !sent {
        decrement_pending(pending);
    }
    sent
}

async fn queue_line(
    sender: &mpsc::Sender<Item>,
    pending: &watch::Sender<usize>,
    destroy: &AbortSignal,
    queued_bytes: &Arc<Semaphore>,
    text: String,
) -> bool {
    let since = Instant::now();
    increment_pending(pending);
    let bytes = u32::try_from(text.len()).expect("line length is capped below u32::MAX");
    let permit = tokio::select! {
        () = destroy.wait_aborted() => None,
        result = Arc::clone(queued_bytes).acquire_many_owned(bytes) => result.ok(),
    };
    let Some(permit) = permit else {
        decrement_pending(pending);
        return false;
    };
    send_queued(
        sender,
        pending,
        destroy,
        Item::Line {
            text,
            since,
            _bytes: permit,
        },
    )
    .await
}

async fn queue_too_long(
    sender: &mpsc::Sender<Item>,
    pending: &watch::Sender<usize>,
    destroy: &AbortSignal,
) -> bool {
    increment_pending(pending);
    send_queued(sender, pending, destroy, Item::TooLong).await
}

async fn read_loop(
    mut reader: tokio::net::unix::OwnedReadHalf,
    sender: mpsc::Sender<Item>,
    pending: Rc<watch::Sender<usize>>,
    destroy: Rc<AbortSignal>,
    queued_bytes: Arc<Semaphore>,
    max_line_bytes: usize,
    idle_timeout: Duration,
) {
    let mut pending_changes = pending.subscribe();
    let mut buffer: Vec<u8> = Vec::new();
    let mut chunk = vec![0u8; 65536];
    let mut idle_at = tokio::time::Instant::now() + idle_timeout;
    let mut was_busy = false;
    loop {
        let read = loop {
            let idle = { *pending_changes.borrow_and_update() == 0 };
            if idle {
                if was_busy {
                    idle_at = tokio::time::Instant::now() + idle_timeout;
                    was_busy = false;
                }
                tokio::select! {
                    () = destroy.wait_aborted() => return,
                    () = tokio::time::sleep_until(idle_at) => return,
                    changed = pending_changes.changed() => {
                        if changed.is_err() {
                            return;
                        }
                    }
                    read = reader.read(&mut chunk) => break read,
                }
            } else {
                was_busy = true;
                tokio::select! {
                    () = destroy.wait_aborted() => return,
                    changed = pending_changes.changed() => {
                        if changed.is_err() {
                            return;
                        }
                    }
                    read = reader.read(&mut chunk) => break read,
                }
            }
        };
        let count = match read {
            Ok(0) | Err(_) => return,
            Ok(count) => count,
        };
        buffer.extend_from_slice(&chunk[..count]);
        while let Some(end) = buffer.iter().position(|byte| *byte == b'\n') {
            let rest = buffer.split_off(end + 1);
            let mut line = std::mem::replace(&mut buffer, rest);
            line.pop();
            let text = String::from_utf8_lossy(&line).into_owned();
            if text.len() > max_line_bytes || text.len() > MAX_QUEUED_BYTES {
                if !queue_too_long(&sender, &pending, &destroy).await {
                    return;
                }
                destroy.wait_aborted().await;
                return;
            }
            if !crate::config::schema::js_trim(&text).is_empty()
                && !queue_line(&sender, &pending, &destroy, &queued_bytes, text).await
            {
                return;
            }
        }
        let buffered = decoded_len(&buffer);
        if buffered > max_line_bytes || buffered > MAX_QUEUED_BYTES {
            if !queue_too_long(&sender, &pending, &destroy).await {
                return;
            }
            destroy.wait_aborted().await;
            return;
        }
    }
}

/// The UTF-8 length of `bytes` once decoded as the TS socket decodes its
/// stream: each invalid sequence becomes U+FFFD (3 bytes), and a sequence cut
/// at the end is held back until the rest arrives.
fn decoded_len(bytes: &[u8]) -> usize {
    let mut len = 0;
    let mut chunks = bytes.utf8_chunks().peekable();
    while let Some(chunk) = chunks.next() {
        len += chunk.valid().len();
        let invalid = chunk.invalid();
        let cut = chunks.peek().is_none()
            && std::str::from_utf8(invalid).is_err_and(|error| error.error_len().is_none());
        if !invalid.is_empty() && !cut {
            len += '\u{FFFD}'.len_utf8();
        }
    }
    len
}

async fn serve(
    inner: Rc<Inner>,
    id: u64,
    stream: UnixStream,
    pending: Rc<watch::Sender<usize>>,
    destroy: Rc<AbortSignal>,
) {
    let connection = Connection {
        fd: Some(stream.as_raw_fd()),
        connected_at_ms: now_ms() as f64,
    };
    let (reader, writer_half) = stream.into_split();
    let writer: Writer = Rc::new(Mutex::new(Some(writer_half)));
    let closed = Rc::new(AbortSignal::default());
    let (sender, mut receiver) = mpsc::channel::<Item>(MAX_PENDING_REQUESTS);
    let max_line_bytes = inner.options.max_line_bytes;
    let queued_bytes = Arc::clone(&inner.queued_bytes);
    {
        let (closed, destroy, pending) =
            (Rc::clone(&closed), Rc::clone(&destroy), Rc::clone(&pending));
        let reader = tokio::task::spawn_local(async move {
            read_loop(
                reader,
                sender,
                pending,
                destroy,
                queued_bytes,
                max_line_bytes,
                Duration::from_millis(IDLE_TIMEOUT_MS),
            )
            .await;
            closed.abort();
        });
        inner
            .connections
            .borrow_mut()
            .get_mut(&id)
            .expect("registered connection")
            .reader = Some(reader);
    }
    while let Some(item) = receiver.recv().await {
        let keep_serving = match item {
            Item::Line {
                text,
                since,
                _bytes,
            } => {
                let handled = inner.handle(&text, connection, Rc::clone(&closed), since);
                let answer = crate::health::call(handled).await;
                send(
                    &writer,
                    &answer,
                    Duration::from_millis(RESPONSE_WRITE_TIMEOUT_MS),
                )
                .await
            }
            Item::TooLong => {
                let answer = response(
                    None,
                    Err(("bad_request", "request line too long".to_string())),
                );
                let _ = send(
                    &writer,
                    &answer,
                    Duration::from_millis(RESPONSE_WRITE_TIMEOUT_MS),
                )
                .await;
                close_writer(&writer).await;
                false
            }
        };
        decrement_pending(&pending);
        if !keep_serving {
            destroy.abort();
            break;
        }
    }
    // The reader ended: a client that half-closed after its request still
    // gets the answers queued before.
    close_writer(&writer).await;
    inner.connections.borrow_mut().remove(&id);
}

impl SocketServer {
    /// Bind and accept. The error text is Node's (`listen EADDRINUSE: ...`).
    pub fn listen(&self, path: &Path) -> Result<(), String> {
        let listener = UnixListener::bind(path).map_err(|error| {
            let shown = path.to_string_lossy();
            match crate::errno::code_name(&error) {
                Some("EADDRINUSE") => format!("listen EADDRINUSE: address already in use {shown}"),
                Some(code) => format!("listen {code} {shown}"),
                None => error.to_string(),
            }
        })?;
        *self.inner.path.borrow_mut() = Some(path.to_path_buf());
        let inner = Rc::clone(&self.inner);
        let task = tokio::task::spawn_local(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    continue;
                };
                if inner.connections.borrow().len() >= MAX_CONNECTIONS {
                    drop(stream);
                    continue;
                }
                let id = inner.next_id.get();
                inner.next_id.set(id + 1);
                let pending = Rc::new(watch::channel(0usize).0);
                let destroy = Rc::new(AbortSignal::default());
                let worker = tokio::task::spawn_local(serve(
                    Rc::clone(&inner),
                    id,
                    stream,
                    Rc::clone(&pending),
                    Rc::clone(&destroy),
                ));
                inner.connections.borrow_mut().insert(
                    id,
                    Conn {
                        pending: Rc::clone(&pending),
                        destroy: Rc::clone(&destroy),
                        worker,
                        reader: None,
                    },
                );
            }
        });
        *self.inner.accept.borrow_mut() = Some(task);
        Ok(())
    }

    /// `server.close()`: stop accepting and remove the socket file.
    pub fn close(&self) {
        if let Some(task) = self.inner.accept.borrow_mut().take() {
            task.abort();
        }
        if let Some(path) = self.inner.path.borrow_mut().take() {
            let _ = std::fs::remove_file(path);
        }
    }

    /// Wait for every connection's queued requests, at most two seconds.
    pub async fn drain(&self) {
        let receivers: Vec<_> = self
            .inner
            .connections
            .borrow()
            .values()
            .map(|conn| conn.pending.subscribe())
            .collect();
        let all = async {
            for mut receiver in receivers {
                let _ = receiver.wait_for(|count| *count == 0).await;
            }
        };
        let _ = tokio::time::timeout(Duration::from_millis(DRAIN_TIMEOUT_MS), all).await;
    }

    pub fn destroy_connections(&self) {
        let destroys: Vec<_> = self
            .inner
            .connections
            .borrow()
            .values()
            .map(|conn| Rc::clone(&conn.destroy))
            .collect();
        for destroy in destroys {
            destroy.abort();
        }
    }

    /// Finish queued answers, then cancel and join every remaining handler.
    pub async fn stop(&self) {
        let accepting = self.inner.accept.borrow_mut().take();
        self.close();
        if let Some(accepting) = accepting {
            accepting.abort();
            let _ = accepting.await;
        }
        self.drain().await;
        let connections = std::mem::take(&mut *self.inner.connections.borrow_mut());
        for connection in connections.values() {
            connection.destroy.abort();
            connection.worker.abort();
        }
        for (_, connection) in connections {
            if let Some(reader) = connection.reader {
                let _ = reader.await;
            }
            let _ = connection.worker.await;
        }
    }
}

#[cfg(test)]
mod resource_tests {
    use super::*;

    async fn wait_until(mut condition: impl FnMut() -> bool) {
        tokio::time::timeout(Duration::from_secs(1), async {
            while !condition() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("condition met");
    }

    fn text(item: &Item) -> &str {
        match item {
            Item::Line { text, .. } => text,
            Item::TooLong => panic!("expected line"),
        }
    }

    #[tokio::test(flavor = "current_thread")]
    async fn bounded_channel_backpressures_the_reader() {
        tokio::task::LocalSet::new()
            .run_until(async {
                let (sender, mut receiver) = mpsc::channel(1);
                let pending = Rc::new(watch::channel(0usize).0);
                let destroy = Rc::new(AbortSignal::default());
                let queued_bytes = Arc::new(Semaphore::new(2));
                assert!(queue_line(&sender, &pending, &destroy, &queued_bytes, "a".into()).await);
                let blocked = {
                    let (sender, pending, destroy, queued_bytes) = (
                        sender.clone(),
                        Rc::clone(&pending),
                        Rc::clone(&destroy),
                        Arc::clone(&queued_bytes),
                    );
                    tokio::task::spawn_local(async move {
                        queue_line(&sender, &pending, &destroy, &queued_bytes, "b".into()).await
                    })
                };
                wait_until(|| *pending.borrow() == 2 && queued_bytes.available_permits() == 0)
                    .await;
                assert_eq!(receiver.len(), 1);
                assert!(!blocked.is_finished());
                let first = receiver.recv().await.expect("first line");
                assert_eq!(text(&first), "a");
                drop(first);
                assert!(blocked.await.expect("queue task"));
                let second = receiver.recv().await.expect("second line");
                assert_eq!(text(&second), "b");
            })
            .await;
    }

    #[tokio::test(flavor = "current_thread")]
    async fn shared_byte_budget_backpressures_connections() {
        tokio::task::LocalSet::new()
            .run_until(async {
                let (sender, mut receiver) = mpsc::channel(2);
                let pending = Rc::new(watch::channel(0usize).0);
                let destroy = Rc::new(AbortSignal::default());
                let queued_bytes = Arc::new(Semaphore::new(1));
                assert!(queue_line(&sender, &pending, &destroy, &queued_bytes, "a".into()).await);
                let blocked = {
                    let (sender, pending, destroy, queued_bytes) = (
                        sender.clone(),
                        Rc::clone(&pending),
                        Rc::clone(&destroy),
                        Arc::clone(&queued_bytes),
                    );
                    tokio::task::spawn_local(async move {
                        queue_line(&sender, &pending, &destroy, &queued_bytes, "b".into()).await
                    })
                };
                wait_until(|| *pending.borrow() == 2).await;
                let first = receiver.recv().await.expect("first line");
                assert_eq!(text(&first), "a");
                assert!(
                    tokio::time::timeout(Duration::from_millis(10), receiver.recv())
                        .await
                        .is_err()
                );
                assert!(!blocked.is_finished());
                drop(first);
                assert!(blocked.await.expect("queue task"));
                let second = receiver.recv().await.expect("second line");
                assert_eq!(text(&second), "b");
            })
            .await;
    }

    #[tokio::test(flavor = "current_thread")]
    async fn idle_reader_releases_its_queue() {
        tokio::task::LocalSet::new()
            .run_until(async {
                let (server, _client) = UnixStream::pair().expect("socket pair");
                let (reader, _writer) = server.into_split();
                let (sender, mut receiver) = mpsc::channel(1);
                let pending = Rc::new(watch::channel(0usize).0);
                let destroy = Rc::new(AbortSignal::default());
                let task = tokio::task::spawn_local(read_loop(
                    reader,
                    sender,
                    Rc::clone(&pending),
                    destroy,
                    Arc::new(Semaphore::new(1)),
                    1,
                    Duration::from_millis(10),
                ));
                tokio::time::timeout(Duration::from_secs(1), task)
                    .await
                    .expect("idle deadline")
                    .expect("reader task");
                assert_eq!(*pending.borrow(), 0);
                assert!(receiver.recv().await.is_none());
            })
            .await;
    }

    #[tokio::test(flavor = "current_thread")]
    async fn blank_lines_do_not_refresh_the_idle_deadline() {
        tokio::task::LocalSet::new()
            .run_until(async {
                let (server, client) = UnixStream::pair().expect("socket pair");
                let (reader, _server_writer) = server.into_split();
                let (_client_reader, mut client) = client.into_split();
                let (sender, mut receiver) = mpsc::channel(1);
                let pending = Rc::new(watch::channel(0usize).0);
                let destroy = Rc::new(AbortSignal::default());
                let task = tokio::task::spawn_local(read_loop(
                    reader,
                    sender,
                    Rc::clone(&pending),
                    destroy,
                    Arc::new(Semaphore::new(1)),
                    1,
                    Duration::from_millis(50),
                ));
                let chatter = tokio::task::spawn_local(async move {
                    for _ in 0..100 {
                        let _ = client.write_all(b"\n").await;
                        tokio::time::sleep(Duration::from_millis(5)).await;
                    }
                });
                tokio::time::timeout(Duration::from_millis(120), task)
                    .await
                    .expect("idle deadline")
                    .expect("reader task");
                chatter.await.expect("chatter task");
                assert_eq!(*pending.borrow(), 0);
                assert!(receiver.recv().await.is_none());
            })
            .await;
    }

    #[tokio::test(flavor = "current_thread")]
    async fn blocked_response_write_drops_the_writer() {
        let (server, _client) = UnixStream::pair().expect("socket pair");
        let (_reader, writer) = server.into_split();
        let writer = Rc::new(Mutex::new(Some(writer)));
        let response = json!("x".repeat(MAX_QUEUED_BYTES));
        assert!(!send(&writer, &response, Duration::from_millis(10)).await);
        assert!(writer.lock().await.is_none());
    }

    #[tokio::test(flavor = "current_thread")]
    async fn listener_caps_concurrent_connections() {
        tokio::task::LocalSet::new()
            .run_until(async {
                let server = create_socket_server(
                    Methods::new(),
                    SocketServerOptions::new(
                        Rc::new(|_| Ok(Caller::Owner)),
                        Rc::new(|error| panic!("{error}")),
                    ),
                );
                let dir = tempfile::tempdir().expect("tempdir");
                let path = dir.path().join("socket");
                server.listen(&path).expect("listen");
                let mut clients = Vec::new();
                for expected in 1..=MAX_CONNECTIONS {
                    clients.push(UnixStream::connect(&path).await.expect("connect"));
                    wait_until(|| server.inner.connections.borrow().len() == expected).await;
                }
                let mut rejected = UnixStream::connect(&path).await.expect("connect at limit");
                let mut byte = [0u8; 1];
                assert_eq!(
                    tokio::time::timeout(Duration::from_secs(1), rejected.read(&mut byte))
                        .await
                        .expect("rejection deadline")
                        .expect("rejection read"),
                    0
                );
                assert_eq!(server.inner.connections.borrow().len(), MAX_CONNECTIONS);
                server.stop().await;
                drop(clients);
            })
            .await;
    }
}

#[cfg(test)]
mod health_tests {
    use super::*;
    use crate::database::open_storage;
    use crate::health::Recorder;
    use crate::storage::db::Storage;

    #[test]
    fn owner_terminal_access_never_delegates_to_a_session() {
        let delegated = || Caller::Session {
            session_id: "model".into(),
        };
        assert!(
            access_refusal(Access::OwnerTerminal, &delegated, &|_| true).is_some(),
            "even an owner-delegated model session must be refused"
        );
        assert!(
            access_refusal(Access::OwnerTerminal, &|| Caller::Owner, &|_| false).is_none(),
            "the OS owner's terminal remains authorized"
        );
    }

    #[tokio::test(flavor = "current_thread")]
    async fn private_decisions_refuse_a_session_even_with_owner_delegation() {
        let dir = tempfile::tempdir().unwrap();
        let db = Rc::new(open_storage(dir.path().join("fleet.sqlite")).unwrap());
        let mut methods = Methods::new();
        super::super::methods::decision_methods(&mut methods, &db, |_, _| {
            panic!("unexpected send")
        });
        super::super::methods::mission_methods(
            &mut methods,
            &Rc::new(super::super::tasks::Slot::default()),
        );
        let mut options = SocketServerOptions::new(
            Rc::new(|_| {
                Ok(Caller::Session {
                    session_id: "chief".into(),
                })
            }),
            Rc::new(|_| panic!("unexpected storage error")),
        );
        options.acts_as_owner = Rc::new(|_| true);
        let server = create_socket_server(methods, options);
        let connection = Connection {
            fd: None,
            connected_at_ms: 0.0,
        };
        for method in [
            "desktop-decision",
            "desktop-answer",
            "desktop-attention",
            "desktop-ticket",
            "desktop-plan",
        ] {
            let line = json!({"method": method}).to_string();
            let reply = server
                .inner
                .handle(
                    &line,
                    connection,
                    Rc::new(AbortSignal::default()),
                    Instant::now(),
                )
                .await;
            assert_eq!(reply["code"], "forbidden", "{reply}");
        }
    }

    #[test]
    fn handler_errors_keep_their_message_and_legacy_code() {
        let dir = tempfile::tempdir().unwrap();
        let storage_error = Storage::open_read_only(dir.path().join("missing.sqlite"))
            .expect_err("cannot open missing database read-only");
        let fatal_calls = Rc::new(Cell::new(0));
        let on_fatal = Rc::clone(&fatal_calls);
        let server = create_socket_server(
            Methods::new(),
            SocketServerOptions::new(
                Rc::new(|_| panic!("failure does not classify the caller")),
                Rc::new(move |_| on_fatal.set(on_fatal.get() + 1)),
            ),
        );
        for (error, code, legacy_code) in [
            (CallError::refused("declined"), "refused", None),
            (CallError::range("out of bounds"), "invalid", None),
            (CallError::other("handler failed"), "error", None),
            (CallError::Storage(storage_error), "storage", None),
            (
                CallError::ScheduleLayout,
                "schedule_layout",
                Some("unsupported-layout"),
            ),
            (
                CallError::ScheduleConflict,
                "schedule_conflict",
                Some("conflict"),
            ),
            (
                CallError::Producer("conflict", "conflict: fixture".into()),
                "producer",
                Some("conflict"),
            ),
        ] {
            let reply = server
                .inner
                .failure(Some(&json!(9)), "fixture", &error, None);
            assert_eq!(reply["id"], 9);
            assert_eq!(reply["ok"], false);
            assert_eq!(reply["code"], code);
            assert_eq!(reply["error"], error.message());
            assert_eq!(reply.get("errorCode").and_then(Value::as_str), legacy_code);
        }
        assert_eq!(fatal_calls.get(), 1);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn drain_keeps_half_closed_handlers_until_they_finish() {
        tokio::task::LocalSet::new()
            .run_until(async {
                let entered = Rc::new(tokio::sync::Notify::new());
                let ready = entered.clone();
                let options = SocketServerOptions::new(
                    Rc::new(|_| Ok(Caller::Owner)),
                    Rc::new(|error| panic!("{error}")),
                );
                let methods = HashMap::from([(
                    "slow".into(),
                    Method {
                        access: Access::Any,
                        handler: Rc::new(move |_, context| {
                            let ready = ready.clone();
                            Box::pin(async move {
                                context.signal.wait_aborted().await;
                                ready.notify_one();
                                std::future::pending().await
                            })
                        }),
                    },
                )]);
                let server = create_socket_server(methods, options);
                let dir = tempfile::tempdir().unwrap();
                let path = dir.path().join("socket");
                server.listen(&path).unwrap();
                let mut client = UnixStream::connect(&path).await.unwrap();
                client.write_all(b"{\"method\":\"slow\"}\n").await.unwrap();
                client.shutdown().await.unwrap();
                tokio::time::timeout(Duration::from_secs(5), entered.notified())
                    .await
                    .unwrap();
                assert!(
                    tokio::time::timeout(Duration::from_millis(25), server.drain())
                        .await
                        .is_err(),
                    "a half-close must not hide the live handler from draining"
                );
                server.stop().await;
            })
            .await;
    }

    #[tokio::test(flavor = "current_thread")]
    async fn stop_joins_handlers_before_the_final_health_flush() {
        tokio::task::LocalSet::new()
            .run_until(async {
                for half_close in [false, true] {
                    let dir = tempfile::tempdir().unwrap();
                    let db = dir.path().join("health.sqlite");
                    let storage = open_storage(&db).unwrap();
                    let recorder = Recorder::new(Rc::new(|_| {}), Rc::new(|| 0));
                    storage.set_health_recorder(recorder.clone()).unwrap();
                    let mut options = SocketServerOptions::new(
                        Rc::new(|_| Ok(Caller::Owner)),
                        Rc::new(|error| panic!("{error}")),
                    );
                    options.health = Some(recorder.clone());
                    let entered = Rc::new(tokio::sync::Notify::new());
                    let ready = entered.clone();
                    let methods = HashMap::from([(
                        "slow".into(),
                        Method {
                            access: Access::Any,
                            handler: Rc::new(move |_, _| {
                                let ready = ready.clone();
                                let recorder = recorder.clone();
                                Box::pin(async move {
                                    let _host = recorder.host("terminal.list");
                                    ready.notify_one();
                                    std::future::pending().await
                                })
                            }),
                        },
                    )]);
                    let server = create_socket_server(methods, options);
                    let path = dir.path().join("socket");
                    server.listen(&path).unwrap();
                    let mut client = UnixStream::connect(&path).await.unwrap();
                    client.write_all(b"{\"method\":\"slow\"}\n").await.unwrap();
                    if half_close {
                        client.shutdown().await.unwrap();
                    }
                    tokio::time::timeout(Duration::from_secs(5), entered.notified())
                        .await
                        .unwrap();
                    tokio::time::timeout(Duration::from_secs(5), server.stop())
                        .await
                        .unwrap();
                    assert!(server.inner.connections.borrow().is_empty());
                    storage.close().unwrap();
                    let reopened = Storage::open(&db).unwrap();
                    let m = reopened
                        .metrics("1970-01-01T00:00:00.000Z", "1970-01-01T00:00:00.001Z")
                        .unwrap()
                        .0;
                    assert_eq!(m["health"]["socket"]["slow"]["cancelled"], 1);
                    assert_eq!(m["health"]["host"]["terminal.list"]["cancelled"], 1);
                }
            })
            .await;
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_queued_request_counts_from_when_it_was_read() {
        tokio::task::LocalSet::new()
            .run_until(async {
                use tokio::io::{AsyncBufReadExt, BufReader};
                let dir = tempfile::tempdir().unwrap();
                let options = SocketServerOptions::new(
                    Rc::new(|_| Ok(Caller::Owner)),
                    Rc::new(|error| panic!("{error}")),
                );
                let methods = HashMap::from([(
                    "age".into(),
                    Method {
                        access: Access::Any,
                        handler: Rc::new(|_, context| {
                            Box::pin(async move {
                                let age = context.since.elapsed() >= Duration::from_millis(100);
                                tokio::time::sleep(Duration::from_millis(100)).await;
                                Ok(json!(age))
                            })
                        }),
                    },
                )]);
                let server = create_socket_server(methods, options);
                let path = dir.path().join("socket");
                server.listen(&path).unwrap();
                let mut client = UnixStream::connect(&path).await.unwrap();
                let both = b"{\"method\":\"age\"}\n{\"method\":\"age\"}\n";
                client.write_all(both).await.unwrap();
                let mut lines = BufReader::new(client).lines();
                let mut last = Value::Null;
                for _ in 0..2 {
                    let line = lines.next_line().await.unwrap().unwrap();
                    last = serde_json::from_str(&line).unwrap();
                }
                assert_eq!(last["result"], true, "{last}");
                server.close();
                server.destroy_connections();
            })
            .await;
    }

    #[tokio::test(flavor = "current_thread")]
    async fn half_closed_client_records_the_completed_result() {
        tokio::task::LocalSet::new()
            .run_until(async {
                use tokio::io::{AsyncBufReadExt, BufReader};
                let dir = tempfile::tempdir().unwrap();
                let storage = open_storage(dir.path().join("health.sqlite")).unwrap();
                let recorder = Recorder::new(Rc::new(|_| {}), Rc::new(|| 0));
                storage.set_health_recorder(recorder.clone()).unwrap();
                let mut options = SocketServerOptions::new(
                    Rc::new(|_| Ok(Caller::Owner)),
                    Rc::new(|error| panic!("{error}")),
                );
                options.health = Some(recorder);
                let methods = HashMap::from([(
                    "ok".into(),
                    Method {
                        access: Access::Any,
                        handler: Rc::new(|_, context| {
                            Box::pin(async move {
                                context.signal.wait_aborted().await;
                                Ok(Value::Null)
                            })
                        }),
                    },
                )]);
                let server = create_socket_server(methods, options);
                let path = dir.path().join("socket");
                server.listen(&path).unwrap();
                let mut client = UnixStream::connect(&path).await.unwrap();
                client.write_all(b"{\"method\":\"ok\"}\n").await.unwrap();
                client.shutdown().await.unwrap();
                let mut line = String::new();
                tokio::time::timeout(
                    Duration::from_secs(5),
                    BufReader::new(client).read_line(&mut line),
                )
                .await
                .unwrap()
                .unwrap();
                assert_eq!(serde_json::from_str::<Value>(&line).unwrap()["ok"], true);
                let m = storage
                    .metrics("1970-01-01T00:00:00.000Z", "1970-01-01T00:00:00.001Z")
                    .unwrap()
                    .0;
                assert_eq!(m["health"]["socket"]["ok"]["ok"], 1);
                assert_eq!(m["health"]["socket"]["ok"]["cancelled"], 0);
                server.close();
                server.destroy_connections();
            })
            .await;
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_failed_identity_refresh_leaves_only_unclaimed_public_status_available() {
        let mut options = SocketServerOptions::new(
            Rc::new(|_| {
                panic!("classification must not use stale identity after a failed refresh")
            }),
            Rc::new(|_| panic!("unexpected storage error")),
        );
        options.prepare_caller = Some(Rc::new(|| {
            Box::pin(async { Err(PrepareError::Failed("scan failed".into())) })
        }));
        let methods = [
            (
                "status".into(),
                Method {
                    access: Access::Public,
                    handler: Rc::new(|_, _| Box::pin(async { Ok(Value::Null) })),
                },
            ),
            (
                "protected".into(),
                Method {
                    access: Access::Owner,
                    handler: Rc::new(|_, _| Box::pin(async { Ok(Value::Null) })),
                },
            ),
        ]
        .into_iter()
        .collect();
        let server = create_socket_server(methods, options);
        let connection = Connection {
            fd: None,
            connected_at_ms: 0.0,
        };
        for (line, ok) in [
            (r#"{"method":"status"}"#, true),
            (r#"{"method":"status","session":"example"}"#, false),
            (r#"{"method":"protected"}"#, false),
        ] {
            let response = server
                .inner
                .handle(
                    line,
                    connection,
                    Rc::new(AbortSignal::default()),
                    Instant::now(),
                )
                .await;
            assert_eq!(response["ok"], ok, "{response}");
        }
    }

    #[tokio::test(flavor = "current_thread")]
    async fn queue_waits_for_the_desktop_gate_and_rejects_unverified_callers() {
        for failure in [
            None,
            Some(PrepareError::Late("scan pending".into())),
            Some(PrepareError::Failed("scan failed".into())),
        ] {
            let ready = Rc::new(Cell::new(false));
            let checked = Rc::clone(&ready);
            let mut options = SocketServerOptions::new(
                Rc::new(move |_| {
                    if !checked.get() {
                        return Err("caller discovery still pending".into());
                    }
                    Ok(Caller::Session {
                        session_id: "advice".into(),
                    })
                }),
                Rc::new(|_| panic!("unexpected storage error")),
            );
            let expected = if matches!(failure, Some(PrepareError::Late(_))) {
                "unavailable"
            } else {
                "forbidden"
            };
            let prepared = Rc::clone(&ready);
            options.prepare_caller = Some(Rc::new(move || {
                ready.set(true);
                let result = failure.clone().map_or(Ok(()), Err);
                Box::pin(async move { result })
            }));
            // Even a mistaken optimization hint must not skip the session gate.
            options.skip_caller_scan.insert("queue".into());
            options.desktop_gate = Some(Rc::new(|session, method| {
                assert_eq!((session, method), ("advice", "queue"));
                Some("advice cannot read queue".into())
            }));
            let methods = [(
                "queue".into(),
                Method {
                    access: Access::Any,
                    handler: Rc::new(|_, _| Box::pin(async { Ok(json!(["private"])) })),
                },
            )]
            .into_iter()
            .collect();
            let server = create_socket_server(methods, options);
            let reply = ask(&server, r#"{"method":"queue"}"#).await;
            assert_eq!(reply["code"], expected, "{reply}");
            assert!(prepared.get());
        }
    }

    fn protected_server(
        prepare: impl Fn() -> Result<(), PrepareError> + 'static,
        ran: Rc<Cell<bool>>,
    ) -> SocketServer {
        let mut options = SocketServerOptions::new(
            Rc::new(|_| panic!("classification must not use stale identity")),
            Rc::new(|_| panic!("unexpected storage error")),
        );
        let prepare = Rc::new(prepare);
        options.prepare_caller = Some(Rc::new(move || {
            let result = prepare();
            Box::pin(async move { result })
        }));
        let mut methods = Methods::new();
        for (name, access) in [
            ("owner", Access::Owner),
            ("terminal", Access::OwnerTerminal),
            ("session", Access::Session),
            ("any", Access::Any),
            ("public", Access::Public),
        ] {
            let ran = Rc::clone(&ran);
            methods.insert(
                name.into(),
                Method {
                    access,
                    handler: Rc::new(move |_, _| {
                        ran.set(true);
                        Box::pin(async { Ok(Value::Null) })
                    }),
                },
            );
        }
        for (name, asks) in [("checks", true), ("refuses", false)] {
            methods.insert(
                name.into(),
                Method {
                    access: Access::Any,
                    handler: Rc::new(move |_, ctx| {
                        let unknown = asks && matches!((ctx.caller)(), Caller::Unknown { .. });
                        Box::pin(async move {
                            if unknown || !asks {
                                Err(CallError::refused("refused by the handler"))
                            } else {
                                Ok(Value::Null)
                            }
                        })
                    }),
                },
            );
        }
        create_socket_server(methods, options)
    }

    /// A server whose `context` method refuses a late unknown caller and
    /// otherwise answers a reduced view for an unknown one.
    fn context_server(prepare: Option<PrepareError>) -> SocketServer {
        let mut options = SocketServerOptions::new(
            Rc::new(|_| {
                Ok(Caller::Unknown {
                    reason: "no session".into(),
                })
            }),
            Rc::new(|_| panic!("unexpected storage error")),
        );
        options.prepare_caller = Some(Rc::new(move || {
            let result = prepare.clone().map_or(Ok(()), Err);
            Box::pin(async move { result })
        }));
        let mut methods = Methods::new();
        methods.insert(
            "context".into(),
            Method {
                access: Access::Any,
                handler: Rc::new(|_, ctx| {
                    Box::pin(async move {
                        ctx.refuse_if_late_and_unknown()?;
                        Ok(json!({"reduced": true}))
                    })
                }),
            },
        );
        create_socket_server(methods, options)
    }

    #[tokio::test(flavor = "current_thread")]
    async fn context_is_retryable_on_a_late_scan_and_unchanged_otherwise() {
        let bare = r#"{"method":"context"}"#;
        let claimed = r#"{"method":"context","session":"example"}"#;
        // A late scan and an unknown caller: retry rather than a reduced view.
        let late = context_server(Some(PrepareError::Late("scan did not answer".into())));
        for line in [bare, claimed] {
            let reply = ask(&late, line).await;
            assert_eq!(reply["code"], "unavailable", "{line}: {reply}");
            assert!(reply["error"].as_str().unwrap().ends_with("retry shortly"));
        }
        // A failed scan is final, not retryable: a claim is forbidden and a
        // bare request reaches the handler.
        let failed = context_server(Some(PrepareError::Failed("scan failed".into())));
        assert_eq!(ask(&failed, claimed).await["code"], "forbidden");
        assert_eq!(ask(&failed, bare).await["ok"], true);
        // A fresh scan that finds no session: the reduced view, as before.
        let fresh = context_server(None);
        let reply = ask(&fresh, bare).await;
        assert_eq!(reply["ok"], true, "{reply}");
        assert_eq!(reply["result"]["reduced"], true, "{reply}");
    }

    async fn ask(server: &SocketServer, line: &str) -> Value {
        let connection = Connection {
            fd: None,
            connected_at_ms: 0.0,
        };
        server
            .inner
            .handle(
                line,
                connection,
                Rc::new(AbortSignal::default()),
                Instant::now(),
            )
            .await
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_late_scan_is_retryable_where_a_failed_scan_is_final() {
        let ran = Rc::new(Cell::new(false));
        let late = protected_server(
            || Err(PrepareError::Late("process scan did not answer".into())),
            Rc::clone(&ran),
        );
        for line in [
            r#"{"method":"owner"}"#,
            r#"{"method":"terminal"}"#,
            r#"{"method":"session"}"#,
            r#"{"method":"any","session":"example"}"#,
        ] {
            let reply = ask(&late, line).await;
            assert_eq!(reply["ok"], false, "{line}");
            assert_eq!(reply["code"], "unavailable", "{line}: {reply}");
            assert!(
                reply["error"].as_str().unwrap().ends_with("retry shortly"),
                "{reply}"
            );
        }
        // A handler that asked who called and refused the unverified caller.
        let reply = ask(&late, r#"{"method":"checks"}"#).await;
        assert_eq!(reply["code"], "unavailable", "{reply}");
        // A handler refusing for its own reasons stays a refusal.
        let reply = ask(&late, r#"{"method":"refuses"}"#).await;
        assert_eq!(reply["code"], "refused", "{reply}");
        // Without a claim these never needed an identity; they stay available.
        for line in [r#"{"method":"any"}"#, r#"{"method":"public"}"#] {
            assert_eq!(ask(&late, line).await["ok"], true, "{line}");
        }
        let failed = protected_server(
            || Err(PrepareError::Failed("scan failed".into())),
            Rc::clone(&ran),
        );
        for line in [r#"{"method":"owner"}"#, r#"{"method":"session"}"#] {
            let reply = ask(&failed, line).await;
            assert_eq!(reply["code"], "forbidden", "{line}: {reply}");
            let error = reply["error"].as_str().unwrap();
            assert!(!error.contains("retry"));
            // A role limit made some callers unverified: never a way around it.
            assert!(
                !error.contains("sandbox") && !error.contains("outside"),
                "{error}"
            );
        }
        for line in [r#"{"method":"checks"}"#, r#"{"method":"refuses"}"#] {
            let reply = ask(&failed, line).await;
            assert_eq!(reply["code"], "refused", "{reply}");
            assert_eq!(reply["error"], "refused by the handler", "{line}");
        }
        assert!(ran.get(), "available methods ran");
    }

    static SCAN_READS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

    /// A process table whose scan takes 300 ms.
    struct SlowTable;

    impl crate::peer::native::ProcessTable for SlowTable {
        fn process_info(&self, pid: i32) -> Option<crate::peer::native::ProcessInfo> {
            crate::peer::native::process_info(pid)
        }

        fn list_pids(&self) -> Result<Vec<i32>, crate::peer::native::NativeError> {
            panic!("the native worker owns the scan")
        }

        fn snapshot_reader(&self) -> Option<crate::peer::native::SnapshotReader> {
            Some(|| {
                SCAN_READS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                std::thread::sleep(Duration::from_millis(300));
                Ok(Default::default())
            })
        }
    }

    // One test owns SCAN_READS. The timer is far off, so only explicit refreshes scan.
    #[tokio::test(flavor = "current_thread")]
    async fn the_preparer_only_joins_pending_discovery_and_bounds_the_wait() {
        use crate::harness::run::Tracker;
        use std::sync::atomic::Ordering::SeqCst;
        tokio::task::LocalSet::new()
            .run_until(async {
                let table: Rc<dyn crate::peer::native::ProcessTable> = Rc::new(SlowTable);
                let scanner = ProcessScanner::with_interval(Rc::clone(&table), 600_000);
                let _pane = scanner.add(Rc::new(Tracker::new(table, std::process::id() as i32)));
                let recorder = Recorder::new(Rc::new(|_| {}), Rc::new(|| 0));
                let ample = scan_preparer(
                    Rc::clone(&scanner),
                    Some(recorder.clone()),
                    Duration::from_secs(5),
                );
                let tight = scan_preparer(
                    Rc::clone(&scanner),
                    Some(recorder.clone()),
                    Duration::from_millis(250),
                );

                // An idle scanner has no evidence to publish.
                let before = SCAN_READS.load(SeqCst);
                assert_eq!(ample().await, Ok(()));
                assert_eq!(SCAN_READS.load(SeqCst), before);

                // A pending scan must publish before classification.
                let background = tokio::task::spawn_local({
                    let scanner = Rc::clone(&scanner);
                    async move { scanner.refresh(None).await }
                });
                while SCAN_READS.load(SeqCst) < before + 1 {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
                let mid = SCAN_READS.load(SeqCst);
                assert_eq!(mid, before + 1, "a scan is in flight");
                let started = std::time::Instant::now();
                assert_eq!(ample().await, Ok(()));
                assert_eq!(SCAN_READS.load(SeqCst), mid, "no second scan");
                assert!(started.elapsed() >= Duration::from_millis(200));
                background.await.unwrap().expect("background scan");

                // The same wait does not fit a 250 ms bound: late, not forbidden.
                let background = tokio::task::spawn_local({
                    let scanner = Rc::clone(&scanner);
                    async move { scanner.refresh(None).await }
                });
                while SCAN_READS.load(SeqCst) < mid + 1 {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
                let started = std::time::Instant::now();
                assert!(matches!(tight().await, Err(PrepareError::Late(_))));
                assert!(started.elapsed() >= Duration::from_millis(240));
                assert!(started.elapsed() < Duration::from_millis(700));
                background.await.unwrap().expect("background scan");

                // A slow timer scan overruns its next tick. Hold the waiter
                // after publication to force the timer to run first.
                let table: Rc<dyn crate::peer::native::ProcessTable> = Rc::new(SlowTable);
                let scanner = ProcessScanner::with_interval(table.clone(), 100);
                let _tracker = scanner.add(Rc::new(Tracker::new(table, std::process::id() as i32)));
                let prepare = scan_preparer(scanner.clone(), None, Duration::from_secs(3));
                let idle = SCAN_READS.load(SeqCst);
                prepare().await.unwrap();
                assert_eq!(SCAN_READS.load(SeqCst), idle);
                while SCAN_READS.load(SeqCst) == idle {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
                let mut waiting = prepare();
                tokio::select! {
                    biased;
                    _ = &mut waiting => panic!("expected pending discovery"),
                    _ = std::future::ready(()) => {}
                }
                tokio::time::sleep(Duration::from_millis(380)).await;
                assert_eq!(SCAN_READS.load(SeqCst), idle + 1);
                waiting.await.unwrap();
                for _ in 0..50 {
                    let before = SCAN_READS.load(SeqCst);
                    prepare().await.unwrap();
                    assert!(SCAN_READS.load(SeqCst) <= before + 2);
                }
                tokio::time::timeout(Duration::from_secs(2), async {
                    while SCAN_READS.load(SeqCst) == idle + 1 {
                        tokio::time::sleep(Duration::from_millis(5)).await;
                    }
                })
                .await
                .expect("timer resumes after the waiter leaves");
            })
            .await;
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_failed_pending_scan_is_retryable_and_counted_as_failed() {
        struct BrokenTable(Cell<bool>);
        impl crate::peer::native::ProcessTable for BrokenTable {
            fn process_info(&self, _: i32) -> Option<crate::peer::native::ProcessInfo> {
                None
            }
            fn list_pids(&self) -> Result<Vec<i32>, crate::peer::native::NativeError> {
                if self.0.get() {
                    Err(crate::peer::native::NativeError("table unreadable".into()))
                } else {
                    Ok(vec![])
                }
            }
        }
        tokio::task::LocalSet::new()
            .run_until(async {
                use crate::harness::run::Tracker;
                let dir = tempfile::tempdir().unwrap();
                let storage = open_storage(dir.path().join("health.sqlite")).unwrap();
                let recorder = Recorder::new(Rc::new(|_| {}), Rc::new(|| 0));
                storage.set_health_recorder(recorder.clone()).unwrap();
                let reader = Rc::new(BrokenTable(Cell::new(true)));
                let table: Rc<dyn crate::peer::native::ProcessTable> = reader.clone();
                let scanner = ProcessScanner::with_interval(Rc::clone(&table), 600_000);
                let _pane = scanner.add(Rc::new(Tracker::new(table, 1)));
                let prepare =
                    scan_preparer(scanner.clone(), Some(recorder), Duration::from_secs(5));
                let scan = scanner.refresh(None);
                tokio::pin!(scan);
                tokio::select! {
                    biased;
                    _ = &mut scan => panic!("worker already published"),
                    _ = std::future::ready(()) => {}
                }
                let mut options = SocketServerOptions::new(
                    Rc::new(|_| Ok(Caller::Owner)),
                    Rc::new(|_| panic!("storage")),
                );
                options.prepare_caller = Some(prepare);
                let server = create_socket_server(
                    Methods::from([(
                        "pause".into(),
                        Method {
                            access: Access::Owner,
                            handler: Rc::new(|_, _| Box::pin(async { Ok(Value::Null) })),
                        },
                    )]),
                    options,
                );
                let request = r#"{"id":1,"method":"pause"}"#;
                assert_eq!(ask(&server, request).await["code"], "unavailable");
                assert_eq!(ask(&server, request).await["code"], "unavailable");
                reader.0.set(false);
                scanner.refresh(None).await.unwrap();
                assert_eq!(ask(&server, request).await["ok"], true);
                let m = storage
                    .metrics("1970-01-01T00:00:00.000Z", "1970-01-01T00:00:00.001Z")
                    .unwrap()
                    .0;
                assert_eq!(m["health"]["runtime"]["caller_scan"]["failed"], 2);
            })
            .await;
    }

    #[tokio::test(flavor = "current_thread")]
    async fn dispatch_counts_success_refusal_unknown_and_dropped_handler() {
        let dir = tempfile::tempdir().unwrap();
        let storage = open_storage(dir.path().join("health.sqlite")).unwrap();
        let recorder = Recorder::new(Rc::new(|_| {}), Rc::new(|| 0));
        storage.set_health_recorder(recorder.clone()).unwrap();
        let mut options = SocketServerOptions::new(
            Rc::new(|_| {
                Ok(Caller::Unknown {
                    reason: "test".into(),
                })
            }),
            Rc::new(|e| panic!("unexpected storage failure: {e}")),
        );
        options.health = Some(recorder);
        let mut methods = Methods::new();
        methods.insert(
            "ok".into(),
            Method {
                access: Access::Any,
                handler: Rc::new(|_, _| Box::pin(async { Ok(Value::Null) })),
            },
        );
        methods.insert(
            "owner".into(),
            Method {
                access: Access::Owner,
                handler: Rc::new(|_, _| Box::pin(async { panic!("must refuse") })),
            },
        );
        methods.insert(
            "slow".into(),
            Method {
                access: Access::Any,
                handler: Rc::new(|_, _| Box::pin(std::future::pending())),
            },
        );
        let server = create_socket_server(methods, options);
        let connection = Connection {
            fd: None,
            connected_at_ms: 0.0,
        };
        for (line, code) in [
            (r#"{"method":"ok"}"#, None),
            (r#"{"method":"owner"}"#, Some("forbidden")),
            (r#"{"method":"private token"}"#, Some("unknown_method")),
            ("broken JSON", Some("bad_request")),
        ] {
            let response = server
                .inner
                .handle(
                    line,
                    connection,
                    Rc::new(AbortSignal::default()),
                    Instant::now(),
                )
                .await;
            assert_eq!(response["ok"], code.is_none());
            assert_eq!(response.get("code").and_then(Value::as_str), code);
        }
        assert!(
            tokio::time::timeout(
                Duration::from_millis(25),
                server.inner.handle(
                    r#"{"method":"slow"}"#,
                    connection,
                    Rc::new(AbortSignal::default()),
                    Instant::now(),
                )
            )
            .await
            .is_err()
        );
        let m = storage
            .metrics("1970-01-01T00:00:00.000Z", "1970-01-01T00:00:00.001Z")
            .unwrap()
            .0;
        assert_eq!(m["health"]["socket"]["ok"]["ok"], 1);
        assert_eq!(m["health"]["socket"]["owner"]["failed"], 1);
        assert_eq!(m["health"]["socket"]["other"]["failed"], 2);
        assert_eq!(m["health"]["socket"]["slow"]["cancelled"], 1);
        assert!(!m["health"].to_string().contains("private token"));
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_panicking_call_answers_an_error_and_the_next_call_still_works() {
        let options = SocketServerOptions::new(
            Rc::new(|_| {
                Ok(Caller::Unknown {
                    reason: "test".into(),
                })
            }),
            Rc::new(|e| panic!("unexpected storage failure: {e}")),
        );
        let mut methods = Methods::new();
        methods.insert(
            "boom".into(),
            Method {
                access: Access::Any,
                handler: Rc::new(|_, _| Box::pin(async { panic!("probe panic") })),
            },
        );
        methods.insert(
            "ok".into(),
            Method {
                access: Access::Any,
                handler: Rc::new(|_, _| Box::pin(async { Ok(Value::Null) })),
            },
        );
        let server = create_socket_server(methods, options);
        let connection = Connection {
            fd: None,
            connected_at_ms: 0.0,
        };
        for _ in 0..2 {
            let failed = server
                .inner
                .handle(
                    r#"{"id":1,"method":"boom"}"#,
                    connection,
                    Rc::new(AbortSignal::default()),
                    Instant::now(),
                )
                .await;
            assert_eq!(failed["ok"], false);
            assert_eq!(failed["code"], "error");
            assert_eq!(failed["error"], super::super::call_guard::PANIC_MESSAGE);
            let next = server
                .inner
                .handle(
                    r#"{"id":2,"method":"ok"}"#,
                    connection,
                    Rc::new(AbortSignal::default()),
                    Instant::now(),
                )
                .await;
            assert_eq!(next["ok"], true);
        }
    }
}

/// `desktop-access` waits for files. The caller is verified again after it.
#[cfg(test)]
mod access_recheck_tests {
    use super::super::{desktop_access, desktop_blockages, draft_change};
    use super::*;
    use crate::harness::run::Tracker;
    use crate::peer::native::{NativeError, ProcessInfo, ProcessTable, SnapshotReader};

    const PRIVATE: &str = "private-payload";
    /// The methods that wait outside the daemon before they answer.
    const METHODS: [&str; 3] = [
        desktop_access::METHOD,
        desktop_blockages::METHOD,
        draft_change::METHOD,
    ];

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum During {
        Read,
        FinalScan,
    }

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Change {
        Nothing,
        Session,
        Unknown,
        Pending,
        Late,
        Failed,
        Stopping,
        Cancelled,
    }

    struct Rig {
        caller: RefCell<Result<Caller, String>>,
        prepared: RefCell<Result<(), PrepareError>>,
        stopping: Cell<bool>,
        signal: Rc<AbortSignal>,
        prepares: Cell<usize>,
        classified: Cell<usize>,
        log: RefCell<Vec<String>>,
    }

    impl Rig {
        fn apply(&self, change: Change) {
            match change {
                Change::Nothing => {}
                Change::Session => {
                    *self.caller.borrow_mut() = Ok(Caller::Session {
                        session_id: "model".into(),
                    });
                }
                Change::Unknown => {
                    *self.caller.borrow_mut() = Ok(Caller::Unknown {
                        reason: "gone".into(),
                    });
                }
                Change::Pending => {
                    *self.caller.borrow_mut() = Err("caller discovery still pending".into());
                }
                Change::Late => {
                    *self.prepared.borrow_mut() = Err(PrepareError::Late("slow scan".into()));
                }
                Change::Failed => {
                    *self.prepared.borrow_mut() = Err(PrepareError::Failed("no table".into()));
                }
                Change::Stopping => self.stopping.set(true),
                Change::Cancelled => self.signal.abort(),
            }
        }
    }

    async fn answer(
        method: &'static str,
        succeeds: bool,
        during: During,
        change: Change,
    ) -> (Value, Rc<Rig>) {
        let rig = Rc::new(Rig {
            caller: RefCell::new(Ok(Caller::Owner)),
            prepared: RefCell::new(Ok(())),
            stopping: Cell::new(false),
            signal: Rc::new(AbortSignal::default()),
            prepares: Cell::new(0),
            classified: Cell::new(0),
            log: RefCell::new(Vec::new()),
        });
        let seen = Rc::clone(&rig);
        let mut options = SocketServerOptions::new(
            Rc::new(move |_| {
                seen.classified.set(seen.classified.get() + 1);
                seen.caller.borrow().clone()
            }),
            Rc::new(|_| panic!("storage")),
        );
        let seen = Rc::clone(&rig);
        options.prepare_caller = Some(Rc::new(move || {
            let seen = Rc::clone(&seen);
            Box::pin(async move {
                seen.prepares.set(seen.prepares.get() + 1);
                tokio::task::yield_now().await;
                if seen.prepares.get() == 2 && during == During::FinalScan {
                    seen.apply(change);
                }
                seen.prepared.borrow().clone()
            })
        }));
        let seen = Rc::clone(&rig);
        options.stopping = Rc::new(move || seen.stopping.get());
        let seen = Rc::clone(&rig);
        options.log = Rc::new(move |line| seen.log.borrow_mut().push(line.into()));
        let seen = Rc::clone(&rig);
        let handler: Handler = Rc::new(move |_, _| {
            let seen = Rc::clone(&seen);
            Box::pin(async move {
                tokio::task::yield_now().await;
                if during == During::Read {
                    seen.apply(change);
                }
                if succeeds {
                    Ok(json!({"rows":[PRIVATE]}))
                } else {
                    Err(CallError::other(PRIVATE))
                }
            })
        });
        let methods = Methods::from([(
            method.to_string(),
            Method {
                access: Access::OwnerTerminal,
                handler,
            },
        )]);
        let server = create_socket_server(methods, options);
        let connection = Connection {
            fd: None,
            connected_at_ms: 0.0,
        };
        let line = json!({"id":1,"method":method}).to_string();
        let signal = Rc::clone(&rig.signal);
        let reply = server
            .inner
            .handle(&line, connection, signal, Instant::now())
            .await;
        (reply, rig)
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_caller_that_changed_during_the_read_gets_nothing() {
        for (method, during) in METHODS
            .into_iter()
            .flat_map(|method| [(method, During::Read), (method, During::FinalScan)])
        {
            for succeeds in [true, false] {
                for (change, code) in [
                    (Change::Session, "forbidden"),
                    (Change::Unknown, "forbidden"),
                    (Change::Failed, "forbidden"),
                    (Change::Pending, "unavailable"),
                    (Change::Late, "unavailable"),
                    (Change::Stopping, "error"),
                    (Change::Cancelled, "error"),
                ] {
                    let at = format!("{method} {during:?} {succeeds} {change:?}");
                    let (reply, rig) = answer(method, succeeds, during, change).await;
                    assert_eq!(reply["id"], 1, "{at}");
                    assert_eq!(reply["ok"], false, "{at}");
                    assert_eq!(reply["code"], code, "{at}: {reply}");
                    assert!(!reply.to_string().contains(PRIVATE), "{at}: {reply}");
                    assert!(!rig.log.borrow().concat().contains(PRIVATE), "{at}");
                    assert_eq!(rig.prepares.get(), 2, "{at}");
                }
            }
        }
    }

    #[tokio::test(flavor = "current_thread")]
    async fn the_same_owner_gets_either_outcome_after_one_fresh_check() {
        for (method, succeeds) in METHODS
            .into_iter()
            .flat_map(|method| [(method, true), (method, false)])
        {
            let (reply, rig) = answer(method, succeeds, During::Read, Change::Nothing).await;
            assert_eq!(reply["ok"], succeeds);
            assert!(reply.to_string().contains(PRIVATE));
            assert_eq!((rig.prepares.get(), rig.classified.get()), (2, 2));
        }
    }

    #[tokio::test(flavor = "current_thread")]
    async fn other_methods_keep_their_single_check() {
        for change in [
            Change::Session,
            Change::Late,
            Change::Pending,
            Change::Cancelled,
        ] {
            for method in ["desktop-attention", "desktop-review"] {
                let (reply, rig) = answer(method, true, During::Read, change).await;
                assert_eq!(reply["ok"], true, "{method} {change:?}");
                assert_eq!((rig.prepares.get(), rig.classified.get()), (1, 1));
            }
        }
    }

    /// A process table whose scan takes 60 ms.
    struct Scans;

    impl ProcessTable for Scans {
        fn process_info(&self, pid: i32) -> Option<ProcessInfo> {
            crate::peer::native::process_info(pid)
        }

        fn list_pids(&self) -> Result<Vec<i32>, NativeError> {
            panic!("the worker owns the scan")
        }

        fn snapshot_reader(&self) -> Option<SnapshotReader> {
            Some(|| {
                std::thread::sleep(Duration::from_millis(60));
                Ok(Default::default())
            })
        }
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_scan_started_just_before_classification_makes_it_retryable() {
        tokio::task::LocalSet::new()
            .run_until(async {
                for (method, restart) in METHODS
                    .into_iter()
                    .flat_map(|method| [(method, false), (method, true)])
                {
                    let table: Rc<dyn ProcessTable> = Rc::new(Scans);
                    let scanner = ProcessScanner::with_interval(Rc::clone(&table), 600_000);
                    let pid = std::process::id() as i32;
                    let _pane = scanner.add(Rc::new(Tracker::new(table, pid)));
                    let reader = Rc::clone(&scanner);
                    let mut options = SocketServerOptions::new(
                        Rc::new(move |_| {
                            reader
                                .caller_snapshot(pid)
                                .map(|_| Caller::Owner)
                                .map_err(|error| error.to_string())
                        }),
                        Rc::new(|_| panic!("storage")),
                    );
                    let join = scan_preparer(Rc::clone(&scanner), None, Duration::from_secs(5));
                    let calls = Rc::new(Cell::new(0));
                    options.prepare_caller = Some(Rc::new(move || {
                        let (join, scanner) = (join(), Rc::clone(&scanner));
                        calls.set(calls.get() + 1);
                        let restart = restart && calls.get() == 2;
                        Box::pin(async move {
                            let joined = join.await;
                            if restart {
                                tokio::task::spawn_local(
                                    async move { scanner.refresh(None).await },
                                );
                                tokio::task::yield_now().await;
                            }
                            joined
                        })
                    }));
                    let server = create_socket_server(
                        Methods::from([(
                            method.into(),
                            Method {
                                access: Access::OwnerTerminal,
                                handler: Rc::new(|_, _| {
                                    Box::pin(async { Ok(json!({"rows":[PRIVATE]})) })
                                }),
                            },
                        )]),
                        options,
                    );
                    let connection = Connection {
                        fd: None,
                        connected_at_ms: 0.0,
                    };
                    let line = json!({"method":method}).to_string();
                    let reply = server
                        .inner
                        .handle(
                            &line,
                            connection,
                            Rc::new(AbortSignal::default()),
                            Instant::now(),
                        )
                        .await;
                    assert_eq!(reply["ok"], !restart, "{reply}");
                    if restart {
                        assert_eq!(reply["code"], "unavailable");
                        assert!(!reply.to_string().contains(PRIVATE));
                    }
                }
            })
            .await;
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_closed_write_half_is_refused_for_these_methods_only() {
        tokio::task::LocalSet::new()
            .run_until(async {
                let methods: Methods = METHODS
                    .into_iter()
                    .chain(["desktop-attention"])
                    .map(|name| {
                        let handler: Handler = Rc::new(|_, _| {
                            Box::pin(async {
                                tokio::time::sleep(Duration::from_millis(40)).await;
                                Ok(json!({"rows":[PRIVATE]}))
                            })
                        });
                        (
                            name.to_string(),
                            Method {
                                access: Access::OwnerTerminal,
                                handler,
                            },
                        )
                    })
                    .collect();
                let options = SocketServerOptions::new(
                    Rc::new(|_| Ok(Caller::Owner)),
                    Rc::new(|error| panic!("{error}")),
                );
                let server = create_socket_server(methods, options);
                let dir = tempfile::tempdir().unwrap();
                let path = dir.path().join("socket");
                server.listen(&path).unwrap();
                for (method, half, ok) in [
                    (desktop_access::METHOD, true, false),
                    (desktop_access::METHOD, false, true),
                    (desktop_blockages::METHOD, true, false),
                    (desktop_blockages::METHOD, false, true),
                    (draft_change::METHOD, true, false),
                    (draft_change::METHOD, false, true),
                    ("desktop-attention", true, true),
                ] {
                    let mut client = UnixStream::connect(&path).await.unwrap();
                    let line = format!("{}\n", json!({"method":method}));
                    client.write_all(line.as_bytes()).await.unwrap();
                    if half {
                        client.shutdown().await.unwrap();
                    }
                    let mut seen = Vec::new();
                    while !seen.contains(&b'\n') {
                        assert_ne!(client.read_buf(&mut seen).await.unwrap(), 0);
                    }
                    let reply: Value = serde_json::from_slice(&seen).unwrap();
                    assert_eq!(reply["ok"], ok, "{method} {half}: {reply}");
                    assert_eq!(reply.to_string().contains(PRIVATE), ok);
                }
                server.stop().await;
            })
            .await;
    }
}
