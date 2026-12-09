//! The fetching, the one-shot prints and the interactive loop.
//!
//! Differences: the loop is gone (`fleet control` drives the screen); Node
//! emitters become the listener methods of [`BoardInput`] and
//! [`BoardOutput`]; a reply or snapshot the board cannot read is reported with
//! the serde message, not a `TypeError`; the uncaught exception event
//! carries a panic message, not an error object.

use crate::client::{self, ClientError, DEFAULT_TIMEOUT_MS};
use crate::json::js_stringify;
use serde_json::{Value, json};
use std::fmt;
use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

pub const ENTER: &str = "\x1b[?1049h\x1b[?25l\x1b[?7l\x1b[?2004h";
pub const LEAVE: &str = "\x1b[?2026l\x1b[?2004l\x1b[?7h\x1b[?25h\x1b[?1049l";
const CALL_DEADLINE_MS: u64 = 15_000;

/// Why a board fetch failed: absent/refused socket, deadline, or another error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FetchError {
    Unreachable(String),
    Timeout(String),
    Failed(String),
}

impl fmt::Display for FetchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreachable(message) | Self::Timeout(message) | Self::Failed(message) => {
                f.write_str(message)
            }
        }
    }
}

pub type FetchFuture = Pin<Box<dyn Future<Output = Result<Value, FetchError>>>>;
pub type FetchFn = Rc<dyn Fn(&Path, Option<u64>) -> FetchFuture>;
pub type CallFuture = Pin<Box<dyn Future<Output = Result<Value, String>>>>;
pub type CallFn = Rc<dyn Fn(&Path, &str, &Value) -> CallFuture>;
/// Asked on the transport's own thread right before the request leaves;
/// `false` sends nothing and the call fails with [`NOT_STARTED`].
pub type Gate = Arc<dyn Fn() -> bool + Send + Sync>;
pub type GatedCallFn = Rc<dyn Fn(&Path, &str, &Value, Gate) -> CallFuture>;
pub const NOT_STARTED: &str = "not sent: the request did not start in time";
pub type NowFn = Rc<dyn Fn() -> i64>;

/// `String(value)` for a reply field (missing is `undefined`).
fn js_string(value: Option<&Value>) -> String {
    match value {
        None => "undefined".to_string(),
        Some(Value::String(text)) => text.clone(),
        Some(Value::Object(_)) => "[object Object]".to_string(),
        Some(other) => js_stringify(other),
    }
}

/// The text of a refused reply. The daemon's `unavailable` (its process scan
/// is late, so it could not identify the caller) is a pause, not a refusal:
/// a viewer keeps its last snapshot and shows this line while it retries.
pub fn refusal_text(reply: &Value) -> String {
    if reply.get("code").and_then(Value::as_str) == Some("unavailable") {
        return "the daemon could not identify the caller yet (process scan late)".to_string();
    }
    js_string(reply.get("error"))
}

async fn ask(socket: &Path, body: Value, timeout_ms: u64) -> Result<Value, ClientError> {
    ask_gated(socket, body, timeout_ms, Arc::new(|| true)).await
}

async fn ask_gated(
    socket: &Path,
    body: Value,
    timeout_ms: u64,
    gate: Gate,
) -> Result<Value, ClientError> {
    let socket = socket.to_path_buf();
    let asked = tokio::task::spawn_blocking(move || {
        if gate() {
            client::request(&socket, &body, timeout_ms)
        } else {
            Err(ClientError::Failed(NOT_STARTED.to_string()))
        }
    });
    match asked.await {
        Ok(reply) => reply,
        Err(error) => Err(ClientError::Failed(error.to_string())),
    }
}

/// `fetchBoard`: the `board` snapshot of the daemon behind `socket`; a
/// `timeout_ms` bounds the whole exchange, not each read.
pub fn fetch_board(socket: &Path, timeout_ms: Option<u64>) -> FetchFuture {
    let socket = socket.to_path_buf();
    Box::pin(async move {
        let asked = ask(
            &socket,
            json!({ "method": "board" }),
            timeout_ms.unwrap_or(DEFAULT_TIMEOUT_MS),
        );
        let total_timeout = |ms| format!("no board within {ms} ms");
        let answered = match timeout_ms {
            Some(ms) => tokio::time::timeout(Duration::from_millis(ms), asked)
                .await
                .unwrap_or_else(|_| Err(ClientError::Timeout(total_timeout(ms)))),
            None => asked.await,
        };
        let reply = answered.map_err(|error| match error {
            ClientError::Unreachable(message) => FetchError::Unreachable(message),
            ClientError::Timeout(message) => {
                FetchError::Timeout(timeout_ms.map_or(message, total_timeout))
            }
            ClientError::Failed(message) => FetchError::Failed(message),
        })?;
        if reply.get("ok") != Some(&Value::Bool(true)) {
            return Err(FetchError::Failed(refusal_text(&reply)));
        }
        Ok(reply.get("result").cloned().unwrap_or(Value::Null))
    })
}

/// `callDaemon`: one method call; a refusal is the error text.
pub fn call_daemon(socket: &Path, method: &str, params: &Value) -> CallFuture {
    call_daemon_gated(socket, method, params, Arc::new(|| true))
}

