use crate::exec::{ExecError, ExecOptions, command_line, exec_file, shell_quote};
use crate::platform::notify::Sender;
use crate::runtime::{
    AgentInfo, AgentStart, AgentStatus, Capabilities, Identity, MetadataReport, PaneEntry,
    PaneObservation, PaneProcess, PaneProcesses, PaneRuntime, PromptOptions, ReadOptions,
    ReadSource, RuntimeError, SHELLS, Sound, WorkspaceCreated, WorkspaceEntry,
    code as runtime_code,
};
use crate::tools::registry::LocalFuture;
use regex::Regex;
use serde_json::{Map, Value, json};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::process::Stdio;
use std::rc::Rc;
use std::sync::LazyLock;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
};
use std::time::Duration;
use tokio::process::Command;
use tokio::sync::{Notify, OwnedSemaphorePermit, Semaphore, mpsc, oneshot, watch};
use tokio::time::Instant;

pub const WORKSPACE_LABEL: &str = "fleet.workspace";
pub const TAB_LABEL: &str = "fleet.label";
/// The workspace's own label, on each of its terminals: `fleet.label` is the
/// tab's, which a rename changes.
pub const SPACE_LABEL: &str = "fleet.space";
pub const AGENT_LABEL: &str = "fleet.agent";
pub const DISPLAY_LABEL: &str = "fleet.display";
pub const KIND_LABEL: &str = "fleet.kind";
pub const PID_LABEL: &str = "fleet.pid";
pub const APP_SPACE_LABEL: &str = "herdr.space";
pub const APP_TAB_LABEL: &str = "herdr.tab";

const DEFAULT_DEADLINE_MS: u64 = 10_000;
const DEADLINE_MARGIN_MS: u64 = 5_000;
const DEFAULT_START_TIMEOUT_MS: u64 = 30_000;
const MAX_BUFFER_BYTES: usize = 16 * 1024 * 1024;
const STDERR_TAIL_CHARS: usize = 4096;
const START_POLL_MS: u64 = 100;
/// How long the shell must stay back in front, once the typed command left
/// it, before the start counts that command as ended: a shell function
/// wrapping the agent can hold the shell between two of its programs.
const START_EXITED_SETTLE_MS: i64 = 3_000;
const FOREGROUND_SAMPLE_WAIT_MS: i64 = 3_000;
const HC_NAME_MAX_CHARS: usize = 32;
const NAME_TRIES: usize = 9;
const HC_OLDEST_TESTED: &str = "0.1.0";
const HC_NEWEST_TESTED_PATCH: u64 = 17;
const RESET: &str = "hc_reset";
static HC_TESTED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^0\.1\.(\d+)$").expect("valid pattern"));

/// Names the hc range fleet has tested: 0.1.0 up to the newest 0.1 patch it pins.
pub fn hc_tested_range() -> String {
    format!("{HC_OLDEST_TESTED} to 0.1.{HC_NEWEST_TESTED_PATCH}")
}

/// A version inside the accepted 0.1 series but newer than the newest tested one.
pub fn hc_newer_than_tested(version: &str) -> bool {
    HC_TESTED.captures(version).is_some_and(|found| {
        found[1]
            .parse::<u64>()
            .map_or(true, |patch| patch > HC_NEWEST_TESTED_PATCH)
    })
}

#[derive(Debug, Clone, Default)]
pub struct HcOptions {
    pub health: Option<crate::health::Recorder>,
    pub binary: String,
    pub env: Vec<(String, String)>,
    pub notifier: String,
    pub app: Option<String>,
}

#[derive(Debug)]
pub struct Hc {
    options: HcOptions,
    native_notifier: Option<Sender>,
    workspaces_opened: Cell<u64>,
    observation_generation: Arc<AtomicU64>,
    reads: RefCell<Option<Rc<HcConnection>>>,
    writes: RefCell<WriteLanes>,
    stopped: Cell<bool>,
    warned_newer: Cell<bool>,
}

type Json = Map<String, Value>;

/// hc answers one request at a time per stream and holds a send while its
/// terminal prints. Terminals written to at the same time get a stream each.
const WRITE_LANES: usize = 4;

#[derive(Debug, Default)]
struct WriteLanes {
    connections: [Option<Rc<HcConnection>>; WRITE_LANES],
    terminals: BTreeMap<String, LaneUse>,
}

#[derive(Debug)]
struct LaneUse {
    lane: usize,
    writes: usize,
}

impl WriteLanes {
    /// The lane that already serves the terminal, to keep its writes in order,
    /// or else the least used one.
    fn join(&mut self, terminal: &str) -> usize {
        // hc may still be typing a write whose answer was lost. The next one to
        // that terminal waits on the same lane until the stream is gone.
        let unanswered = self.connections.each_ref().map(|connection| {
            connection
                .as_ref()
                .is_some_and(|connection| connection.replacing())
        });
        self.terminals
            .retain(|_, held| held.writes > 0 || unanswered[held.lane]);
        let mut used = [0; WRITE_LANES];
        for held in self.terminals.values() {
            used[held.lane] += held.writes;
        }
        let free = (0..WRITE_LANES).min_by_key(|&lane| used[lane]).unwrap_or(0);
        let held = self
            .terminals
            .entry(terminal.to_string())
            .or_insert(LaneUse {
                lane: free,
                writes: 0,
            });
        held.writes += 1;
        held.lane
    }

    fn leave(&mut self, terminal: &str) {
        if let Some(held) = self.terminals.get_mut(terminal) {
            held.writes -= 1;
        }
    }
}

struct LaneGuard<'a> {
    lanes: &'a RefCell<WriteLanes>,
    terminal: String,
}

impl Drop for LaneGuard<'_> {
    fn drop(&mut self) {
        self.lanes.borrow_mut().leave(&self.terminal);
    }
}

struct Terminal(Json);

impl Terminal {
    fn text(&self, key: &str) -> Option<&str> {
        self.0.get(key).and_then(Value::as_str)
    }

    fn address(&self) -> &str {
        self.text("address").unwrap_or("")
    }

    fn label(&self, key: &str) -> Option<&str> {
        self.0
            .get("labels")
            .and_then(Value::as_object)
            .and_then(|labels| labels.get(key))
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
    }

    fn live(&self) -> bool {
        self.text("state") == Some("live")
    }

    fn pid(&self) -> Option<i64> {
        self.0.get("pid").and_then(Value::as_i64)
    }

    fn foreground(&self) -> Option<(i64, &str)> {
        let foreground = self.0.get("foreground").and_then(Value::as_object)?;
        Some((
            foreground.get("pid").and_then(Value::as_i64)?,
            foreground.get("name").and_then(Value::as_str).unwrap_or(""),
        ))
    }

    fn shell_in_front(&self) -> bool {
        matches!(
            (self.pid(), self.foreground()),
            (Some(pid), Some((front, name)))
                if front == pid && SHELLS.contains(&name.trim_start_matches('-'))
        )
    }

    /// The agent fleet started, still in front: an older build's terminal,
    /// without `fleet.pid`, only needs its shell out of the way.
    fn running(&self) -> bool {
        self.label(AGENT_LABEL).is_some()
            && !self.shell_in_front()
            && self.label(PID_LABEL).is_none_or(|pid| {
                self.foreground()
                    .is_some_and(|(front, _)| front.to_string() == pid)
            })
    }

    fn status_changed_ms(&self) -> Option<i64> {
        self.0.get("status_ms").and_then(Value::as_i64)
    }

    fn status(&self) -> AgentStatus {
        status_word(
            self.0
                .get("status")
                .and_then(Value::as_object)
                .and_then(|status| status.get("state"))
                .and_then(Value::as_str),
        )
    }

    fn created_ms(&self) -> Option<i64> {
        self.0.get("created_ms").and_then(Value::as_i64)
    }

    fn agent(&self) -> AgentInfo {
        AgentInfo {
            name: self.label(AGENT_LABEL).map(str::to_string),
            status: self.status(),
            pane_id: self.address().to_string(),
            workspace_id: self.label(WORKSPACE_LABEL).unwrap_or("").to_string(),
            cwd: self.text("cwd").map(str::to_string),
        }
    }
}

fn status_word(word: Option<&str>) -> AgentStatus {
    match word {
        Some("idle") => AgentStatus::Idle,
        Some("working") => AgentStatus::Working,
        Some("done") => AgentStatus::Done,
        Some("blocked" | "error") => AgentStatus::Blocked,
        _ => AgentStatus::Unknown,
    }
}

/// hc addresses count in base 36 after the `t`: `t7`, `t4q`, `t1c6`.
fn looks_like_address(name: &str) -> bool {
    name.strip_prefix('t').is_some_and(|rest| {
        rest.starts_with(|c: char| c.is_ascii_digit())
            && rest
                .chars()
                .all(|c| c.is_ascii_digit() || c.is_ascii_lowercase())
    })
}

fn trim_name_end(name: &str) -> &str {
    name.trim_end_matches(['-', '.', '_'])
}

/// A workspace's label from its terminals: any `fleet.space`, else the oldest
/// terminal's tab label (terminals opened before `fleet.space` existed).
fn space_of<'a>(terminals: impl IntoIterator<Item = &'a Terminal>) -> String {
    let mut terminals: Vec<&Terminal> = terminals.into_iter().collect();
    terminals.sort_by_key(|terminal| terminal.created_ms());
    terminals
        .iter()
        .find_map(|terminal| terminal.label(SPACE_LABEL))
        .or_else(|| {
            terminals
                .first()
                .and_then(|terminal| terminal.label(TAB_LABEL))
        })
        .unwrap_or("")
        .to_string()
}

pub fn terminal_name(label: &str) -> String {
    let base = label.strip_prefix("fleet:").unwrap_or(label);
    let mut name = String::new();
    for character in base.chars().flat_map(char::to_lowercase) {
        if character.is_ascii_alphanumeric() || matches!(character, '_' | '.') {
            name.push(character);
        } else if !name.is_empty() && !name.ends_with('-') {
            name.push('-');
        }
    }
    let name: String = name
        .trim_start_matches(['-', '.', '_'])
        .chars()
        .take(HC_NAME_MAX_CHARS)
        .collect();
    let name = trim_name_end(&name);
    let name = if name.is_empty() {
        "fleet".to_string()
    } else if looks_like_address(name) {
        format!("f-{name}")
    } else {
        name.to_string()
    };
    let name: String = name.chars().take(HC_NAME_MAX_CHARS).collect();
    trim_name_end(&name).to_string()
}

fn numbered_name(name: &str, attempt: usize) -> String {
    if attempt == 0 {
        return name.to_string();
    }
    let suffix = format!("-{}", attempt + 1);
    let base: String = name
        .chars()
        .take(HC_NAME_MAX_CHARS - suffix.len())
        .collect();
    format!("{}{suffix}", trim_name_end(&base))
}

fn failure(code: &str, message: impl Into<String>) -> RuntimeError {
    RuntimeError {
        code: code.to_string(),
        message: message.into(),
    }
}

fn renamed_not_found(code: &str, error: RuntimeError) -> RuntimeError {
    if error.code == "hc_not_found" {
        failure(code, error.message)
    } else {
        error
    }
}

