//! The `herdr` command line behind async methods, with herdr's own errors
//! passed through.
//!
//! [`HerdrOptions::env`] adds variables to the inherited environment of every call.

use crate::config::schema::js_trim;
use crate::exec::{ExecError, ExecOptions, exec_file};
use crate::platform::notify::Sender;
use crate::runtime::{
    AgentInfo, AgentStart, AgentStatus, Capabilities, Identity, MetadataReport, PaneEntry,
    PaneObservation, PaneProcess, PaneProcesses, PaneRuntime, PromptOptions, ReadOptions,
    RuntimeError, Sound, WorkspaceCreated, WorkspaceEntry, code as runtime_code,
};
use crate::tools::registry::LocalFuture;
use regex::Regex;
use serde_json::{Map, Value};
use std::sync::LazyLock;

const DEFAULT_DEADLINE_MS: u64 = 10_000;
const DEADLINE_MARGIN_MS: u64 = 5_000;
const DEFAULT_START_TIMEOUT_MS: u64 = 30_000;
const MAX_BUFFER_BYTES: usize = 16 * 1024 * 1024;
const STDERR_TAIL_BYTES: usize = 4096;

#[derive(Debug, Clone, Default)]
pub struct HerdrOptions {
    pub binary: String,
    pub session: Option<String>,
    pub env: Vec<(String, String)>,
}

#[derive(Debug, Clone)]
pub struct HerdrCli {
    health: Option<crate::health::Recorder>,
    binary: String,
    prefix: Vec<String>,
    env: Vec<(String, String)>,
    native_notifier: Option<Sender>,
}

pub type Herdr = HerdrCli;

pub fn create_herdr(options: HerdrOptions) -> HerdrCli {
    let prefix = match options.session.as_deref() {
        Some(session) if !session.is_empty() => vec!["--session".to_string(), session.to_string()],
        _ => Vec::new(),
    };
    HerdrCli {
        health: None,
        binary: options.binary,
        prefix,
        env: options.env,
        native_notifier: None,
    }
}

type Json = Map<String, Value>;

fn parse_object(text: &str) -> Option<Json> {
    match serde_json::from_str::<Value>(text) {
        Ok(Value::Object(object)) => Some(object),
        _ => None,
    }
}

fn record(value: Option<&Value>) -> Option<&Json> {
    value.and_then(Value::as_object)
}

fn tail(text: &str) -> String {
    let bytes = text.as_bytes();
    let start = bytes.len().saturating_sub(STDERR_TAIL_BYTES);
    js_trim(&String::from_utf8_lossy(&bytes[start..])).to_string()
}

fn malformed(what: &str) -> RuntimeError {
    RuntimeError::new("herdr_failed", format!("unexpected herdr output: {what}"))
}

fn text(value: Option<&Value>, what: &str) -> Result<String, RuntimeError> {
    value
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| malformed(what))
}

fn pid(value: Option<&Value>) -> Option<i64> {
    let value = value?;
    if let Some(pid) = value.as_i64() {
        return (pid > 0).then_some(pid);
    }
    let number = value.as_f64()?;
    (number.fract() == 0.0 && number > 0.0 && number < 9.0e15).then_some(number as i64)
}

fn parse_status(text: &str) -> Option<AgentStatus> {
    Some(match text {
        "idle" => AgentStatus::Idle,
        "working" => AgentStatus::Working,
        "blocked" => AgentStatus::Blocked,
        "done" => AgentStatus::Done,
        "unknown" => AgentStatus::Unknown,
        _ => return None,
    })
}

fn status(value: Option<&Value>) -> Result<AgentStatus, RuntimeError> {
    value
        .and_then(Value::as_str)
        .and_then(parse_status)
        .ok_or_else(|| malformed("agent_status"))
}

fn agent_info(value: Option<&Value>) -> Result<AgentInfo, RuntimeError> {
    let agent = record(value).ok_or_else(|| malformed("agent"))?;
    Ok(AgentInfo {
        name: agent
            .get("name")
            .and_then(Value::as_str)
            .map(str::to_string),
        status: status(agent.get("agent_status"))?,
        pane_id: text(agent.get("pane_id"), "agent.pane_id")?,
        workspace_id: text(agent.get("workspace_id"), "agent.workspace_id")?,
        cwd: agent.get("cwd").and_then(Value::as_str).map(str::to_string),
    })
}

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| (*item).to_string()).collect()
}