/// [`call_daemon`], sent only if `gate` still holds on the blocking thread
/// that would connect.
pub fn call_daemon_gated(socket: &Path, method: &str, params: &Value, gate: Gate) -> CallFuture {
    call_daemon_with(socket, method, params, CALL_DEADLINE_MS, gate)
}

/// `call_daemon` with the socket given up after `deadline_ms`.
pub fn call_daemon_within(
    socket: &Path,
    method: &str,
    params: &Value,
    deadline_ms: u64,
) -> CallFuture {
    call_daemon_with(socket, method, params, deadline_ms, Arc::new(|| true))
}

fn call_daemon_with(
    socket: &Path,
    method: &str,
    params: &Value,
    deadline_ms: u64,
    gate: Gate,
) -> CallFuture {
    let socket = socket.to_path_buf();
    let body = json!({ "method": method, "params": params });
    Box::pin(async move {
        let reply = ask_gated(&socket, body, deadline_ms, gate)
            .await
            .map_err(|error| error.to_string())?;
        if reply.get("ok") == Some(&Value::Bool(true)) {
            Ok(reply.get("result").cloned().unwrap_or(Value::Null))
        } else {
            Err(js_string(reply.get("error")))
        }
    })
}

/// `call` behind `gate`, checked when the call is made: a transport that
/// starts at once.
pub fn gated(call: CallFn) -> GatedCallFn {
    Rc::new(move |socket, method, params, gate| {
        if gate() {
            call(socket, method, params)
        } else {
            Box::pin(async { Err(NOT_STARTED.to_string()) })
        }
    })
}

pub trait Writer {
    fn write(&self, text: &str);
}

/// The keyboard side: raw mode and the data events.
pub trait BoardInput {
    fn set_raw_mode(&self, _on: bool) {}
    fn on_data(&self, listener: DataListener);
    fn off_data(&self);
    fn resume(&self) {}
    fn pause(&self) {}
    fn is_tty(&self) -> bool {
        false
    }
}

/// The screen side: size, writes, and the resize and failure events.
pub trait BoardOutput: Writer {
    fn columns(&self) -> Option<usize> {
        None
    }
    fn rows(&self) -> Option<usize> {
        None
    }
    fn is_tty(&self) -> bool {
        false
    }
    fn on_resize(&self, listener: Rc<dyn Fn()>);
    fn off_resize(&self);
    /// The stream failed or closed (`error` and `close`).
    fn on_failure(&self, listener: Rc<dyn Fn()>);
    fn off_failure(&self);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoardEvent {
    Sigint,
    Sigterm,
    Sighup,
    Exit,
    UncaughtException,
}

/// A `process.on` listener: it gets the message of an exception.
pub type EventListener = Rc<dyn Fn(Option<String>)>;
pub type DataListener = Rc<dyn Fn(&str)>;

pub struct BoardIo {
    pub stdin: Rc<dyn BoardInput>,
    pub stdout: Rc<dyn BoardOutput>,
    pub stderr: Rc<dyn Writer>,
    /// `process.on`: the listener gets the error message for exceptions.
    pub on: Rc<dyn Fn(BoardEvent, EventListener)>,
    pub exit: Rc<dyn Fn(i32)>,
}

/// `Number(text)` for a string, as far as `COLUMNS` needs it.
fn js_number_of(text: &str) -> f64 {
    let trimmed = text.trim_matches(|char: char| char.is_whitespace() || char == '\u{feff}');
    if trimmed.is_empty() {
        return 0.0;
    }
    for (prefix, radix) in [
        ("0x", 16),
        ("0X", 16),
        ("0o", 8),
        ("0O", 8),
        ("0b", 2),
        ("0B", 2),
    ] {
        if let Some(digits) = trimmed.strip_prefix(prefix) {
            return u64::from_str_radix(digits, radix).map_or(f64::NAN, |value| value as f64);
        }
    }
    match trimmed {
        "Infinity" | "+Infinity" => return f64::INFINITY,
        "-Infinity" => return f64::NEG_INFINITY,
        _ => {}
    }
    let decimal = trimmed
        .trim_start_matches(['+', '-'])
        .chars()
        .all(|char| char.is_ascii_digit() || matches!(char, '.' | 'e' | 'E' | '+' | '-'))
        && trimmed.chars().any(|char| char.is_ascii_digit());
    if decimal {
        trimmed.parse::<f64>().unwrap_or(f64::NAN)
    } else {
        f64::NAN
    }
}

pub fn columns_of(env: &dyn Fn(&str) -> Option<String>) -> usize {
    let wanted = env("COLUMNS").map_or(f64::NAN, |text| js_number_of(&text));
    if wanted.is_finite() && wanted.fract() == 0.0 && wanted >= 1.0 {
        wanted as usize
    } else {
        80
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unavailable_reply_reads_as_a_pause_and_other_refusals_keep_their_text() {
        let late = json!({"ok": false, "code": "unavailable", "error": "owner action refused"});
        assert!(refusal_text(&late).contains("process scan late"));
        let refused = json!({"ok": false, "code": "forbidden", "error": "owner action refused"});
        assert_eq!(refusal_text(&refused), "owner action refused");
        assert_eq!(refusal_text(&json!({"ok": false})), "undefined");
    }
}