fn agent_not_found(target: &str) -> RuntimeError {
    failure(
        runtime_code::AGENT_NOT_FOUND,
        format!("agent target {target} not found"),
    )
}

fn tail(text: &str) -> String {
    let text = text.trim();
    let skip = text.chars().count().saturating_sub(STDERR_TAIL_CHARS);
    text.chars().skip(skip).collect()
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as i64)
}

pub fn create_hc(options: HcOptions) -> Hc {
    Hc {
        options,
        native_notifier: None,
        workspaces_opened: Cell::new(0),
        observation_generation: Arc::new(AtomicU64::new(0)),
        reads: RefCell::new(None),
        writes: RefCell::default(),
        stopped: Cell::new(false),
        warned_newer: Cell::new(false),
    }
}

impl Hc {
    pub fn with_native_notifier(mut self, sender: Sender) -> Self {
        self.native_notifier = Some(sender);
        self
    }

    pub fn untested_version(&self, version: &str) -> Option<String> {
        if !HC_TESTED.is_match(version) {
            return Some(format!(
                "hc {version} is outside the tested range {}",
                hc_tested_range()
            ));
        }
        if hc_newer_than_tested(version) && !self.warned_newer.replace(true) {
            eprintln!(
                "fleet: hc {version} is newer than the newest tested version (0.1.{HC_NEWEST_TESTED_PATCH}); running anyway, its output or flags may have changed"
            );
        }
        None
    }

    pub fn observation_generation(&self) -> u64 {
        self.observation_generation.load(Ordering::Acquire)
    }

    /// Shared with the persistent transport and board observation cache.
    pub fn invalidate_observations(&self) {
        self.observation_generation.fetch_add(1, Ordering::AcqRel);
    }

    pub(crate) fn metadata_generation(&self) -> u64 {
        self.connections()
            .iter()
            .map(|connection| connection.shared.generation.load(Ordering::Acquire))
            .fold(0, u64::wrapping_add)
    }

    fn connections(&self) -> Vec<Rc<HcConnection>> {
        let writes = self.writes.borrow();
        self.reads
            .borrow()
            .iter()
            .chain(writes.connections.iter().flatten())
            .cloned()
            .collect()
    }

    pub async fn shutdown(&self) {
        self.stopped.set(true);
        let connections = self.connections();
        for connection in &connections {
            connection.stop();
        }
        for connection in connections {
            let mut finished = connection.finished.clone();
            let _ = finished.wait_for(|done| *done).await;
        }
    }

    pub async fn observe_panes(&self) -> Result<Vec<PaneObservation>, RuntimeError> {
        let result = self
            .call("terminal.list", json!({}), DEFAULT_DEADLINE_MS)
            .await?;
        let terminals = result
            .get("terminals")
            .and_then(Value::as_array)
            .ok_or_else(|| failure("hc_failed", "hc terminal.list: no terminals"))?;
        let mut seen = std::collections::HashSet::new();
        terminals
            .iter()
            .map(|value| {
                let fields = value
                    .as_object()
                    .ok_or_else(|| failure("hc_failed", "hc terminal.list: invalid terminal"))?;
                let terminal = Terminal(fields.clone());
                let labels_valid = fields.get("labels").is_none_or(|labels| {
                    labels
                        .as_object()
                        .is_some_and(|labels| labels.values().all(Value::is_string))
                });
                let foreground_valid = terminal
                    .foreground()
                    .is_some_and(|(pid, name)| pid > 0 && !name.is_empty());
                if !labels_valid
                    || terminal.address().is_empty()
                    || !seen.insert(terminal.address().to_string())
                    || !matches!(terminal.text("state"), Some("live" | "ended"))
                    || (terminal.live() && terminal.pid().is_none_or(|pid| pid <= 0))
                    || (terminal.live()
                        && terminal.label(AGENT_LABEL).is_some()
                        && !foreground_valid)
                {
                    return Err(failure(
                        "hc_failed",
                        "hc terminal.list: invalid terminal identity",
                    ));
                }
                Ok(PaneObservation {
                    pane_id: terminal.address().to_string(),
                    shell_pid: terminal.pid(),
                    status: (terminal.live() && terminal.running()).then(|| terminal.status()),
                    workspace: terminal.label(WORKSPACE_LABEL).map(str::to_string),
                    created_ms: terminal.created_ms(),
                    status_ms: terminal.status_changed_ms(),
                })
            })
            .collect()
    }

    fn env(&self) -> Option<Vec<(String, String)>> {
        (!self.options.env.is_empty()).then(|| {
            let mut env: Vec<(String, String)> = std::env::vars().collect();
            env.retain(|(key, _)| !self.options.env.iter().any(|(extra, _)| extra == key));
            env.extend(self.options.env.iter().cloned());
            env
        })
    }

    async fn program(
        &self,
        binary: &str,
        args: &[String],
        stdin: Option<Vec<u8>>,
        deadline_ms: u64,
    ) -> Result<String, RuntimeError> {
        let health = self.options.health.clone();
        self.program_with(health, binary, args, stdin, deadline_ms)
            .await
    }

    async fn program_with(
        &self,
        health: Option<crate::health::Recorder>,
        binary: &str,
        args: &[String],
        stdin: Option<Vec<u8>>,
        deadline_ms: u64,
    ) -> Result<String, RuntimeError> {
        let options = ExecOptions {
            health,
            timeout_ms: deadline_ms,
            max_buffer: MAX_BUFFER_BYTES,
            cwd: None,
            env: self.env(),
            unset: super::NOT_INHERITED,
            stdin,
        };
        let shown = command_line(binary, args);
        match exec_file(binary, args, &options).await {
            Ok(output) => Ok(output.stdout),
            Err(ExecError::MaxBuffer) => Err(failure(
                "hc_failed",
                format!("{shown}: output is too large"),
            )),
            Err(ExecError::Killed) => Err(failure(
                runtime_code::TIMEOUT,
                format!("{shown} did not answer within {deadline_ms} ms"),
            )),
            Err(ExecError::Exited {
                code,
                signal,
                stderr,
                message,
                ..
            }) => {
                let how = match (code, signal) {
                    (Some(code), _) => format!("exited with code {code}"),
                    (None, Some(signal)) => signal,
                    (None, None) => message,
                };
                let stderr = tail(&stderr);
                let suffix = if stderr.is_empty() {
                    String::new()
                } else {
                    format!(": {stderr}")
                };
                Err(failure("hc_failed", format!("{shown} {how}{suffix}")))
            }
            Err(ExecError::Spawn { message }) => {
                let code = if binary == self.options.notifier
                    && args.first().is_some_and(|arg| arg == "-e")
                {
                    runtime_code::NOTIFICATION_NOT_STARTED
                } else {
                    "hc_failed"
                };
                Err(failure(code, format!("{shown}: {message}")))
            }
        }
    }

    async fn call(
        &self,
        method: &str,
        params: Value,
        deadline_ms: u64,
    ) -> Result<Value, RuntimeError> {
        let span = self
            .options
            .health
            .as_ref()
            .map(|health| health.host(method));
        let mutation = !matches!(
            method,
            "terminal.get" | "terminal.list" | "terminal.read" | "server.status" | "server.info"
        );
        if mutation {
            self.invalidate_observations();
        }
        let result = self.call_inner(method, params, deadline_ms, mutation).await;
        if mutation || result.is_err() {
            self.invalidate_observations();
        }
        if let Some(span) = span {
            span.finish(match &result {
                Ok(_) => crate::health::Outcome::Ok,
                Err(error) if error.code == runtime_code::TIMEOUT => {
                    crate::health::Outcome::Timeout
                }
                Err(_) => crate::health::Outcome::Failed,
            });
        }
        result
    }

    async fn call_inner(
        &self,
        method: &str,
        params: Value,
        deadline_ms: u64,
        mutation: bool,
    ) -> Result<Value, RuntimeError> {
        if self.stopped.get() {
            return Err(stopped_connection());
        }
        // hc 0.1.17 serves one request at a time per stream. A waiting
        // prompt must leave the persistent mutation lane available for escape.
        if method == "terminal.send" && params["wait"] == true {
            let health = self.options.health.clone();
            return self.call_alone(health, method, params, deadline_ms).await;
        }
        let _lane;
        let connection = if mutation {
            let terminal = params["terminal"].as_str().unwrap_or_default();
            let mut writes = self.writes.borrow_mut();
            let lane = writes.join(terminal);
            _lane = LaneGuard {
                lanes: &self.writes,
                terminal: terminal.to_string(),
            };
            self.connection(&mut writes.connections[lane], true)
        } else {
            self.connection(&mut self.reads.borrow_mut(), false)
        };
        let shown = command_line(&self.options.binary, &["connect".to_string()]);
        let deadline = Instant::now() + Duration::from_millis(deadline_ms);
        let mut result = connection
            .call_until(deadline, method, params.clone(), deadline_ms, &shown)
            .await;
        if !mutation && matches!(&result, Err(error) if error.code == RESET) {
            result = connection
                .call_until(deadline, method, params, deadline_ms, &shown)
                .await;
        }
        result.map_err(|error| {
            if error.code == RESET {
                failure("hc_failed", error.message)
            } else {
                error
            }
        })
    }

    /// A call in a process of its own, for one that can last a whole turn.
    async fn call_alone(
        &self,
        health: Option<crate::health::Recorder>,
        method: &str,
        params: Value,
        deadline_ms: u64,
    ) -> Result<Value, RuntimeError> {
        let request = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
        let line = format!("{request}\n").into_bytes();
        let stdout = self
            .program_with(
                health,
                &self.options.binary,
                &["connect".to_string()],
                Some(line),
                deadline_ms,
            )
            .await?;
        let reply = stdout
            .lines()
            .find(|line| !line.trim().is_empty())
            .and_then(|line| serde_json::from_str::<Value>(line).ok())
            .ok_or_else(|| failure("hc_failed", format!("hc {method}: no reply")))?;
        decode_reply(method, reply)
    }

    fn connection(
        &self,
        slot: &mut Option<Rc<HcConnection>>,
        serial_writes: bool,
    ) -> Rc<HcConnection> {
        Rc::clone(slot.get_or_insert_with(|| {
            Rc::new(HcConnection::start(
                self.options.binary.clone(),
                self.env(),
                self.options.health.as_ref().map(|health| {
                    let sink = health.command_spawn_sink(&self.options.binary);
                    Arc::new(move |success, duration| {
                        sink.record(
                            if success {
                                crate::health::Outcome::Ok
                            } else {
                                crate::health::Outcome::Failed
                            },
                            duration,
                        );
                    }) as SpawnObserver
                }),
                Arc::clone(&self.observation_generation),
                serial_writes,
            ))
        }))
    }

    async fn get(&self, terminal: &str) -> Result<Terminal, RuntimeError> {
        match self
            .call(
                "terminal.get",
                json!({"terminal": terminal}),
                DEFAULT_DEADLINE_MS,
            )
            .await?
        {
            Value::Object(found) => Ok(Terminal(found)),
            _ => Err(failure("hc_failed", "hc terminal.get: not an object")),
        }
    }