static VERSION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"([0-9]+\.[0-9]+\.[0-9]+)").expect("valid pattern"));
static BLANK_LINE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\n\s*\n").expect("valid pattern"));
static SERVER_PART: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^server:").expect("valid pattern"));
static RUNNING: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^\s*status:\s*running\s*$").expect("valid pattern"));

struct Output {
    stdout: String,
}

static HERDR_TESTED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^0\.9\.\d+$").expect("valid pattern"));

impl HerdrCli {
    pub fn with_health(mut self, health: crate::health::Recorder) -> Self {
        self.health = Some(health);
        self
    }

    /// Overrides desktop delivery. Missing authorization
    /// or an explicit service rejection retains the existing sender.
    pub fn with_native_notifier(mut self, sender: Sender) -> Self {
        self.native_notifier = Some(sender);
        self
    }

    pub async fn shutdown(&self) {}

    /// The CLI observes each pane through its existing fresh-state queries.
    pub async fn observe_panes(&self) -> Result<Option<Vec<PaneObservation>>, RuntimeError> {
        Ok(None)
    }

    pub(crate) fn metadata_generation(&self) -> Option<u64> {
        None
    }

    pub fn observation_generation(&self) -> u64 {
        0
    }

    pub fn invalidate_observations(&self) {}

    pub fn untested_version(&self, version: &str) -> Option<String> {
        (!HERDR_TESTED.is_match(version))
            .then(|| format!("herdr {version} is outside the tested 0.9 series"))
    }

    async fn exec(&self, args: &[String], deadline_ms: u64) -> Result<Output, RuntimeError> {
        let mut argv = self.prefix.clone();
        argv.extend_from_slice(args);
        let env = (!self.env.is_empty()).then(|| {
            let mut env: Vec<(String, String)> = std::env::vars().collect();
            env.retain(|(key, _)| !self.env.iter().any(|(extra, _)| extra == key));
            env.extend(self.env.iter().cloned());
            env
        });
        let options = ExecOptions {
            health: self.health.clone(),
            timeout_ms: deadline_ms,
            max_buffer: MAX_BUFFER_BYTES,
            cwd: None,
            env,
            unset: super::NOT_INHERITED,
            stdin: None,
        };
        match exec_file(&self.binary, &argv, &options).await {
            Ok(output) => Ok(Output {
                stdout: output.stdout,
            }),
            Err(ExecError::MaxBuffer) => Err(RuntimeError::new(
                "herdr_failed",
                "herdr output is too large",
            )),
            Err(ExecError::Killed) => Err(RuntimeError::new(
                runtime_code::TIMEOUT,
                format!(
                    "{} did not answer within {deadline_ms} ms",
                    crate::exec::command_line("herdr", args)
                ),
            )),
            Err(ExecError::Exited {
                code,
                signal,
                stdout,
                stderr,
                message,
            }) => {
                if code == Some(1) {
                    for output in [&stderr, &stdout] {
                        let parsed = parse_object(js_trim(output));
                        let body = record(parsed.as_ref().and_then(|parsed| parsed.get("error")));
                        let code = body
                            .and_then(|body| body.get("code"))
                            .and_then(Value::as_str);
                        let message = body
                            .and_then(|body| body.get("message"))
                            .and_then(Value::as_str);
                        if let (Some(code), Some(message)) = (code, message) {
                            return Err(RuntimeError::new(code, message));
                        }
                    }
                }
                let how = match (code, signal) {
                    (Some(code), _) => format!("exited with code {code}"),
                    (None, Some(signal)) => signal,
                    (None, None) => message,
                };
                Err(failed(args, &how, &tail(&stderr)))
            }
            Err(ExecError::Spawn { message })
                if args.first().is_some_and(|s| s == "notification") =>
            {
                Err(RuntimeError::new(
                    runtime_code::NOTIFICATION_NOT_STARTED,
                    message,
                ))
            }
            Err(ExecError::Spawn { message }) => Err(failed(args, &message, "")),
        }
    }

    async fn run(&self, args: &[String], deadline_ms: u64) -> Result<Json, RuntimeError> {
        let output = self.exec(args, deadline_ms).await?;
        let parsed = parse_object(js_trim(&output.stdout));
        match record(parsed.as_ref().and_then(|parsed| parsed.get("result"))) {
            Some(result) => Ok(result.clone()),
            None => Err(malformed("no result object")),
        }
    }