    async fn live_pane(&self, pane_id: &str) -> Result<Terminal, RuntimeError> {
        let pane = self
            .get(pane_id)
            .await
            .map_err(|error| renamed_not_found(runtime_code::PANE_NOT_FOUND, error))?;
        if pane.live() {
            Ok(pane)
        } else {
            Err(failure(
                runtime_code::PANE_NOT_FOUND,
                format!("pane {pane_id} ended"),
            ))
        }
    }

    async fn list(&self, labels: Value) -> Result<Vec<Terminal>, RuntimeError> {
        let result = self
            .call(
                "terminal.list",
                json!({"labels": labels}),
                DEFAULT_DEADLINE_MS,
            )
            .await?;
        let Some(Value::Array(terminals)) = result.get("terminals") else {
            return Err(failure("hc_failed", "hc terminal.list: no terminals"));
        };
        Ok(terminals
            .iter()
            .filter_map(Value::as_object)
            .map(|terminal| Terminal(terminal.clone()))
            .filter(Terminal::live)
            .collect())
    }

    /// A target naming a terminal by its address is that terminal, whatever
    /// another terminal's labels say; otherwise the `fleet.agent` label, then
    /// the hc name.
    async fn find(&self, target: &str) -> Result<Option<Terminal>, RuntimeError> {
        if looks_like_address(target)
            && let Some(found) = self.live_terminal(target).await?
            && found.address() == target
        {
            return Ok(Some(found));
        }
        let mut named = self.list(json!({ AGENT_LABEL: target })).await?;
        if let Some(running) = named.iter().position(Terminal::running) {
            return Ok(Some(named.swap_remove(running)));
        }
        if let Some(stale) = named.into_iter().next() {
            return Ok(Some(stale));
        }
        self.live_terminal(target).await
    }

    async fn live_terminal(&self, target: &str) -> Result<Option<Terminal>, RuntimeError> {
        match self.get(target).await {
            Ok(found) => Ok(found.live().then_some(found)),
            Err(error) if error.code == "hc_not_found" => Ok(None),
            Err(error) => Err(error),
        }
    }

    async fn sampled_pane(&self, pane_id: &str) -> Result<Terminal, RuntimeError> {
        let deadline = now_ms() + FOREGROUND_SAMPLE_WAIT_MS;
        loop {
            let pane = self.live_pane(pane_id).await?;
            if pane.foreground().is_some() || now_ms() >= deadline {
                return Ok(pane);
            }
            tokio::time::sleep(Duration::from_millis(START_POLL_MS)).await;
        }
    }

    async fn running_agent(&self, target: &str) -> Result<Terminal, RuntimeError> {
        match self.find(target).await? {
            Some(found) if found.running() => Ok(found),
            _ => Err(agent_not_found(target)),
        }
    }

    async fn label(&self, terminal: &str, labels: Value) -> Result<(), RuntimeError> {
        self.call(
            "terminal.label",
            json!({"terminal": terminal, "labels": labels}),
            DEFAULT_DEADLINE_MS,
        )
        .await
        .map(|_| ())
        .map_err(|error| renamed_not_found(runtime_code::PANE_NOT_FOUND, error))
    }

    pub async fn version(&self) -> Result<String, RuntimeError> {
        let output = self
            .program(
                &self.options.binary,
                &["--version".to_string()],
                None,
                DEFAULT_DEADLINE_MS,
            )
            .await?;
        output
            .split_whitespace()
            .find(|word| word.starts_with(|c: char| c.is_ascii_digit()))
            .map(str::to_string)
            .ok_or_else(|| failure("hc_failed", "hc --version: no version"))
    }

    pub async fn server_running(&self) -> Result<bool, RuntimeError> {
        match self
            .call("server.status", json!({}), DEFAULT_DEADLINE_MS)
            .await
        {
            Ok(_) => Ok(true),
            Err(error) if error.code == "hc_unavailable" => Ok(false),
            Err(error) => Err(error),
        }
    }

    fn new_workspace_id(&self) -> String {
        let opened = self.workspaces_opened.get();
        self.workspaces_opened.set(opened + 1);
        format!("w{:x}{opened}", now_ms())
    }

    async fn open(
        &self,
        workspace_id: &str,
        space: &str,
        cwd: &str,
        label: &str,
        env: &[(String, String)],
        program: Option<&[String]>,
    ) -> Result<WorkspaceCreated, RuntimeError> {
        let env: Json = env
            .iter()
            .map(|(key, value)| (key.clone(), Value::String(value.clone())))
            .collect();
        let name = terminal_name(label);
        for attempt in 0..NAME_TRIES {
            let numbered = numbered_name(&name, attempt);
            let mut params = json!({
                "cwd": cwd,
                "name": numbered,
                "labels": {
                    WORKSPACE_LABEL: workspace_id,
                    SPACE_LABEL: space,
                    TAB_LABEL: label,
                    APP_SPACE_LABEL: workspace_id,
                    APP_TAB_LABEL: format!("fleet-{numbered}"),
                },
                "env": env,
                "no_parent": true,
                "no_notify": true,
            });
            if let Some(program) = program {
                params["argv"] = json!(program);
            }
            match self.call("terminal.run", params, DEFAULT_DEADLINE_MS).await {
                Ok(created) => {
                    let address = created
                        .get("address")
                        .and_then(Value::as_str)
                        .ok_or_else(|| failure("hc_failed", "hc terminal.run: no address"))?;
                    return Ok(WorkspaceCreated {
                        workspace_id: workspace_id.to_string(),
                        tab_id: address.to_string(),
                        pane_id: address.to_string(),
                    });
                }
                Err(error) if error.code == "hc_name_taken" => continue,
                Err(error) => return Err(error),
            }
        }
        Err(failure(
            "hc_name_taken",
            format!("no free hc name for {name}"),
        ))
    }

    pub async fn workspace_create(
        &self,
        cwd: &str,
        label: &str,
        env: &[(String, String)],
    ) -> Result<WorkspaceCreated, RuntimeError> {
        self.open(&self.new_workspace_id(), label, cwd, label, env, None)
            .await
    }

    async fn workspace_terminals(&self, workspace_id: &str) -> Result<Vec<Terminal>, RuntimeError> {
        let terminals = self.list(json!({ WORKSPACE_LABEL: workspace_id })).await?;
        if terminals.is_empty() {
            return Err(failure(
                "workspace_not_found",
                format!("workspace {workspace_id} not found"),
            ));
        }
        Ok(terminals)
    }

    pub async fn tab_create(
        &self,
        workspace_id: &str,
        cwd: &str,
        label: &str,
        env: &[(String, String)],
    ) -> Result<WorkspaceCreated, RuntimeError> {
        let space = space_of(&self.workspace_terminals(workspace_id).await?);
        self.open(workspace_id, &space, cwd, label, env, None).await
    }

    async fn close(&self, terminal: &str) -> Result<(), RuntimeError> {
        let killed = self
            .get(terminal)
            .await
            .map_err(|error| renamed_not_found(runtime_code::PANE_NOT_FOUND, error))?
            .live();
        if killed {
            self.call(
                "terminal.kill",
                json!({"terminal": terminal}),
                DEFAULT_DEADLINE_MS,
            )
            .await
            .map_err(|error| renamed_not_found(runtime_code::PANE_NOT_FOUND, error))?;
        }
        match self
            .call(
                "terminal.rm",
                json!({"terminal": terminal}),
                DEFAULT_DEADLINE_MS,
            )
            .await
        {
            Ok(_) => Ok(()),
            Err(error) if error.code == "hc_not_found" || (killed && error.code == "hc_live") => {
                Ok(())
            }
            Err(error) => Err(error),
        }
    }

    pub async fn workspace_close(&self, workspace_id: &str) -> Result<(), RuntimeError> {
        for terminal in self.workspace_terminals(workspace_id).await? {
            self.close(terminal.address()).await?;
        }
        Ok(())
    }

    pub async fn workspace_list(&self) -> Result<Vec<WorkspaceEntry>, RuntimeError> {
        Ok(self.reap_inventory().await?.workspaces)
    }

    async fn inventory(&self) -> Result<crate::runtime::ReapInventory, RuntimeError> {
        let mut terminals = self.list(json!({})).await?;
        terminals.sort_by_key(Terminal::created_ms);
        let mut panes = std::collections::HashMap::new();
        for terminal in &terminals {
            if let Some(workspace) = terminal.label(WORKSPACE_LABEL) {
                panes
                    .entry(workspace.to_owned())
                    .or_insert_with(Vec::new)
                    .push(Self::pane_entry(terminal));
            }
        }
        let mut workspaces: Vec<&str> = Vec::new();
        for workspace in terminals
            .iter()
            .filter_map(|terminal| terminal.label(WORKSPACE_LABEL))
        {
            if !workspaces.contains(&workspace) {
                workspaces.push(workspace);
            }
        }
        let workspaces = workspaces
            .into_iter()
            .map(|workspace| WorkspaceEntry {
                workspace_id: workspace.to_string(),
                label: space_of(
                    terminals
                        .iter()
                        .filter(|terminal| terminal.label(WORKSPACE_LABEL) == Some(workspace)),
                ),
            })
            .collect();
        Ok(crate::runtime::ReapInventory { workspaces, panes })
    }

    pub async fn pane_list(&self, workspace_id: &str) -> Result<Vec<PaneEntry>, RuntimeError> {
        let terminals = self.list(json!({ WORKSPACE_LABEL: workspace_id })).await?;
        Ok(terminals.iter().map(Self::pane_entry).collect())
    }

    fn pane_entry(terminal: &Terminal) -> PaneEntry {
        PaneEntry {
            pane_id: terminal.address().to_string(),
            tab_id: terminal.address().to_string(),
            agent: terminal
                .label(KIND_LABEL)
                .filter(|_| terminal.running())
                .map(str::to_string),
        }
    }
    pub async fn pane_close(&self, pane_id: &str) -> Result<(), RuntimeError> {
        self.close(pane_id).await
    }

    pub async fn tab_close(&self, tab_id: &str) -> Result<(), RuntimeError> {
        self.close(tab_id).await
    }

    pub async fn tab_rename(&self, tab_id: &str, label: &str) -> Result<(), RuntimeError> {
        self.label(tab_id, json!({ TAB_LABEL: label })).await
    }

    async fn require_shell(&self, pane_id: &str) -> Result<(), RuntimeError> {
        if self.sampled_pane(pane_id).await?.shell_in_front() {
            return Ok(());
        }
        Err(failure(
            runtime_code::PANE_BUSY,
            format!("agent target pane {pane_id} is not an available shell"),
        ))
    }

    async fn type_line(&self, pane_id: &str, line: &str) -> Result<(), RuntimeError> {
        self.call(
            "terminal.send",
            json!({"terminal": pane_id, "text": line, "force": true}),
            DEFAULT_DEADLINE_MS,
        )
        .await
        .map(|_| ())
        .map_err(|error| {
            if error.code == "hc_unavailable" {
                failure(
                    runtime_code::PANE_BUSY,
                    format!(
                        "agent target pane {pane_id} is still printing: {}",
                        error.message
                    ),
                )
            } else {
                error
            }
        })
    }

    pub async fn pane_run(&self, pane_id: &str, line: &str) -> Result<(), RuntimeError> {
        self.require_shell(pane_id).await?;
        self.type_line(pane_id, line).await
    }

    pub async fn agent_start(&self, start: AgentStart<'_>) -> Result<AgentInfo, RuntimeError> {
        let timeout = start.timeout_ms.unwrap_or(DEFAULT_START_TIMEOUT_MS);
        self.require_shell(start.pane_id).await?;
        self.label(
            start.pane_id,
            json!({ AGENT_LABEL: start.name, KIND_LABEL: start.kind, PID_LABEL: "" }),
        )
        .await?;
        let command_line = std::iter::once(start.kind)
            .chain(start.args.iter().map(String::as_str))
            .map(shell_quote)
            .collect::<Vec<_>>()
            .join(" ");
        let typed_at = now_ms();
        self.type_line(start.pane_id, &command_line).await?;
        let deadline = now_ms() + timeout as i64;
        let mut left_shell = false;
        let mut back_since: Option<i64> = None;
        loop {
            let pane = self.live_pane(start.pane_id).await?;
            let reported = pane.status_changed_ms().is_some_and(|at| at >= typed_at);
            let shell = pane.shell_in_front();
            if reported && !shell {
                if pane.status() == AgentStatus::Blocked {
                    return Err(failure(
                        runtime_code::AGENT_NOT_READY,
                        format!("agent {} is blocked", start.name),
                    ));
                }
                if let Some((pid, _)) = pane.foreground() {
                    self.label(start.pane_id, json!({ PID_LABEL: pid.to_string() }))
                        .await?;
                    return Ok(pane.agent());
                }
            }
            if shell && left_shell {
                let since = *back_since.get_or_insert_with(now_ms);
                if now_ms() - since >= START_EXITED_SETTLE_MS {
                    return Err(failure(
                        runtime_code::AGENT_EXITED,
                        format!(
                            "agent {} exited before it reported its status (OSC 7501)",
                            start.name
                        ),
                    ));
                }
            } else if !shell && pane.foreground().is_some() {
                left_shell = true;
                back_since = None;
            }
            if now_ms() >= deadline {
                return Err(failure(
                    runtime_code::TIMEOUT,
                    format!(
                        "agent {} did not start: no status report (OSC 7501) within {timeout} ms",
                        start.name
                    ),
                ));
            }
            tokio::time::sleep(Duration::from_millis(START_POLL_MS)).await;
        }
    }

    pub async fn agent_get(&self, target: &str) -> Result<Option<AgentInfo>, RuntimeError> {
        match self.running_agent(target).await {
            Ok(found) => Ok(Some(found.agent())),
            Err(error) if error.code == runtime_code::AGENT_NOT_FOUND => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub async fn agent_prompt(
        &self,
        target: &str,
        prompt: &str,
        options: PromptOptions,
    ) -> Result<AgentStatus, RuntimeError> {
        let blocked = || {
            failure(
                runtime_code::AGENT_BLOCKED,
                format!("agent {target} is blocked"),
            )
        };
        let found = self.running_agent(target).await?;
        if found.status() == AgentStatus::Blocked {
            return Err(blocked());
        }
        let mut params = json!({"terminal": found.address(), "text": prompt});
        if options.wait {
            params["wait"] = json!(true);
            params["timeout"] = json!(options.timeout_ms as f64 / 1000.0);
        }
        let result = self
            .call(
                "terminal.send",
                params,
                options.timeout_ms + DEADLINE_MARGIN_MS,
            )
            .await
            .map_err(|error| {
                if error.code == "hc_blocked" {
                    blocked()
                } else {
                    renamed_not_found(runtime_code::AGENT_NOT_FOUND, error)
                }
            })?;
        if !options.wait {
            return Ok(status_word(result.get("status").and_then(Value::as_str)));
        }
        let wait = result.get("wait").and_then(Value::as_object);
        match wait
            .and_then(|wait| wait.get("reason"))
            .and_then(Value::as_str)
        {
            Some("not_started") => Err(failure(
                runtime_code::PROMPT_STALLED,
                format!("agent {target} never showed working"),
            )),
            Some("timeout") => Err(failure(
                runtime_code::TIMEOUT,
                format!("agent {target} did not settle"),
            )),
            _ => match wait
                .and_then(|wait| wait.get("status"))
                .and_then(Value::as_str)
            {
                Some(word) => Ok(status_word(Some(word))),
                None => Err(agent_not_found(target)),
            },
        }
    }

    /// Its length is the turn of the agent, so health does not count it.
    pub async fn agent_rest(&self, pane_id: &str, timeout_ms: u64) -> Result<bool, RuntimeError> {
        let params = json!({
            "terminal": pane_id,
            "timeout": timeout_ms as f64 / 1000.0,
        });
        let deadline_ms = timeout_ms + DEADLINE_MARGIN_MS;
        let waited = self
            .call_alone(None, "terminal.wait", params, deadline_ms)
            .await
            .map_err(|error| renamed_not_found(runtime_code::AGENT_NOT_FOUND, error))?;
        Ok(waited["ended"] == true)
    }

    pub async fn agent_read(
        &self,
        target: &str,
        options: ReadOptions,
    ) -> Result<String, RuntimeError> {
        let history_above_screen = match options.source {
            ReadSource::Visible => 0,
            ReadSource::Recent | ReadSource::RecentUnwrapped => options.lines,
        };
        let found = self
            .find(target)
            .await?
            .ok_or_else(|| agent_not_found(target))?;
        let result = self
            .call(
                "terminal.read",
                json!({"terminal": found.address(), "lines": history_above_screen}),
                DEFAULT_DEADLINE_MS,
            )
            .await
            .map_err(|error| renamed_not_found(runtime_code::AGENT_NOT_FOUND, error))?;
        let text = result.get("text").and_then(Value::as_str).unwrap_or("");
        let rows: Vec<&str> = text.trim_end_matches('\n').split('\n').collect();
        let kept = (options.lines as usize).min(rows.len());
        Ok(rows[rows.len() - kept..].join("\n"))
    }

    pub async fn agent_send_keys(&self, target: &str, keys: &[String]) -> Result<(), RuntimeError> {
        let found = self.running_agent(target).await?;
        self.call(
            "terminal.keys",
            json!({"terminal": found.address(), "keys": keys}),
            DEFAULT_DEADLINE_MS,
        )
        .await
        .map(|_| ())
    }

    pub async fn pane_process_info(&self, pane_id: &str) -> Result<PaneProcesses, RuntimeError> {
        let pane = self.sampled_pane(pane_id).await?;
        let foreground = pane.foreground();
        Ok(PaneProcesses {
            shell_pid: pane.pid(),
            foreground_process_group_id: foreground.map(|(pid, _)| pid),
            processes: foreground
                .map(|(pid, name)| PaneProcess {
                    pid,
                    name: name.to_string(),
                })
                .into_iter()
                .collect(),
        })
    }

    pub async fn notification_show(
        &self,
        title: &str,
        body: &str,
        sound: Sound,
    ) -> Result<(), RuntimeError> {
        self.notification_show_with_heading(title, body, sound, None, None)
            .await
    }

    async fn notification_show_with_heading(
        &self,
        title: &str,
        body: &str,
        sound: Sound,
        heading: Option<(&str, &str)>,
        link: Option<&str>,
    ) -> Result<(), RuntimeError> {
        let missing = cfg!(target_os = "linux")
            .then(|| Sender::NotifySend(self.options.notifier.clone().into()));
        if let Some(sender) = self.native_notifier.as_ref().or(missing.as_ref()) {
            let (headline, subtitle) =
                heading.unwrap_or((title.strip_prefix("fleet: ").unwrap_or(title), ""));
            if crate::platform::notify::show(
                sender,
                headline,
                subtitle,
                body,
                sound,
                link,
                self.options.health.clone(),
            )
            .await?
            {
                return Ok(());
            }
        }
        let sound_name = match sound {
            Sound::Request => "Glass",
            Sound::Done => "Hero",
        };
        let args: Vec<String> = [
            "-e",
            "on run argv",
            "-e",
            "display notification (item 2 of argv) with title (item 1 of argv) sound name (item 3 of argv)",
            "-e",
            "end run",
            "--",
            title,
            body,
            sound_name,
        ]
        .iter()
        .map(|arg| (*arg).to_string())
        .collect();
        self.program(&self.options.notifier, &args, None, DEFAULT_DEADLINE_MS)
            .await
            .map(|_| ())
    }

    pub async fn agent_focus(&self, target: &str) -> Result<(), RuntimeError> {
        let Some(app) = &self.options.app else {
            return Err(failure(
                "focus_unavailable",
                "focus needs the herdr app: set [binaries] herdr-app in fleet.toml",
            ));
        };
        let found = self
            .find(target)
            .await?
            .ok_or_else(|| agent_not_found(target))?;
        let args = vec![
            "do".to_string(),
            "agent.focus".to_string(),
            json!({"terminal": found.address()}).to_string(),
        ];
        let span = self
            .options
            .health
            .as_ref()
            .map(|health| health.host("agent.focus"));
        let result = self
            .program(app, &args, None, DEFAULT_DEADLINE_MS)
            .await
            .map(|_| ());
        if let Some(span) = span {
            span.finish(match &result {
                Ok(()) => crate::health::Outcome::Ok,
                Err(error) if error.code == runtime_code::TIMEOUT => {
                    crate::health::Outcome::Timeout
                }
                Err(_) => crate::health::Outcome::Failed,
            });
        }
        result
    }

    pub async fn pane_report_metadata(
        &self,
        pane_id: &str,
        report: MetadataReport<'_>,
    ) -> Result<(), RuntimeError> {
        let mut labels = Json::new();
        labels.insert(
            DISPLAY_LABEL.to_string(),
            Value::String(report.display_agent.to_string()),
        );
        for (token, value) in report.tokens {
            let key = format!("fleet.{}", token.strip_prefix("fleet_").unwrap_or(token));
            labels.insert(key, Value::String(value.clone()));
        }
        self.label(pane_id, Value::Object(labels)).await
    }
}

impl PaneRuntime for Hc {
    fn name(&self) -> &'static str {
        "hc"
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            focus: self.options.app.is_some(),
            notify: true,
            metadata: true,
            identity: Identity::Reported,
        }
    }