    async fn run_default(&self, args: &[String]) -> Result<Json, RuntimeError> {
        self.run(args, DEFAULT_DEADLINE_MS).await
    }

    pub async fn version(&self) -> Result<String, RuntimeError> {
        let output = self
            .exec(&strings(&["--version"]), DEFAULT_DEADLINE_MS)
            .await?;
        VERSION
            .captures(&output.stdout)
            .and_then(|found| found.get(1))
            .map(|found| found.as_str().to_string())
            .ok_or_else(|| malformed("version"))
    }

    pub async fn server_running(&self) -> Result<bool, RuntimeError> {
        let output = self
            .exec(&strings(&["status"]), DEFAULT_DEADLINE_MS)
            .await?;
        let server = BLANK_LINE
            .split(&output.stdout)
            .find(|part| SERVER_PART.is_match(part));
        Ok(RUNNING.is_match(server.unwrap_or("")))
    }

    pub async fn workspace_create(
        &self,
        cwd: &str,
        label: &str,
        env: &[(String, String)],
    ) -> Result<WorkspaceCreated, RuntimeError> {
        let mut args = strings(&["workspace", "create", "--cwd", cwd, "--label", label]);
        for (key, value) in env {
            args.push("--env".to_string());
            args.push(format!("{key}={value}"));
        }
        args.push("--no-focus".to_string());
        let result = self.run_default(&args).await?;
        Ok(WorkspaceCreated {
            workspace_id: text(
                record(result.get("workspace")).and_then(|found| found.get("workspace_id")),
                "workspace.workspace_id",
            )?,
            tab_id: text(
                record(result.get("tab")).and_then(|found| found.get("tab_id")),
                "tab.tab_id",
            )?,
            pane_id: text(
                record(result.get("root_pane")).and_then(|found| found.get("pane_id")),
                "root_pane.pane_id",
            )?,
        })
    }

    pub async fn tab_create(
        &self,
        workspace_id: &str,
        cwd: &str,
        label: &str,
        env: &[(String, String)],
    ) -> Result<WorkspaceCreated, RuntimeError> {
        let mut args = strings(&[
            "tab",
            "create",
            "--workspace",
            workspace_id,
            "--cwd",
            cwd,
            "--label",
            label,
        ]);
        for (key, value) in env {
            args.push("--env".to_string());
            args.push(format!("{key}={value}"));
        }
        args.push("--no-focus".to_string());
        let result = self.run_default(&args).await?;
        let tab = record(result.get("tab"));
        Ok(WorkspaceCreated {
            workspace_id: text(
                tab.and_then(|found| found.get("workspace_id")),
                "tab.workspace_id",
            )?,
            tab_id: text(tab.and_then(|found| found.get("tab_id")), "tab.tab_id")?,
            pane_id: text(
                record(result.get("root_pane")).and_then(|found| found.get("pane_id")),
                "root_pane.pane_id",
            )?,
        })
    }

    pub async fn workspace_close(&self, workspace_id: &str) -> Result<(), RuntimeError> {
        self.run_default(&strings(&["workspace", "close", workspace_id]))
            .await
            .map(|_| ())
    }

    pub async fn workspace_list(&self) -> Result<Vec<WorkspaceEntry>, RuntimeError> {
        let result = self.run_default(&strings(&["workspace", "list"])).await?;
        let Some(Value::Array(entries)) = result.get("workspaces") else {
            return Err(malformed("workspaces"));
        };
        entries
            .iter()
            .map(|entry| {
                let workspace = record(Some(entry));
                Ok(WorkspaceEntry {
                    workspace_id: text(
                        workspace.and_then(|found| found.get("workspace_id")),
                        "workspace_id",
                    )?,
                    label: text(workspace.and_then(|found| found.get("label")), "label")?,
                })
            })
            .collect()
    }

    pub async fn pane_list(&self, workspace_id: &str) -> Result<Vec<PaneEntry>, RuntimeError> {
        let result = self
            .run_default(&strings(&["pane", "list", "--workspace", workspace_id]))
            .await?;
        let Some(Value::Array(entries)) = result.get("panes") else {
            return Err(malformed("panes"));
        };
        entries
            .iter()
            .map(|entry| {
                let pane = record(Some(entry));
                Ok(PaneEntry {
                    pane_id: text(pane.and_then(|found| found.get("pane_id")), "pane_id")?,
                    tab_id: text(pane.and_then(|found| found.get("tab_id")), "tab_id")?,
                    agent: pane
                        .and_then(|found| found.get("agent"))
                        .and_then(Value::as_str)
                        .map(str::to_string),
                })
            })
            .collect()
    }