    fn shutdown(&self) -> LocalFuture<'_, ()> {
        Box::pin(Hc::shutdown(self))
    }

    fn observe_panes(&self) -> LocalFuture<'_, Result<Option<Vec<PaneObservation>>, RuntimeError>> {
        Box::pin(async move { Hc::observe_panes(self).await.map(Some) })
    }

    fn metadata_generation(&self) -> Option<u64> {
        Some(Hc::metadata_generation(self))
    }

    fn observation_generation(&self) -> u64 {
        Hc::observation_generation(self)
    }

    fn invalidate_observations(&self) {
        Hc::invalidate_observations(self);
    }

    fn untested_version(&self, version: &str) -> Option<String> {
        Hc::untested_version(self, version)
    }

    fn version(&self) -> LocalFuture<'_, Result<String, RuntimeError>> {
        Box::pin(Hc::version(self))
    }

    fn server_running(&self) -> LocalFuture<'_, Result<bool, RuntimeError>> {
        Box::pin(Hc::server_running(self))
    }

    fn workspace_create<'a>(
        &'a self,
        cwd: &'a str,
        label: &'a str,
        env: &'a [(String, String)],
    ) -> LocalFuture<'a, Result<WorkspaceCreated, RuntimeError>> {
        Box::pin(Hc::workspace_create(self, cwd, label, env))
    }

    fn tab_create<'a>(
        &'a self,
        workspace_id: &'a str,
        cwd: &'a str,
        label: &'a str,
        env: &'a [(String, String)],
    ) -> LocalFuture<'a, Result<WorkspaceCreated, RuntimeError>> {
        Box::pin(Hc::tab_create(self, workspace_id, cwd, label, env))
    }

    fn workspace_close<'a>(
        &'a self,
        workspace_id: &'a str,
    ) -> LocalFuture<'a, Result<(), RuntimeError>> {
        Box::pin(Hc::workspace_close(self, workspace_id))
    }

    fn reap_inventory(
        &self,
    ) -> LocalFuture<'_, Result<crate::runtime::ReapInventory, RuntimeError>> {
        Box::pin(self.inventory())
    }

    fn workspace_list(&self) -> LocalFuture<'_, Result<Vec<WorkspaceEntry>, RuntimeError>> {
        Box::pin(Hc::workspace_list(self))
    }

    fn pane_list<'a>(
        &'a self,
        workspace_id: &'a str,
    ) -> LocalFuture<'a, Result<Vec<PaneEntry>, RuntimeError>> {
        Box::pin(Hc::pane_list(self, workspace_id))
    }

    fn pane_close<'a>(&'a self, pane_id: &'a str) -> LocalFuture<'a, Result<(), RuntimeError>> {
        Box::pin(Hc::pane_close(self, pane_id))
    }

    fn tab_close<'a>(&'a self, tab_id: &'a str) -> LocalFuture<'a, Result<(), RuntimeError>> {
        Box::pin(Hc::tab_close(self, tab_id))
    }

    fn tab_rename<'a>(
        &'a self,
        tab_id: &'a str,
        label: &'a str,
    ) -> LocalFuture<'a, Result<(), RuntimeError>> {
        Box::pin(Hc::tab_rename(self, tab_id, label))
    }

    fn pane_run<'a>(
        &'a self,
        pane_id: &'a str,
        line: &'a str,
    ) -> LocalFuture<'a, Result<(), RuntimeError>> {
        Box::pin(Hc::pane_run(self, pane_id, line))
    }

    fn agent_start<'a>(
        &'a self,
        start: AgentStart<'a>,
    ) -> LocalFuture<'a, Result<AgentInfo, RuntimeError>> {
        Box::pin(Hc::agent_start(self, start))
    }

    fn agent_get<'a>(
        &'a self,
        target: &'a str,
    ) -> LocalFuture<'a, Result<Option<AgentInfo>, RuntimeError>> {
        Box::pin(Hc::agent_get(self, target))
    }

    fn agent_prompt<'a>(
        &'a self,
        target: &'a str,
        prompt: &'a str,
        options: PromptOptions,
    ) -> LocalFuture<'a, Result<AgentStatus, RuntimeError>> {
        Box::pin(Hc::agent_prompt(self, target, prompt, options))
    }

    fn agent_rest<'a>(
        &'a self,
        pane_id: &'a str,
        timeout_ms: u64,
    ) -> LocalFuture<'a, Result<bool, RuntimeError>> {
        Box::pin(Hc::agent_rest(self, pane_id, timeout_ms))
    }

    fn agent_read<'a>(
        &'a self,
        target: &'a str,
        options: ReadOptions,
    ) -> LocalFuture<'a, Result<String, RuntimeError>> {
        Box::pin(Hc::agent_read(self, target, options))
    }

    fn agent_send_keys<'a>(
        &'a self,
        target: &'a str,
        keys: &'a [String],
    ) -> LocalFuture<'a, Result<(), RuntimeError>> {
        Box::pin(Hc::agent_send_keys(self, target, keys))
    }

    fn pane_process_info<'a>(
        &'a self,
        pane_id: &'a str,
    ) -> LocalFuture<'a, Result<PaneProcesses, RuntimeError>> {
        Box::pin(Hc::pane_process_info(self, pane_id))
    }

    fn notification_show<'a>(
        &'a self,
        title: &'a str,
        body: &'a str,
        sound: Sound,
    ) -> LocalFuture<'a, Result<(), RuntimeError>> {
        Box::pin(Hc::notification_show(self, title, body, sound))
    }

    fn notification_show_with_heading<'a>(
        &'a self,
        title: &'a str,
        body: &'a str,
        sound: Sound,
        heading: Option<(&'a str, &'a str)>,
        link: Option<&'a str>,
    ) -> LocalFuture<'a, Result<(), RuntimeError>> {
        Box::pin(Hc::notification_show_with_heading(
            self, title, body, sound, heading, link,
        ))
    }

    fn agent_focus<'a>(&'a self, target: &'a str) -> LocalFuture<'a, Result<(), RuntimeError>> {
        Box::pin(Hc::agent_focus(self, target))
    }

    fn pane_report_metadata<'a>(
        &'a self,
        pane_id: &'a str,
        report: MetadataReport<'a>,
    ) -> LocalFuture<'a, Result<(), RuntimeError>> {
        Box::pin(Hc::pane_report_metadata(self, pane_id, report))
    }
}

fn decode_reply(method: &str, mut reply: Value) -> Result<Value, RuntimeError> {
    if let Some(result) = reply
        .as_object_mut()
        .and_then(|object| object.remove("result"))
    {
        return Ok(result);
    }
    let error = reply.get("error").and_then(Value::as_object);
    let kind = error
        .and_then(|error| error.get("data"))
        .and_then(|data| data.get("kind"))
        .and_then(Value::as_str)
        .unwrap_or("failed");
    let message = error
        .and_then(|error| error.get("message"))
        .and_then(Value::as_str)
        .unwrap_or("failed");
    Err(failure(
        &format!("hc_{kind}"),
        format!("hc {method}: {message}"),
    ))
}

/// Admission includes queued writes and in-flight replies. Transport buffers are
/// bounded separately; a dropped caller only removes its own pending reply.
const MAX_PENDING_REQUESTS: usize = 64;
const PIPE_CHUNK_BYTES: usize = 8192;

type RpcReply = Result<Value, RuntimeError>;
type SpawnObserver = Arc<dyn Fn(bool, Duration) + Send + Sync>;

#[derive(Debug)]
struct PendingRequest {
    method: String,
    deadline: Instant,
    deadline_ms: u64,
    reply: oneshot::Sender<RpcReply>,
}

#[derive(Debug, Default)]
struct ConnectionState {
    next_id: u64,
    pending: BTreeMap<u64, PendingRequest>,
    reset: bool,
    retiring: bool,
    stopped: bool,
}

#[derive(Debug, Default)]
struct SharedConnection {
    generation: AtomicU64,
    state: Mutex<ConnectionState>,
    changed: Notify,
    ready: Notify,
}

#[derive(Debug)]
struct WireRequest {
    id: u64,
    line: Vec<u8>,
}

#[derive(Debug)]
struct HcConnection {
    shared: Arc<SharedConnection>,
    slots: Arc<Semaphore>,
    requests: mpsc::Sender<WireRequest>,
    finished: watch::Receiver<bool>,
    serial_writes: bool,
}

struct RequestWaiter {
    id: u64,
    shared: Arc<SharedConnection>,
    _slot: OwnedSemaphorePermit,
    retire_on_drop: bool,
}

impl Drop for RequestWaiter {
    fn drop(&mut self) {
        let mut state = self.shared.state.lock().unwrap();
        if state.pending.remove(&self.id).is_some() && self.retire_on_drop {
            state.reset = true;
        }
        drop(state);
        self.shared.changed.notify_one();
    }
}

fn read_timeout(shown: &str, deadline_ms: u64) -> RuntimeError {
    failure(
        runtime_code::TIMEOUT,
        format!("{shown} did not answer within {deadline_ms} ms"),
    )
}

fn stopped_connection() -> RuntimeError {
    failure("hc_failed", "hc connect: connection closed")
}

impl HcConnection {
    fn start(
        binary: String,
        env: Option<Vec<(String, String)>>,
        observer: Option<SpawnObserver>,
        generation: Arc<AtomicU64>,
        serial_writes: bool,
    ) -> Self {
        let shared = Arc::new(SharedConnection::default());
        // hc executes a stream's mutations serially. Keep queued writes off the pipe
        // so one failed generation cannot fail an unsubmitted mutation.
        let capacity = if serial_writes {
            1
        } else {
            MAX_PENDING_REQUESTS
        };
        let (requests, receiver) = mpsc::channel(capacity);
        let owned_shared = Arc::clone(&shared);
        let (finish, finished) = watch::channel(false);
        tokio::spawn(async move {
            connection_supervisor(binary, env, owned_shared, receiver, observer, generation).await;
            finish.send_replace(true);
        });
        Self {
            shared,
            slots: Arc::new(Semaphore::new(capacity)),
            requests,
            finished,
            serial_writes,
        }
    }

    #[cfg(test)]
    async fn call(&self, method: &str, params: Value, deadline_ms: u64, shown: &str) -> RpcReply {
        let deadline = Instant::now() + Duration::from_millis(deadline_ms);
        self.call_until(deadline, method, params, deadline_ms, shown)
            .await
    }

    async fn call_until(
        &self,
        deadline: Instant,
        method: &str,
        params: Value,
        deadline_ms: u64,
        shown: &str,
    ) -> RpcReply {
        let slot = tokio::time::timeout_at(deadline, Arc::clone(&self.slots).acquire_owned())
            .await
            .map_err(|_| read_timeout(shown, deadline_ms))?
            .map_err(|_| stopped_connection())?;
        let (reply, receive) = oneshot::channel();
        // Keep the lock's scope wholly synchronous; all waiters wake after
        // the failed generation has actually been reaped.
        let mut reply = Some(reply);
        let id = loop {
            let ready = self.shared.ready.notified();
            tokio::pin!(ready);
            ready.as_mut().enable();
            let id = {
                let mut state = self.shared.state.lock().unwrap();
                if state.stopped {
                    return Err(stopped_connection());
                }
                if state.reset || state.retiring {
                    None
                } else {
                    state.next_id = state
                        .next_id
                        .checked_add(1)
                        .ok_or_else(|| failure("hc_failed", "hc connect: request ids exhausted"))?;
                    let id = state.next_id;
                    state.pending.insert(
                        id,
                        PendingRequest {
                            method: method.to_string(),
                            deadline,
                            deadline_ms,
                            reply: reply.take().expect("register once"),
                        },
                    );
                    Some(id)
                }
            };
            if let Some(id) = id {
                break id;
            }
            tokio::time::timeout_at(deadline, ready)
                .await
                .map_err(|_| read_timeout(shown, deadline_ms))?;
        };
        let mut waiter = RequestWaiter {
            id,
            shared: Arc::clone(&self.shared),
            _slot: slot,
            retire_on_drop: false,
        };
        let mut line = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
            .to_string()
            .into_bytes();
        line.push(b'\n');
        if line.len() > MAX_BUFFER_BYTES {
            return Err(failure(
                "hc_failed",
                format!("{shown}: output is too large"),
            ));
        }
        self.shared.changed.notify_one();
        let operation = async {
            self.requests
                .send(WireRequest { id, line })
                .await
                .map_err(|_| stopped_connection())?;
            // If the caller leaves before its mutation is answered, retire
            // the pipe rather than admitting a new write behind an uncertain one.
            waiter.retire_on_drop = self.serial_writes;
            receive.await.unwrap_or_else(|_| Err(stopped_connection()))
        };
        match tokio::time::timeout_at(deadline, operation).await {
            Ok(reply) => reply,
            Err(_) => {
                // The timeout belongs to the connection, even if the caller's
                // timer wins the race with the supervisor's deadline timer.
                let mut state = self.shared.state.lock().unwrap();
                if state.pending.contains_key(&id) {
                    state.reset = true;
                }
                drop(state);
                self.shared.changed.notify_one();
                Err(read_timeout(shown, deadline_ms))
            }
        }
    }

    /// Whether this stream is being taken down with a request it never answered.
    fn replacing(&self) -> bool {
        let state = self.shared.state.lock().unwrap();
        state.reset || state.retiring
    }

    fn stop(&self) {
        self.slots.close();
        self.shared.state.lock().unwrap().stopped = true;
        self.shared.changed.notify_one();
        self.shared.ready.notify_waiters();
    }
}

impl Drop for HcConnection {
    fn drop(&mut self) {
        // The supervisor remains alive to kill/wait. Orderly daemon shutdown
        // additionally awaits its handle before the runtime is torn down.
        self.stop();
    }
}

fn fail_requests(shared: &SharedConnection, error: impl Fn(&PendingRequest) -> RuntimeError) {
    let pending = {
        let mut state = shared.state.lock().unwrap();
        state.reset = false;
        state.retiring = true;
        std::mem::take(&mut state.pending)
    };
    for (_, request) in pending {
        let error = error(&request);
        let _ = request.reply.send(Err(error));
    }
}

async fn next_read_deadline(deadline: Option<Instant>) {
    match deadline {
        Some(deadline) => tokio::time::sleep_until(deadline).await,
        None => std::future::pending().await,
    }
}

fn no_read_reply(shared: &SharedConnection) -> RuntimeError {
    let state = shared.state.lock().unwrap();
    let method = state
        .pending
        .values()
        .next()
        .map_or("connect", |r| &r.method);
    failure("hc_failed", format!("hc {method}: no reply"))
}

fn accept_stdout(
    bytes: &[u8],
    frame: &mut Vec<u8>,
    unanswered_bytes: &mut usize,
    shared: &SharedConnection,
    shown: &str,
) -> Result<(), RuntimeError> {
    for byte in bytes {
        *unanswered_bytes = unanswered_bytes.saturating_add(1);
        if *unanswered_bytes > MAX_BUFFER_BYTES || frame.len() == MAX_BUFFER_BYTES {
            return Err(failure(
                "hc_failed",
                format!("{shown}: output is too large"),
            ));
        }
        frame.push(*byte);
        if *byte != b'\n' {
            continue;
        }
        if frame.iter().all(u8::is_ascii_whitespace) {
            frame.clear();
            continue;
        }
        let reply = serde_json::from_slice::<Value>(frame);
        frame.clear();
        let reply = reply.map_err(|_| no_read_reply(shared))?;
        let id = reply
            .get("id")
            .and_then(Value::as_u64)
            .ok_or_else(|| no_read_reply(shared))?;
        if reply.get("jsonrpc").and_then(Value::as_str) != Some("2.0")
            || (reply.get("result").is_some() == reply.get("error").is_some())
            || reply.get("error").is_some_and(|error| !error.is_object())
        {
            return Err(no_read_reply(shared));
        }
        let method = {
            let state = shared.state.lock().unwrap();
            if id > state.next_id {
                drop(state);
                return Err(no_read_reply(shared));
            }
            state.pending.get(&id).map(|r| r.method.clone())
        };
        if let Some(method) = method {
            let result = decode_reply(&method, reply);
            let mut state = shared.state.lock().unwrap();
            // Parsing/decoding is part of the same absolute deadline. Leave
            // waiters registered if it expired, so the generation fails all.
            if state.pending.values().any(|r| r.deadline <= Instant::now()) {
                return Err(failure(runtime_code::TIMEOUT, ""));
            }
            if let Some(pending) = state.pending.remove(&id) {
                let _ = pending.reply.send(result);
                *unanswered_bytes = 0;
            }
        }
        // A cancelled/already answered id is discarded after a full frame.
    }
    Ok(())
}

fn with_read_stderr(mut error: RuntimeError, stderr: &[u8]) -> RuntimeError {
    let stderr = tail(&String::from_utf8_lossy(stderr));
    if !stderr.is_empty() {
        error.message.push_str(": ");
        error.message.push_str(&stderr);
    }
    error
}

fn read_exit_error(
    shown: &str,
    status: std::io::Result<std::process::ExitStatus>,
    stderr: &[u8],
) -> RuntimeError {
    let how = match status {
        Ok(status) => {
            use std::os::unix::process::ExitStatusExt;
            status
                .code()
                .map(|code| format!("exited with code {code}"))
                .unwrap_or_else(|| {
                    status
                        .signal()
                        .map(crate::errno::signal_name)
                        .unwrap_or_default()
                })
        }
        Err(error) => error.to_string(),
    };
    with_read_stderr(failure("hc_failed", format!("{shown} {how}")), stderr)
}

/// One owner for each generation's child, pipes and partial frames. No pipe
/// operation is ever polled from a requesting future, so cancellation cannot
/// drop a partial frame or interrupt another request's stdin write.
async fn connection_supervisor(
    binary: String,
    env: Option<Vec<(String, String)>>,
    shared: Arc<SharedConnection>,
    mut requests: mpsc::Receiver<WireRequest>,
    observer: Option<SpawnObserver>,
    generation: Arc<AtomicU64>,
) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let shown = command_line(&binary, &["connect".to_string()]);
    loop {
        let (stopped, reset) = {
            let state = shared.state.lock().unwrap();
            (state.stopped, state.reset)
        };
        if stopped {
            break;
        }
        if reset {
            // A caller can expire before this lazy supervisor ever spawns.
            // Retire that empty generation too, then reopen admission.
            shared.generation.fetch_add(1, Ordering::AcqRel);
            generation.fetch_add(1, Ordering::AcqRel);
            fail_requests(&shared, |request| read_timeout(&shown, request.deadline_ms));
            shared.state.lock().unwrap().retiring = false;
            shared.ready.notify_waiters();
            continue;
        }
        let request = tokio::select! {
            request = requests.recv() => match request { Some(request) => request, None => break },
            () = shared.changed.notified() => continue,
        };
        if !shared
            .state
            .lock()
            .unwrap()
            .pending
            .contains_key(&request.id)
        {
            continue;
        }
        let mut command = Command::new(&binary);
        command
            .arg("connect")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        if let Some(env) = &env {
            command
                .env_clear()
                .envs(env.iter().map(|(key, value)| (key, value)));
        }
        for name in super::NOT_INHERITED {
            command.env_remove(name);
        }
        let started = std::time::Instant::now();
        let spawned = crate::exec::spawn(&mut command).await;
        // Optional primitive-only hook for S4's injected spawn sink. Exactly
        // one observation per actual spawn attempt, including creation errors.
        if let Some(observer) = &observer {
            observer(spawned.is_ok(), started.elapsed());
        }
        let mut child = match spawned {
            Ok(child) => child,
            Err(error) => {
                let message = crate::errno::code_name(&error).map_or_else(
                    || error.to_string(),
                    |code| format!("spawn {binary} {code}"),
                );
                shared.generation.fetch_add(1, Ordering::AcqRel);
                generation.fetch_add(1, Ordering::AcqRel);
                fail_requests(&shared, |_| {
                    failure("hc_failed", format!("{shown}: {message}"))
                });
                shared.state.lock().unwrap().retiring = false;
                shared.ready.notify_waiters();
                continue;
            }
        };
        let mut stdin = child.stdin.take().expect("piped stdin");
        let mut stdout = child.stdout.take().expect("piped stdout");
        let mut stderr = child.stderr.take().expect("piped stderr");
        let mut writing = Some(request);
        let mut written = 0;
        let mut frame = Vec::new();
        let mut out = [0u8; PIPE_CHUNK_BYTES];
        let mut err = [0u8; PIPE_CHUNK_BYTES];
        let mut stderr_tail = Vec::new();
        let mut stdout_bytes = 0usize;
        let mut stderr_bytes = 0usize;
        let mut unanswered_bytes = 0usize;
        let mut stderr_open = true;
        let error = loop {
            let (stopped, reset, deadline) = {
                let state = shared.state.lock().unwrap();
                (
                    state.stopped,
                    state.reset,
                    state.pending.values().map(|r| r.deadline).min(),
                )
            };
            if stopped {
                break stopped_connection();
            }
            if reset || deadline.is_some_and(|at| at <= Instant::now()) {
                break failure(runtime_code::TIMEOUT, "");
            }
            // A wholly unstarted cancelled request need not reach the host.
            if written == 0
                && writing
                    .as_ref()
                    .is_some_and(|r| !shared.state.lock().unwrap().pending.contains_key(&r.id))
            {
                writing = None;
            }
            if stdout_bytes >= MAX_BUFFER_BYTES {
                // Keep every admitted reply eligible. Close admission and
                // recycle once those requests have settled.
                let mut state = shared.state.lock().unwrap();
                state.retiring = true;
                if state.pending.is_empty() && writing.is_none() {
                    break stopped_connection();
                }
            }
            tokio::select! {
                () = shared.changed.notified() => {},
                () = next_read_deadline(deadline) => { break failure(runtime_code::TIMEOUT, ""); },
                request = requests.recv(), if writing.is_none() => {
                    match request {
                        Some(request) if shared.state.lock().unwrap().pending.contains_key(&request.id) => { writing = Some(request); written = 0; },
                        Some(_) => {},
                        None => break stopped_connection(),
                    }
                },
                result = async { stdin.write(&writing.as_ref().unwrap().line[written..]).await }, if writing.is_some() => {
                    match result {
                        Ok(n) if n > 0 => {
                            written += n;
                            if written == writing.as_ref().unwrap().line.len() { writing = None; written = 0; }
                        },
                        _ => break failure("hc_failed", format!("{shown}: broken stdin")),
                    }
                },
                result = stdout.read(&mut out) => {
                    match result {
                        Ok(0) => break match child.try_wait() {
                            Ok(Some(status)) => read_exit_error(&shown, Ok(status), &stderr_tail),
                            Err(error) => read_exit_error(&shown, Err(error), &stderr_tail),
                            Ok(None) => with_read_stderr(no_read_reply(&shared), &stderr_tail),
                        },
                        Ok(n) => {
                            stdout_bytes = stdout_bytes.saturating_add(n);
                            if let Err(error) = accept_stdout(&out[..n], &mut frame, &mut unanswered_bytes, &shared, &shown) {
                                break error;
                            }
                        },
                        Err(error) => break failure("hc_failed", format!("{shown}: {error}")),
                    }
                },
                result = stderr.read(&mut err), if stderr_open => {
                    match result {
                        Ok(0) => stderr_open = false,
                        Ok(n) => {
                            stderr_bytes = stderr_bytes.saturating_add(n);
                            if stderr_bytes > MAX_BUFFER_BYTES { break failure("hc_failed", format!("{shown}: output is too large")); }
                            stderr_tail.extend_from_slice(&err[..n]);
                            if stderr_tail.len() > STDERR_TAIL_CHARS * 4 {
                                stderr_tail.drain(..stderr_tail.len() - STDERR_TAIL_CHARS * 4);
                            }
                        },
                        Err(_) => stderr_open = false,
                    }
                },
                status = child.wait() => {
                    break read_exit_error(&shown, status, &stderr_tail);
                },
            }
        };
        shared.generation.fetch_add(1, Ordering::AcqRel);
        generation.fetch_add(1, Ordering::AcqRel);
        fail_requests(&shared, |request| {
            if error.code != runtime_code::TIMEOUT {
                error.clone()
            } else if request.deadline <= Instant::now() {
                read_timeout(&shown, request.deadline_ms)
            } else {
                failure(
                    RESET,
                    format!(
                        "{shown}: connection reset before {} replied",
                        request.method
                    ),
                )
            }
        });
        // Close pipes before waiting: a child cannot keep a generation's fds
        // alive through a blocked reader. No reconnect starts until wait ends.
        drop((stdin, stdout, stderr));
        let _ = child.start_kill();
        let _ = child.wait().await;
        shared.state.lock().unwrap().retiring = false;
        shared.ready.notify_waiters();
    }
    fail_requests(&shared, |_| stopped_connection());
}