    pub async fn pane_close(&self, pane_id: &str) -> Result<(), RuntimeError> {
        self.run_default(&strings(&["pane", "close", pane_id]))
            .await
            .map(|_| ())
    }

    pub async fn tab_close(&self, tab_id: &str) -> Result<(), RuntimeError> {
        self.run_default(&strings(&["tab", "close", tab_id]))
            .await
            .map(|_| ())
    }

    pub async fn tab_rename(&self, tab_id: &str, label: &str) -> Result<(), RuntimeError> {
        self.run_default(&strings(&["tab", "rename", tab_id, label]))
            .await
            .map(|_| ())
    }

    pub async fn pane_run(&self, pane_id: &str, line: &str) -> Result<(), RuntimeError> {
        self.run_default(&strings(&["pane", "run", pane_id, line]))
            .await
            .map(|_| ())
    }

    pub async fn agent_start(&self, start: AgentStart<'_>) -> Result<AgentInfo, RuntimeError> {
        let timeout = start.timeout_ms.unwrap_or(DEFAULT_START_TIMEOUT_MS);
        let mut args = strings(&[
            "agent",
            "start",
            start.name,
            "--kind",
            start.kind,
            "--pane",
            start.pane_id,
            "--timeout",
        ]);
        args.push(timeout.to_string());
        if !start.args.is_empty() {
            args.push("--".to_string());
            args.extend_from_slice(start.args);
        }
        let result = self.run(&args, timeout + DEADLINE_MARGIN_MS).await?;
        agent_info(result.get("agent"))
    }

    /// `None` when herdr answers `agent_not_found`.
    pub async fn agent_get(&self, target: &str) -> Result<Option<AgentInfo>, RuntimeError> {
        match self
            .run_default(&strings(&["agent", "get", target]))
            .await
            .and_then(|result| agent_info(result.get("agent")))
        {
            Ok(info) => Ok(Some(info)),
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
        let mut args = strings(&["agent", "prompt", target, prompt]);
        if options.wait {
            args.extend(strings(&["--wait", "--timeout"]));
            args.push(options.timeout_ms.to_string());
        }
        let result = self
            .run(&args, options.timeout_ms + DEADLINE_MARGIN_MS)
            .await?;
        if let Some(agent) = result.get("agent") {
            return Ok(agent_info(Some(agent))?.status);
        }
        status(
            record(record(result.get("event")).and_then(|event| event.get("data")))
                .and_then(|data| data.get("agent_status")),
        )
    }

    pub async fn agent_read(
        &self,
        target: &str,
        options: ReadOptions,
    ) -> Result<String, RuntimeError> {
        let mut args = strings(&["agent", "read", target, "--source"]);
        args.push(options.source.as_str().to_string());
        args.push("--lines".to_string());
        args.push(options.lines.to_string());
        if options.ansi {
            args.extend(strings(&["--format", "ansi"]));
        }
        Ok(self.exec(&args, DEFAULT_DEADLINE_MS).await?.stdout)
    }

    pub async fn agent_send_keys(&self, target: &str, keys: &[String]) -> Result<(), RuntimeError> {
        let mut args = strings(&["agent", "send-keys", target]);
        args.extend_from_slice(keys);
        self.run_default(&args).await.map(|_| ())
    }

    pub async fn pane_process_info(&self, pane_id: &str) -> Result<PaneProcesses, RuntimeError> {
        let result = self
            .run_default(&strings(&["pane", "process-info", "--pane", pane_id]))
            .await?;
        let info = record(result.get("process_info")).ok_or_else(|| malformed("process_info"))?;
        let processes = match info.get("foreground_processes") {
            Some(Value::Array(processes)) => processes.as_slice(),
            _ => &[],
        };
        Ok(PaneProcesses {
            shell_pid: pid(info.get("shell_pid")),
            foreground_process_group_id: pid(info.get("foreground_process_group_id")),
            processes: processes
                .iter()
                .filter_map(|entry| {
                    let item = record(Some(entry));
                    let process_id = pid(item.and_then(|item| item.get("pid")))?;
                    let name = item
                        .and_then(|item| item.get("name"))
                        .and_then(Value::as_str)?;
                    Some(PaneProcess {
                        pid: process_id,
                        name: name.to_string(),
                    })
                })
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

    pub(crate) async fn notification_show_with_heading(
        &self,
        title: &str,
        body: &str,
        sound: Sound,
        heading: Option<(&str, &str)>,
        link: Option<&str>,
    ) -> Result<(), RuntimeError> {
        if let Some(sender) = &self.native_notifier {
            let (headline, subtitle) =
                heading.unwrap_or((title.strip_prefix("fleet: ").unwrap_or(title), ""));
            if crate::platform::notify::show(
                sender,
                headline,
                subtitle,
                body,
                sound,
                link,
                self.health.clone(),
            )
            .await?
            {
                return Ok(());
            }
        }
        let body = if body.starts_with('-') {
            format!(" {body}")
        } else {
            body.to_string()
        };
        let sound = match sound {
            Sound::Request => "request",
            Sound::Done => "done",
        };
        self.exec(
            &[
                "notification".to_string(),
                "show".to_string(),
                title.to_string(),
                "--body".to_string(),
                body,
                "--sound".to_string(),
                sound.to_string(),
            ],
            DEFAULT_DEADLINE_MS,
        )
        .await
        .map(|_| ())
    }

    pub async fn agent_focus(&self, target: &str) -> Result<(), RuntimeError> {
        self.exec(&strings(&["agent", "focus", target]), DEFAULT_DEADLINE_MS)
            .await
            .map(|_| ())
    }

    pub async fn pane_report_metadata(
        &self,
        pane_id: &str,
        report: MetadataReport<'_>,
    ) -> Result<(), RuntimeError> {
        let mut args = strings(&["pane", "report-metadata", pane_id, "--source"]);
        args.push(report.source.to_string());
        args.push("--seq".to_string());
        args.push(report.seq.to_string());
        args.push("--ttl-ms".to_string());
        args.push(report.ttl_ms.to_string());
        args.push("--agent".to_string());
        args.push(report.agent.to_string());
        args.push("--display-agent".to_string());
        args.push(report.display_agent.to_string());
        for (name, value) in report.tokens {
            args.push("--token".to_string());
            args.push(format!("{name}={value}"));
        }
        self.exec(&args, DEFAULT_DEADLINE_MS).await.map(|_| ())
    }
}

impl PaneRuntime for HerdrCli {
    fn name(&self) -> &'static str {
        "herdr"
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            focus: true,
            notify: true,
            metadata: true,
            identity: Identity::Reported,
        }
    }

    fn shutdown(&self) -> LocalFuture<'_, ()> {
        Box::pin(HerdrCli::shutdown(self))
    }

    fn observe_panes(&self) -> LocalFuture<'_, Result<Option<Vec<PaneObservation>>, RuntimeError>> {
        Box::pin(HerdrCli::observe_panes(self))
    }