#[cfg(test)]
mod connection_tests {
    use super::*;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    #[tokio::test(flavor = "current_thread")]
    async fn spawn_failure_reports_one_observation() {
        let calls = Arc::new(AtomicUsize::new(0));
        let sink = Arc::clone(&calls);
        let observer: SpawnObserver = Arc::new(move |success, _elapsed| {
            assert!(!success);
            sink.fetch_add(1, Ordering::SeqCst);
        });
        let connection = HcConnection::start(
            "/missing/fleet-s6-hc".into(),
            None,
            Some(observer),
            Arc::default(),
            false,
        );
        let error = connection
            .call("server.status", json!({}), 1000, "hc connect")
            .await
            .unwrap_err();
        assert_eq!(error.code, "hc_failed");
        assert!(error.message.contains("ENOENT"));
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        connection.stop();
        let mut finished = connection.finished.clone();
        finished.wait_for(|done| *done).await.unwrap();
    }

    #[tokio::test(flavor = "current_thread")]
    async fn admission_deadline_and_cancellation_release_the_bounded_queue() {
        let shared = Arc::new(SharedConnection::default());
        let (requests, mut receiver) = mpsc::channel(MAX_PENDING_REQUESTS);
        let connection = HcConnection {
            shared,
            slots: Arc::new(Semaphore::new(MAX_PENDING_REQUESTS)),
            requests,
            finished: watch::channel(false).1,
            serial_writes: false,
        };
        // Occupy all but one slot without launching processes; an admitted
        // request consumes the last slot until its calling future is dropped.
        let occupied = Arc::clone(&connection.slots)
            .acquire_many_owned((MAX_PENDING_REQUESTS - 1) as u32)
            .await
            .unwrap();
        let mut first = Box::pin(connection.call("server.status", json!({}), 1000, "hc connect"));
        tokio::select! {
            _ = &mut first => panic!("no supervisor should answer"),
            request = receiver.recv() => assert!(request.is_some()),
        }
        let started = Instant::now();
        let error = connection
            .call("server.status", json!({}), 20, "hc connect")
            .await
            .unwrap_err();
        assert_eq!(error.message, "hc connect did not answer within 20 ms");
        assert!(started.elapsed() < Duration::from_millis(200));
        assert_eq!(connection.shared.state.lock().unwrap().pending.len(), 1);
        assert_eq!(
            connection.shared.state.lock().unwrap().next_id,
            1,
            "queue timeouts allocate no wire id"
        );
        drop(first);
        assert!(connection.shared.state.lock().unwrap().pending.is_empty());
        drop(occupied);
        assert_eq!(connection.slots.available_permits(), MAX_PENDING_REQUESTS);
    }
}

#[cfg(test)]
mod health_tests {
    use super::*;
    use crate::database::open_storage;
    use crate::health::Recorder;
    use std::os::unix::fs::PermissionsExt;
    use std::rc::Rc;

    #[tokio::test(flavor = "current_thread")]
    async fn short_writes_survive_a_read_timeout_and_never_replay_a_timed_out_write() {
        let dir = tempfile::tempdir().unwrap();
        let binary = dir.path().join("hc");
        let requests = dir.path().join("requests");
        let runs = dir.path().join("runs");
        let script = format!(
            r#"#!/bin/sh
printf 'spawn\n' >> '{runs}'
while read -r request; do
  printf '%s\n' "$request" >> '{requests}'
  id=${{request#*\"id\":}}
  id=${{id%%,*}}
  case "$request" in
    *'"title":"uncertain"'*|*'"title":"cancelled"'*|*'"method":"terminal.list"'*) exec sleep 10 ;;
  esac
  printf '{{"jsonrpc":"2.0","id":%s,"result":{{}}}}\n' "$id"
done
"#,
            runs = runs.display(),
            requests = requests.display(),
        );
        std::fs::write(&binary, script).unwrap();
        std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o755)).unwrap();
        let hc = create_hc(HcOptions {
            binary: binary.to_string_lossy().into_owned(),
            ..Default::default()
        });
        for value in ["one", "two"] {
            hc.call("terminal.label", json!({"title":value}), 5_000)
                .await
                .unwrap();
        }
        assert_eq!(std::fs::read_to_string(&runs).unwrap().lines().count(), 1);
        let generation = hc.metadata_generation();
        let wait_for_request = |needle| {
            let requests = &requests;
            async move {
                tokio::time::timeout(Duration::from_secs(1), async {
                    loop {
                        if std::fs::read_to_string(requests).unwrap().contains(needle) {
                            break;
                        }
                        tokio::time::sleep(Duration::from_millis(5)).await;
                    }
                })
                .await
                .expect("request reached its connection");
            }
        };
        let (timed_out, queued) = tokio::join!(
            hc.call("terminal.label", json!({"title":"uncertain"}), 500),
            async {
                wait_for_request("uncertain").await;
                hc.call("terminal.label", json!({"title":"after timeout"}), 5_000)
                    .await
            },
        );
        assert_eq!(timed_out.unwrap_err().code, "timeout");
        queued.expect("an unsubmitted write survives the previous timeout");
        assert!(hc.metadata_generation() > generation);

        let mut cancelled =
            Box::pin(hc.call("terminal.label", json!({"title":"cancelled"}), 5_000));
        tokio::select! {
            _ = &mut cancelled => panic!("cancelled request must wait for a reply"),
            () = wait_for_request("cancelled") => {}
        }
        drop(cancelled);
        hc.call(
            "terminal.label",
            json!({"title":"after cancellation"}),
            5_000,
        )
        .await
        .expect("a cancelled submitted write does not block the next one");

        let (read, write) = tokio::join!(hc.call("terminal.list", json!({}), 300), async {
            wait_for_request("terminal.list").await;
            hc.call("terminal.label", json!({"title":"read independent"}), 5_000)
                .await
        },);
        assert_eq!(read.unwrap_err().code, "timeout");
        write.expect("read timeout leaves writes available");
        let requests = std::fs::read_to_string(requests).unwrap();
        assert_eq!(requests.matches("uncertain").count(), 1);
        assert_eq!(requests.matches("cancelled").count(), 1);
        assert_eq!(requests.lines().count(), 8);
        hc.shutdown().await;
    }

    /// Answers every request at once, except on a terminal with a `<name>.held` file.
    struct HeldTerminals {
        dir: tempfile::TempDir,
        hc: Hc,
    }

    impl HeldTerminals {
        fn new(held: &[&str]) -> Self {
            let dir = tempfile::tempdir().unwrap();
            let binary = dir.path().join("hc");
            let script = format!(
                r#"#!/bin/sh
cd '{root}'
while read -r request; do
  id=${{request#*\"id\":}}
  id=${{id%%,*}}
  terminal=${{request#*\"terminal\":\"}}
  terminal=${{terminal%%\"*}}
  method=${{request#*\"method\":\"}}
  method=${{method%%\"*}}
  printf '%s %s %s\n' "$$" "$method" "$terminal" >> requests
  while [ -f "$terminal.held" ]; do sleep 0.01; done
  printf '{{"jsonrpc":"2.0","id":%s,"result":{{}}}}\n' "$id"
done
"#,
                root = dir.path().display(),
            );
            std::fs::write(&binary, script).unwrap();
            std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o755)).unwrap();
            std::fs::write(dir.path().join("requests"), "").unwrap();
            for terminal in held {
                std::fs::write(dir.path().join(format!("{terminal}.held")), "").unwrap();
            }
            let hc = create_hc(HcOptions {
                binary: binary.to_string_lossy().into_owned(),
                ..Default::default()
            });
            Self { dir, hc }
        }

        fn release(&self, terminal: &str) {
            std::fs::remove_file(self.dir.path().join(format!("{terminal}.held"))).unwrap();
        }

        /// The process that took each request, then its method and terminal.
        fn requests(&self) -> Vec<(String, String)> {
            std::fs::read_to_string(self.dir.path().join("requests"))
                .unwrap()
                .lines()
                .map(|line| line.split_once(' ').unwrap())
                .map(|(process, request)| (process.to_string(), request.to_string()))
                .collect()
        }

        async fn process_of(&self, request: &str) -> String {
            tokio::time::timeout(Duration::from_secs(5), async {
                loop {
                    let found = self
                        .requests()
                        .into_iter()
                        .find(|(_, seen)| seen == request);
                    if let Some((process, _)) = found {
                        break process;
                    }
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            })
            .await
            .unwrap_or_else(|_| panic!("{request} never reached hc: {:?}", self.requests()))
        }

        async fn write(&self, method: &str, terminal: &str) -> Result<Value, RuntimeError> {
            self.hc
                .call(method, json!({ "terminal": terminal }), 10_000)
                .await
        }
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_terminal_that_holds_a_send_delays_only_its_own_writes() {
        let rig = HeldTerminals::new(&["busy"]);
        let (send, keys, ()) = tokio::join!(
            rig.write("terminal.send", "busy"),
            async {
                rig.process_of("terminal.send busy").await;
                rig.write("terminal.keys", "busy").await
            },
            async {
                rig.process_of("terminal.send busy").await;
                for terminal in ["quiet", "other"] {
                    tokio::time::timeout(
                        Duration::from_secs(5),
                        rig.write("terminal.send", terminal),
                    )
                    .await
                    .unwrap_or_else(|_| panic!("{terminal} waited for the busy terminal"))
                    .unwrap();
                }
                let seen: Vec<_> = rig.requests().into_iter().map(|(_, seen)| seen).collect();
                assert_eq!(
                    seen,
                    [
                        "terminal.send busy",
                        "terminal.send quiet",
                        "terminal.send other"
                    ],
                    "the keys follow the send on their own terminal"
                );
                rig.release("busy");
            }
        );
        send.unwrap();
        keys.unwrap();
        assert_eq!(rig.requests()[3].1, "terminal.keys busy");
        rig.hc.shutdown().await;
    }

    #[tokio::test(flavor = "current_thread")]
    async fn writes_one_after_the_other_share_a_process() {
        let rig = HeldTerminals::new(&[]);
        for terminal in ["one", "two", "three"] {
            rig.write("terminal.send", terminal).await.unwrap();
        }
        let first = rig.process_of("terminal.send one").await;
        assert!(rig.requests().iter().all(|(process, _)| *process == first));
        rig.hc.shutdown().await;
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_write_never_overtakes_an_unanswered_one_to_its_terminal() {
        let rig = HeldTerminals::new(&["first", "left"]);
        let first = rig.write("terminal.send", "first");
        tokio::pin!(first);
        let mut left = Box::pin(rig.write("terminal.send", "left"));
        let (free, abandoned) = tokio::select! {
            biased;
            _ = &mut first => panic!("the first terminal is held"),
            _ = &mut left => panic!("the left terminal is held"),
            processes = async {
                (
                    rig.process_of("terminal.send first").await,
                    rig.process_of("terminal.send left").await,
                )
            } => processes,
        };
        assert_ne!(free, abandoned);
        rig.release("first");
        first.await.unwrap();
        drop(left);
        rig.release("left");
        rig.write("terminal.keys", "left").await.unwrap();
        let next = rig.process_of("terminal.keys left").await;
        assert_ne!(next, free, "the free process cannot know of the lost send");
        assert_ne!(next, abandoned, "a process with a lost answer is retired");
        rig.write("terminal.send", "first").await.unwrap();
        assert_eq!(
            rig.hc.writes.borrow().terminals.len(),
            1,
            "a settled terminal is forgotten"
        );
        rig.hc.shutdown().await;
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_read_timeout_does_not_fail_a_concurrent_read() {
        let dir = tempfile::tempdir().unwrap();
        let binary = dir.path().join("hc");
        let requests = dir.path().join("requests");
        let runs = dir.path().join("runs");
        let script = format!(
            r#"#!/bin/sh
printf 'spawn\n' >> '{runs}'
while read -r request; do
  printf '%s\n' "$request" >> '{requests}'
  id=${{request#*\"id\":}}
  id=${{id%%,*}}
  case "$request" in
    *'"terminal":"stall"'*) exec sleep 10 ;;
  esac
  printf '{{"jsonrpc":"2.0","id":%s,"result":{{}}}}\n' "$id"
done
"#,
            runs = runs.display(),
            requests = requests.display(),
        );
        std::fs::write(&binary, script).unwrap();
        std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o755)).unwrap();
        let hc = create_hc(HcOptions {
            binary: binary.to_string_lossy().into_owned(),
            ..Default::default()
        });
        // Measure the RPC timeout from a connected fake peer, independently
        // of how long the host needs to launch the test script.
        hc.call("terminal.get", json!({"terminal":"first"}), 5_000)
            .await
            .expect("connected");
        tokio::time::pause();
        let (stalled, concurrent) = tokio::join!(
            hc.call("terminal.get", json!({"terminal":"stall"}), 300),
            async {
                let log = requests.clone();
                tokio::task::spawn_blocking(move || {
                    let until = std::time::Instant::now() + Duration::from_secs(10);
                    while !std::fs::read_to_string(&log).is_ok_and(|text| text.contains("stall")) {
                        assert!(
                            std::time::Instant::now() < until,
                            "request reached its connection"
                        );
                        std::thread::sleep(Duration::from_millis(5));
                    }
                })
                .await
                .unwrap();
                tokio::time::resume();
                hc.call("terminal.get", json!({"terminal":"other"}), 5_000)
                    .await
            },
        );
        assert_eq!(stalled.unwrap_err().code, "timeout");
        concurrent.expect("a read reset by another read's timeout is sent again");
        let requests = std::fs::read_to_string(&requests).unwrap();
        assert_eq!(requests.matches("stall").count(), 1);
        assert_eq!(std::fs::read_to_string(&runs).unwrap().lines().count(), 2);
        hc.shutdown().await;
    }

    #[tokio::test(flavor = "current_thread")]
    async fn three_host_calls_keep_timeout_separate_from_failure() {
        let dir = tempfile::tempdir().unwrap();
        let binary = dir.path().join("hc-test");
        let recorder = Recorder::new(Rc::new(|_| {}), Rc::new(|| 0));
        let storage = open_storage(dir.path().join("health.sqlite")).unwrap();
        storage.set_health_recorder(recorder.clone()).unwrap();
        std::fs::write(
            &binary,
            format!("#!/bin/sh\nwhile read -r request; do\n[ ! -f '{}' ] || exec sleep 10\nid=$(printf '%s' \"$request\" | /usr/bin/sed -E 's/.*\"id\":([0-9]+).*/\\1/')\nprintf '{{\"jsonrpc\":\"2.0\",\"id\":%s,\"result\":[]}}\\n' \"$id\"\ndone\n", dir.path().join("mute").display()),
        )
        .unwrap();
        std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o755)).unwrap();
        let hc = create_hc(HcOptions {
            binary: binary.to_string_lossy().into_owned(),
            health: Some(recorder),
            ..Default::default()
        });
        for _ in 0..2 {
            hc.call("terminal.list", json!({}), 5_000).await.unwrap();
        }
        std::fs::write(dir.path().join("mute"), "").unwrap();
        assert_eq!(
            hc.call("terminal.list", json!({}), 25)
                .await
                .unwrap_err()
                .code,
            "timeout"
        );
        hc.shutdown().await;
        let m = storage
            .metrics("1970-01-01T00:00:00.000Z", "1970-01-01T00:00:00.001Z")
            .unwrap()
            .0;
        let c = &m["health"]["host"]["terminal.list"];
        assert_eq!(c["calls"], 3);
        assert_eq!(c["ok"], 2);
        assert_eq!(c["timeouts"], 1);
        assert_eq!(c["failed"], 0);
    }
}

#[cfg(test)]
mod prestart_timeout_regression {
    use super::*;
    use std::future::{Future, poll_fn};
    use std::sync::atomic::AtomicUsize;
    use std::task::Poll;

    fn delayed_connection() -> (HcConnection, mpsc::Receiver<WireRequest>) {
        let shared = Arc::new(SharedConnection::default());
        let (requests, receiver) = mpsc::channel(MAX_PENDING_REQUESTS);
        (
            HcConnection {
                shared,
                slots: Arc::new(Semaphore::new(MAX_PENDING_REQUESTS)),
                requests,
                finished: watch::channel(false).1,
                serial_writes: false,
            },
            receiver,
        )
    }

    fn start_supervisor(
        connection: &HcConnection,
        receiver: mpsc::Receiver<WireRequest>,
        calls: Arc<AtomicUsize>,
    ) -> tokio::task::JoinHandle<()> {
        let observer: SpawnObserver = Arc::new(move |success, _| {
            assert!(!success);
            calls.fetch_add(1, Ordering::SeqCst);
        });
        tokio::spawn(connection_supervisor(
            "/missing/fleet-s6-prestart".into(),
            None,
            Arc::clone(&connection.shared),
            receiver,
            Some(observer),
            Arc::default(),
        ))
    }

    #[tokio::test(flavor = "current_thread")]
    async fn timed_out_request_before_first_supervisor_poll_allows_the_next_read() {
        let (connection, receiver) = delayed_connection();
        // No supervisor runs until this queued request's deadline has expired.
        let first = connection
            .call("server.status", json!({}), 2, "hc connect")
            .await
            .unwrap_err();
        assert_eq!(first.code, "timeout");
        assert!(connection.shared.state.lock().unwrap().reset);
        let calls = Arc::new(AtomicUsize::new(0));
        let worker = start_supervisor(&connection, receiver, Arc::clone(&calls));
        // ENOENT, rather than elapsed time, proves fresh admission/spawn.
        // Use the normal generous deadline so native load is not the assertion.
        let next = connection
            .call(
                "server.status",
                json!({}),
                DEFAULT_DEADLINE_MS,
                "hc connect",
            )
            .await
            .unwrap_err();
        connection.stop();
        worker.await.unwrap();
        assert_eq!(
            next.code, "hc_failed",
            "next read must reach a new spawn: {next:?}"
        );
        assert!(next.message.contains("ENOENT"));
        assert_eq!(
            calls.load(Ordering::SeqCst),
            1,
            "never spawn the expired wire request"
        );
        assert_eq!(connection.shared.state.lock().unwrap().next_id, 2);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn cancelled_request_before_first_supervisor_poll_does_not_spawn_or_block_its_neighbor() {
        let (connection, receiver) = delayed_connection();
        let mut cancelled = Box::pin(connection.call(
            "server.status",
            json!({}),
            DEFAULT_DEADLINE_MS,
            "hc connect",
        ));
        poll_fn(|context| {
            assert!(cancelled.as_mut().poll(context).is_pending());
            Poll::Ready(())
        })
        .await;
        assert_eq!(connection.shared.state.lock().unwrap().pending.len(), 1);
        drop(cancelled);
        assert!(!connection.shared.state.lock().unwrap().reset);
        let calls = Arc::new(AtomicUsize::new(0));
        let worker = start_supervisor(&connection, receiver, Arc::clone(&calls));
        let next = connection
            .call(
                "server.status",
                json!({}),
                DEFAULT_DEADLINE_MS,
                "hc connect",
            )
            .await
            .unwrap_err();
        connection.stop();
        worker.await.unwrap();
        assert_eq!(next.code, "hc_failed");
        assert!(next.message.contains("ENOENT"));
        assert_eq!(
            calls.load(Ordering::SeqCst),
            1,
            "cancelled wire is not replayed"
        );
        assert_eq!(connection.shared.state.lock().unwrap().next_id, 2);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn stopped_connection_before_first_supervisor_poll_never_starts_a_child() {
        let (connection, receiver) = delayed_connection();
        connection.stop();
        let calls = Arc::new(AtomicUsize::new(0));
        let worker = start_supervisor(&connection, receiver, Arc::clone(&calls));
        let next = connection
            .call(
                "server.status",
                json!({}),
                DEFAULT_DEADLINE_MS,
                "hc connect",
            )
            .await
            .unwrap_err();
        worker.await.unwrap();
        assert_eq!(next.code, "hc_failed");
        assert_eq!(next.message, "hc connect: connection closed");
        assert_eq!(calls.load(Ordering::SeqCst), 0);
    }
}