    fn metadata_generation(&self) -> Option<u64> {
        HerdrCli::metadata_generation(self)
    }

    fn observation_generation(&self) -> u64 {
        HerdrCli::observation_generation(self)
    }

    fn invalidate_observations(&self) {
        HerdrCli::invalidate_observations(self);
    }

    fn untested_version(&self, version: &str) -> Option<String> {
        HerdrCli::untested_version(self, version)
    }

    fn version(&self) -> LocalFuture<'_, Result<String, RuntimeError>> {
        Box::pin(HerdrCli::version(self))
    }

    fn server_running(&self) -> LocalFuture<'_, Result<bool, RuntimeError>> {
        Box::pin(HerdrCli::server_running(self))
    }

    fn workspace_create<'a>(
        &'a self,
        cwd: &'a str,
        label: &'a str,
        env: &'a [(String, String)],
    ) -> LocalFuture<'a, Result<WorkspaceCreated, RuntimeError>> {
        Box::pin(HerdrCli::workspace_create(self, cwd, label, env))
    }

    fn tab_create<'a>(
        &'a self,
        workspace_id: &'a str,
        cwd: &'a str,
        label: &'a str,
        env: &'a [(String, String)],
    ) -> LocalFuture<'a, Result<WorkspaceCreated, RuntimeError>> {
        Box::pin(HerdrCli::tab_create(self, workspace_id, cwd, label, env))
    }

    fn workspace_close<'a>(
        &'a self,
        workspace_id: &'a str,
    ) -> LocalFuture<'a, Result<(), RuntimeError>> {
        Box::pin(HerdrCli::workspace_close(self, workspace_id))
    }

    fn workspace_list(&self) -> LocalFuture<'_, Result<Vec<WorkspaceEntry>, RuntimeError>> {
        Box::pin(HerdrCli::workspace_list(self))
    }

    fn pane_list<'a>(
        &'a self,
        workspace_id: &'a str,
    ) -> LocalFuture<'a, Result<Vec<PaneEntry>, RuntimeError>> {
        Box::pin(HerdrCli::pane_list(self, workspace_id))
    }

    fn pane_close<'a>(&'a self, pane_id: &'a str) -> LocalFuture<'a, Result<(), RuntimeError>> {
        Box::pin(HerdrCli::pane_close(self, pane_id))
    }

    fn tab_close<'a>(&'a self, tab_id: &'a str) -> LocalFuture<'a, Result<(), RuntimeError>> {
        Box::pin(HerdrCli::tab_close(self, tab_id))
    }

    fn tab_rename<'a>(
        &'a self,
        tab_id: &'a str,
        label: &'a str,
    ) -> LocalFuture<'a, Result<(), RuntimeError>> {
        Box::pin(HerdrCli::tab_rename(self, tab_id, label))
    }

    fn pane_run<'a>(
        &'a self,
        pane_id: &'a str,
        line: &'a str,
    ) -> LocalFuture<'a, Result<(), RuntimeError>> {
        Box::pin(HerdrCli::pane_run(self, pane_id, line))
    }

    fn agent_start<'a>(
        &'a self,
        start: AgentStart<'a>,
    ) -> LocalFuture<'a, Result<AgentInfo, RuntimeError>> {
        Box::pin(HerdrCli::agent_start(self, start))
    }

    fn agent_get<'a>(
        &'a self,
        target: &'a str,
    ) -> LocalFuture<'a, Result<Option<AgentInfo>, RuntimeError>> {
        Box::pin(HerdrCli::agent_get(self, target))
    }

    fn agent_prompt<'a>(
        &'a self,
        target: &'a str,
        prompt: &'a str,
        options: PromptOptions,
    ) -> LocalFuture<'a, Result<AgentStatus, RuntimeError>> {
        Box::pin(HerdrCli::agent_prompt(self, target, prompt, options))
    }

    fn agent_read<'a>(
        &'a self,
        target: &'a str,
        options: ReadOptions,
    ) -> LocalFuture<'a, Result<String, RuntimeError>> {
        Box::pin(HerdrCli::agent_read(self, target, options))
    }

    fn agent_send_keys<'a>(
        &'a self,
        target: &'a str,
        keys: &'a [String],
    ) -> LocalFuture<'a, Result<(), RuntimeError>> {
        Box::pin(HerdrCli::agent_send_keys(self, target, keys))
    }

    fn pane_process_info<'a>(
        &'a self,
        pane_id: &'a str,
    ) -> LocalFuture<'a, Result<PaneProcesses, RuntimeError>> {
        Box::pin(HerdrCli::pane_process_info(self, pane_id))
    }

    fn notification_show<'a>(
        &'a self,
        title: &'a str,
        body: &'a str,
        sound: Sound,
    ) -> LocalFuture<'a, Result<(), RuntimeError>> {
        Box::pin(HerdrCli::notification_show(self, title, body, sound))
    }

    fn notification_show_with_heading<'a>(
        &'a self,
        title: &'a str,
        body: &'a str,
        sound: Sound,
        heading: Option<(&'a str, &'a str)>,
        link: Option<&'a str>,
    ) -> LocalFuture<'a, Result<(), RuntimeError>> {
        Box::pin(HerdrCli::notification_show_with_heading(
            self, title, body, sound, heading, link,
        ))
    }

    fn agent_focus<'a>(&'a self, target: &'a str) -> LocalFuture<'a, Result<(), RuntimeError>> {
        Box::pin(HerdrCli::agent_focus(self, target))
    }

    fn pane_report_metadata<'a>(
        &'a self,
        pane_id: &'a str,
        report: MetadataReport<'a>,
    ) -> LocalFuture<'a, Result<(), RuntimeError>> {
        Box::pin(HerdrCli::pane_report_metadata(self, pane_id, report))
    }
}

fn failed(args: &[String], how: &str, stderr_tail: &str) -> RuntimeError {
    let first = args.first().map_or("", String::as_str);
    let suffix = if stderr_tail.is_empty() {
        String::new()
    } else {
        format!(": {stderr_tail}")
    };
    RuntimeError::new("herdr_failed", format!("herdr {first} {how}{suffix}"))
}
