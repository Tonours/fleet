#![allow(dead_code)]

use fleet::runtime::{
    AgentInfo, AgentStart, AgentStatus, Capabilities, Identity, MetadataReport, PaneEntry,
    PaneObservation, PaneProcess, PaneProcesses, PaneRuntime, PromptOptions, ReadOptions,
    RuntimeError, Sound, WorkspaceCreated, WorkspaceEntry, code as runtime_code,
};
use fleet::tools::registry::LocalFuture;
use std::cell::RefCell;
use std::collections::HashMap;

fn err(code: &str, message: impl Into<String>) -> RuntimeError {
    RuntimeError {
        code: code.to_string(),
        message: message.into(),
    }
}

#[derive(Debug, Clone)]
struct FakeWorkspace {
    label: String,
    tab_ids: Vec<String>,
}

#[derive(Debug, Clone)]
struct FakeTab {
    workspace_id: String,
    label: String,
    pane_ids: Vec<String>,
}

#[derive(Debug, Clone)]
struct FakeAgent {
    name: String,
    kind: String,
    status: AgentStatus,
}

#[derive(Debug, Clone)]
struct FakePane {
    workspace_id: String,
    tab_id: String,
    cwd: String,
    env: Vec<(String, String)>,
    shell_pid: i64,
    fg_pgid: i64,
    agent: Option<FakeAgent>,
    transcript: Vec<String>,
}

#[derive(Debug, Default)]
struct State {
    next_id: u64,
    workspaces: HashMap<String, FakeWorkspace>,
    workspace_order: Vec<String>,
    tabs: HashMap<String, FakeTab>,
    panes: HashMap<String, FakePane>,
    busy_remaining: usize,
    process_info_timeout: bool,
    notifications: Vec<(String, String)>,
    notify_attempts: usize,
    notify_delay: std::time::Duration,
    notify_error: Option<String>,
    focused: Vec<String>,
    displayed: HashMap<String, String>,
    tokens: HashMap<String, HashMap<String, String>>,
    metadata_calls: usize,
    focus_calls: usize,
    call_log: Vec<String>,
}

impl State {
    fn next(&mut self, prefix: &str) -> String {
        self.next_id += 1;
        format!("{prefix}-{}", self.next_id)
    }

    fn find_pane(&self, target: &str) -> Option<(&String, &FakePane)> {
        self.panes.get_key_value(target).or_else(|| {
            self.panes.iter().find(|(_, pane)| {
                pane.agent
                    .as_ref()
                    .is_some_and(|agent| agent.name == target)
            })
        })
    }

    fn find_agent_pane(&self, target: &str) -> Option<String> {
        let (pane_id, pane) = self.find_pane(target)?;
        pane.agent.as_ref().map(|_| pane_id.clone())
    }

    fn env_value<'a>(pane: &'a FakePane, key: &str) -> Option<&'a str> {
        pane.env
            .iter()
            .rev()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }
}

/// In-memory [`PaneRuntime`] for contract and daemon tests without external processes.
pub struct FakeRuntime {
    name: &'static str,
    capabilities: Capabilities,
    state: RefCell<State>,
}

impl Default for FakeRuntime {
    fn default() -> Self {
        Self::new()
    }
}

impl FakeRuntime {
    pub fn new() -> Self {
        Self {
            name: "fake",
            capabilities: Capabilities {
                focus: true,
                notify: true,
                metadata: true,
                identity: Identity::Reported,
            },
            state: RefCell::new(State::default()),
        }
    }

    pub fn with_name(mut self, name: &'static str) -> Self {
        self.name = name;
        self
    }

    pub fn with_capabilities(mut self, capabilities: Capabilities) -> Self {
        self.capabilities = capabilities;
        self
    }

    pub fn refuse_next_start_as_busy(&self) {
        self.state.borrow_mut().busy_remaining += 1;
    }

    pub fn time_out_next_process_info(&self) {
        self.state.borrow_mut().process_info_timeout = true;
    }

    pub fn notifications(&self) -> Vec<(String, String)> {
        self.state.borrow().notifications.clone()
    }

    pub fn notify_attempts(&self) -> usize {
        self.state.borrow().notify_attempts
    }

    /// Each notification takes `delay`, then fails with `error` if there is one.
    pub fn set_notifier(&self, delay: std::time::Duration, error: Option<&str>) {
        let mut state = self.state.borrow_mut();
        state.notify_delay = delay;
        state.notify_error = error.map(str::to_string);
    }

    pub fn focused(&self) -> Vec<String> {
        self.state.borrow().focused.clone()
    }

    pub fn displayed(&self, pane: &str) -> Option<String> {
        self.state.borrow().displayed.get(pane).cloned()
    }

    pub fn token(&self, pane: &str, token: &str) -> Option<String> {
        self.state
            .borrow()
            .tokens
            .get(pane)
            .and_then(|map| map.get(token))
            .cloned()
    }

    pub fn metadata_calls(&self) -> usize {
        self.state.borrow().metadata_calls
    }

    pub fn focus_calls(&self) -> usize {
        self.state.borrow().focus_calls
    }

    pub fn call_log(&self) -> Vec<String> {
        self.state.borrow().call_log.clone()
    }
}

impl PaneRuntime for FakeRuntime {
    fn name(&self) -> &'static str {
        self.name
    }

    fn capabilities(&self) -> Capabilities {
        self.capabilities
    }

    fn shutdown(&self) -> LocalFuture<'_, ()> {
        Box::pin(async {})
    }

    fn observe_panes(&self) -> LocalFuture<'_, Result<Option<Vec<PaneObservation>>, RuntimeError>> {
        Box::pin(async { Ok(None) })
    }

    fn metadata_generation(&self) -> Option<u64> {
        None
    }

    fn observation_generation(&self) -> u64 {
        0
    }

    fn invalidate_observations(&self) {}

    fn untested_version(&self, _version: &str) -> Option<String> {
        None
    }

    fn version(&self) -> LocalFuture<'_, Result<String, RuntimeError>> {
        Box::pin(async { Ok("0.0.0-fake".to_string()) })
    }

    fn server_running(&self) -> LocalFuture<'_, Result<bool, RuntimeError>> {
        Box::pin(async { Ok(true) })
    }

    fn workspace_create<'a>(
        &'a self,
        cwd: &'a str,
        label: &'a str,
        env: &'a [(String, String)],
    ) -> LocalFuture<'a, Result<WorkspaceCreated, RuntimeError>> {
        Box::pin(async move {
            let mut state = self.state.borrow_mut();
            state.call_log.push("workspace_create".to_string());
            let workspace_id = state.next("w");
            let tab_id = state.next("t");
            let pane_id = state.next("p");
            let shell_pid = 10_000 + state.next_id as i64 * 10;
            state.workspaces.insert(
                workspace_id.clone(),
                FakeWorkspace {
                    label: label.to_string(),
                    tab_ids: vec![tab_id.clone()],
                },
            );
            state.workspace_order.push(workspace_id.clone());
            state.tabs.insert(
                tab_id.clone(),
                FakeTab {
                    workspace_id: workspace_id.clone(),
                    label: label.to_string(),
                    pane_ids: vec![pane_id.clone()],
                },
            );
            state.panes.insert(
                pane_id.clone(),
                FakePane {
                    workspace_id: workspace_id.clone(),
                    tab_id: tab_id.clone(),
                    cwd: cwd.to_string(),
                    env: env.to_vec(),
                    shell_pid,
                    fg_pgid: shell_pid,
                    agent: None,
                    transcript: Vec::new(),
                },
            );
            Ok(WorkspaceCreated {
                workspace_id,
                tab_id,
                pane_id,
            })
        })
    }

    fn tab_create<'a>(
        &'a self,
        workspace_id: &'a str,
        cwd: &'a str,
        label: &'a str,
        env: &'a [(String, String)],
    ) -> LocalFuture<'a, Result<WorkspaceCreated, RuntimeError>> {
        Box::pin(async move {
            let mut state = self.state.borrow_mut();
            state.call_log.push("tab_create".to_string());
            if !state.workspaces.contains_key(workspace_id) {
                return Err(err(
                    "workspace_not_found",
                    format!("workspace {workspace_id} not found"),
                ));
            }
            let tab_id = state.next("t");
            let pane_id = state.next("p");
            let shell_pid = 10_000 + state.next_id as i64 * 10;
            if let Some(workspace) = state.workspaces.get_mut(workspace_id) {
                workspace.tab_ids.push(tab_id.clone());
            }
            state.tabs.insert(
                tab_id.clone(),
                FakeTab {
                    workspace_id: workspace_id.to_string(),
                    label: label.to_string(),
                    pane_ids: vec![pane_id.clone()],
                },
            );
            state.panes.insert(
                pane_id.clone(),
                FakePane {
                    workspace_id: workspace_id.to_string(),
                    tab_id: tab_id.clone(),
                    cwd: cwd.to_string(),
                    env: env.to_vec(),
                    shell_pid,
                    fg_pgid: shell_pid,
                    agent: None,
                    transcript: Vec::new(),
                },
            );
            Ok(WorkspaceCreated {
                workspace_id: workspace_id.to_string(),
                tab_id,
                pane_id,
            })
        })
    }

    fn workspace_close<'a>(
        &'a self,
        workspace_id: &'a str,
    ) -> LocalFuture<'a, Result<(), RuntimeError>> {
        Box::pin(async move {
            let mut state = self.state.borrow_mut();
            state.call_log.push("workspace_close".to_string());
            let Some(workspace) = state.workspaces.remove(workspace_id) else {
                return Err(err(
                    "workspace_not_found",
                    format!("workspace {workspace_id} not found"),
                ));
            };
            state.workspace_order.retain(|id| id != workspace_id);
            for tab_id in workspace.tab_ids {
                if let Some(tab) = state.tabs.remove(&tab_id) {
                    for pane_id in tab.pane_ids {
                        state.panes.remove(&pane_id);
                    }
                }
            }
            Ok(())
        })
    }

    fn workspace_list(&self) -> LocalFuture<'_, Result<Vec<WorkspaceEntry>, RuntimeError>> {
        Box::pin(async move {
            let mut state = self.state.borrow_mut();
            state.call_log.push("workspace_list".to_string());
            Ok(state
                .workspace_order
                .iter()
                .filter_map(|id| {
                    state.workspaces.get(id).map(|ws| WorkspaceEntry {
                        workspace_id: id.clone(),
                        label: ws.label.clone(),
                    })
                })
                .collect())
        })
    }

    fn pane_list<'a>(
        &'a self,
        workspace_id: &'a str,
    ) -> LocalFuture<'a, Result<Vec<PaneEntry>, RuntimeError>> {
        Box::pin(async move {
            let mut state = self.state.borrow_mut();
            state.call_log.push("pane_list".to_string());
            let Some(workspace) = state.workspaces.get(workspace_id) else {
                return Err(err(
                    "workspace_not_found",
                    format!("workspace {workspace_id} not found"),
                ));
            };
            let mut entries = Vec::new();
            for tab_id in &workspace.tab_ids {
                if let Some(tab) = state.tabs.get(tab_id) {
                    for pane_id in &tab.pane_ids {
                        if let Some(pane) = state.panes.get(pane_id) {
                            entries.push(PaneEntry {
                                pane_id: pane_id.clone(),
                                tab_id: tab_id.clone(),
                                agent: pane.agent.as_ref().map(|a| a.kind.clone()),
                            });
                        }
                    }
                }
            }
            Ok(entries)
        })
    }

    fn pane_close<'a>(&'a self, pane_id: &'a str) -> LocalFuture<'a, Result<(), RuntimeError>> {
        Box::pin(async move {
            let mut state = self.state.borrow_mut();
            state.call_log.push("pane_close".to_string());
            let Some(pane) = state.panes.remove(pane_id) else {
                return Err(err(
                    runtime_code::PANE_NOT_FOUND,
                    format!("pane {pane_id} not found"),
                ));
            };
            let remove_tab = if let Some(tab) = state.tabs.get_mut(&pane.tab_id) {
                tab.pane_ids.retain(|id| id != pane_id);
                tab.pane_ids.is_empty()
            } else {
                false
            };
            if remove_tab {
                state.tabs.remove(&pane.tab_id);
                if let Some(workspace) = state.workspaces.get_mut(&pane.workspace_id) {
                    workspace.tab_ids.retain(|id| id != &pane.tab_id);
                    if workspace.tab_ids.is_empty() {
                        state.workspaces.remove(&pane.workspace_id);
                        state.workspace_order.retain(|id| id != &pane.workspace_id);
                    }
                }
            }
            Ok(())
        })
    }

    fn tab_close<'a>(&'a self, tab_id: &'a str) -> LocalFuture<'a, Result<(), RuntimeError>> {
        Box::pin(async move {
            let mut state = self.state.borrow_mut();
            state.call_log.push("tab_close".to_string());
            let Some(tab) = state.tabs.remove(tab_id) else {
                return Err(err("tab_not_found", format!("tab {tab_id} not found")));
            };
            for pane_id in tab.pane_ids {
                state.panes.remove(&pane_id);
            }
            if let Some(workspace) = state.workspaces.get_mut(&tab.workspace_id) {
                workspace.tab_ids.retain(|id| id != tab_id);
                if workspace.tab_ids.is_empty() {
                    state.workspaces.remove(&tab.workspace_id);
                    state.workspace_order.retain(|id| id != &tab.workspace_id);
                }
            }
            Ok(())
        })
    }

    fn tab_rename<'a>(
        &'a self,
        tab_id: &'a str,
        label: &'a str,
    ) -> LocalFuture<'a, Result<(), RuntimeError>> {
        Box::pin(async move {
            let mut state = self.state.borrow_mut();
            state.call_log.push("tab_rename".to_string());
            let Some(tab) = state.tabs.get_mut(tab_id) else {
                return Err(err("tab_not_found", format!("tab {tab_id} not found")));
            };
            tab.label = label.to_string();
            Ok(())
        })
    }

    fn pane_run<'a>(
        &'a self,
        pane_id: &'a str,
        line: &'a str,
    ) -> LocalFuture<'a, Result<(), RuntimeError>> {
        Box::pin(async move {
            let mut state = self.state.borrow_mut();
            state.call_log.push("pane_run".to_string());
            let Some(pane) = state.panes.get_mut(pane_id) else {
                return Err(err("pane_not_found", format!("pane {pane_id} not found")));
            };
            pane.transcript.push(line.to_string());
            Ok(())
        })
    }

    fn agent_start<'a>(
        &'a self,
        start: AgentStart<'a>,
    ) -> LocalFuture<'a, Result<AgentInfo, RuntimeError>> {
        Box::pin(async move {
            let mut state = self.state.borrow_mut();
            state.call_log.push("agent_start".to_string());
            if state.busy_remaining > 0 {
                state.busy_remaining -= 1;
                return Err(err(
                    runtime_code::PANE_BUSY,
                    format!("agent target pane {} is busy", start.pane_id),
                ));
            }
            let Some(pane) = state.panes.get_mut(start.pane_id) else {
                return Err(err(
                    runtime_code::PANE_NOT_FOUND,
                    format!("pane {} not found", start.pane_id),
                ));
            };
            if pane.agent.is_some() {
                return Err(err(
                    runtime_code::PANE_BUSY,
                    format!(
                        "agent target pane {} is not an available shell",
                        start.pane_id
                    ),
                ));
            }
            if State::env_value(pane, "FAKE_AGENT_START") == Some("blocked") {
                pane.fg_pgid = pane.shell_pid + 1;
                pane.agent = Some(FakeAgent {
                    name: start.name.to_string(),
                    kind: start.kind.to_string(),
                    status: AgentStatus::Blocked,
                });
                return Err(err(
                    runtime_code::AGENT_NOT_READY,
                    format!("agent {} is blocked", start.name),
                ));
            }
            pane.fg_pgid = pane.shell_pid + 1;
            pane.agent = Some(FakeAgent {
                name: start.name.to_string(),
                kind: start.kind.to_string(),
                status: AgentStatus::Idle,
            });
            Ok(AgentInfo {
                name: Some(start.name.to_string()),
                status: AgentStatus::Idle,
                pane_id: start.pane_id.to_string(),
                workspace_id: pane.workspace_id.clone(),
                cwd: Some(pane.cwd.clone()),
            })
        })
    }

    fn agent_get<'a>(
        &'a self,
        target: &'a str,
    ) -> LocalFuture<'a, Result<Option<AgentInfo>, RuntimeError>> {
        Box::pin(async move {
            let mut state = self.state.borrow_mut();
            state.call_log.push("agent_get".to_string());
            let Some(pane_id) = state.find_agent_pane(target) else {
                return Ok(None);
            };
            let pane = &state.panes[&pane_id];
            let agent = pane.agent.as_ref().expect("agent present");
            Ok(Some(AgentInfo {
                name: Some(agent.name.clone()),
                status: agent.status,
                pane_id,
                workspace_id: pane.workspace_id.clone(),
                cwd: Some(pane.cwd.clone()),
            }))
        })
    }

    fn agent_prompt<'a>(
        &'a self,
        target: &'a str,
        prompt: &'a str,
        options: PromptOptions,
    ) -> LocalFuture<'a, Result<AgentStatus, RuntimeError>> {
        Box::pin(async move {
            let mut state = self.state.borrow_mut();
            state.call_log.push("agent_prompt".to_string());
            let Some(pane_id) = state.find_agent_pane(target) else {
                return Err(err(
                    runtime_code::AGENT_NOT_FOUND,
                    format!("agent target {target} not found"),
                ));
            };
            let pane = state.panes.get_mut(&pane_id).expect("pane present");
            let reset_stall = State::env_value(pane, "FAKE_AGENT_RESET") == Some("stall");
            let shell_pid = pane.shell_pid;
            let agent = pane.agent.as_mut().expect("agent present");
            if agent.status == AgentStatus::Blocked {
                return Err(err(
                    runtime_code::AGENT_BLOCKED,
                    format!("agent {target} is blocked"),
                ));
            }
            if let Some(reply) = prompt.strip_prefix("reply ") {
                pane.transcript.push(reply.to_string());
                agent.status = AgentStatus::Idle;
                return Ok(AgentStatus::Idle);
            }
            if prompt == "block" {
                agent.status = AgentStatus::Blocked;
                return Ok(AgentStatus::Blocked);
            }
            if prompt == "exit" {
                pane.agent = None;
                pane.fg_pgid = shell_pid;
                return Ok(AgentStatus::Done);
            }
            if prompt.starts_with("work ") {
                if options.wait {
                    agent.status = AgentStatus::Idle;
                    return Ok(AgentStatus::Idle);
                }
                agent.status = AgentStatus::Working;
                return Ok(AgentStatus::Working);
            }
            if reset_stall && (prompt == "/clear" || prompt == "/new") {
                return Err(err(
                    runtime_code::PROMPT_STALLED,
                    format!("agent {target} never showed working"),
                ));
            }
            pane.transcript.push(prompt.to_string());
            agent.status = AgentStatus::Idle;
            Ok(AgentStatus::Idle)
        })
    }

    fn agent_read<'a>(
        &'a self,
        target: &'a str,
        options: ReadOptions,
    ) -> LocalFuture<'a, Result<String, RuntimeError>> {
        Box::pin(async move {
            let mut state = self.state.borrow_mut();
            state.call_log.push("agent_read".to_string());
            let Some((_, pane)) = state.find_pane(target) else {
                return Err(err(
                    runtime_code::AGENT_NOT_FOUND,
                    format!("agent target {target} not found"),
                ));
            };
            let transcript = pane.transcript.join("\n");
            let lines: Vec<_> = transcript.trim_end_matches('\n').split('\n').collect();
            let keep = (options.lines as usize).min(lines.len());
            Ok(lines[lines.len() - keep..].join("\n"))
        })
    }

    fn agent_send_keys<'a>(
        &'a self,
        target: &'a str,
        keys: &'a [String],
    ) -> LocalFuture<'a, Result<(), RuntimeError>> {
        Box::pin(async move {
            let mut state = self.state.borrow_mut();
            state.call_log.push("agent_send_keys".to_string());
            let Some(pane_id) = state.find_agent_pane(target) else {
                return Err(err(
                    runtime_code::AGENT_NOT_FOUND,
                    format!("agent target {target} not found"),
                ));
            };
            let pane = state.panes.get_mut(&pane_id).expect("pane present");
            let agent = pane.agent.as_mut().expect("agent present");
            if keys.iter().any(|key| key == "esc") && agent.status == AgentStatus::Working {
                agent.status = AgentStatus::Idle;
                pane.transcript.push("interrupted".to_string());
            }
            Ok(())
        })
    }

    fn pane_process_info<'a>(
        &'a self,
        pane_id: &'a str,
    ) -> LocalFuture<'a, Result<PaneProcesses, RuntimeError>> {
        Box::pin(async move {
            let mut state = self.state.borrow_mut();
            state.call_log.push("pane_process_info".to_string());
            if std::mem::take(&mut state.process_info_timeout) {
                return Err(err(runtime_code::TIMEOUT, "pane process info timed out"));
            }
            let Some(pane) = state.panes.get(pane_id) else {
                return Err(err(
                    runtime_code::PANE_NOT_FOUND,
                    format!("pane {pane_id} not found"),
                ));
            };
            let mut processes = vec![PaneProcess {
                pid: pane.shell_pid,
                name: "sh".to_string(),
            }];
            if let Some(agent) = &pane.agent {
                processes.push(PaneProcess {
                    pid: pane.fg_pgid,
                    name: agent.kind.clone(),
                });
            }
            Ok(PaneProcesses {
                shell_pid: Some(pane.shell_pid),
                foreground_process_group_id: Some(pane.fg_pgid),
                processes,
            })
        })
    }

    fn notification_show<'a>(
        &'a self,
        title: &'a str,
        body: &'a str,
        sound: Sound,
    ) -> LocalFuture<'a, Result<(), RuntimeError>> {
        self.notification_show_with_heading(title, body, sound, None, None)
    }

    fn notification_show_with_heading<'a>(
        &'a self,
        title: &'a str,
        body: &'a str,
        _sound: Sound,
        _heading: Option<(&'a str, &'a str)>,
        _link: Option<&'a str>,
    ) -> LocalFuture<'a, Result<(), RuntimeError>> {
        Box::pin(async move {
            if !self.capabilities.notify {
                return Err(RuntimeError::unsupported(self.name(), "notify"));
            }
            let (delay, error) = {
                let mut state = self.state.borrow_mut();
                state.notify_attempts += 1;
                (state.notify_delay, state.notify_error.clone())
            };
            if !delay.is_zero() {
                tokio::time::sleep(delay).await;
            }
            if let Some(message) = error {
                return Err(err("stub", message));
            }
            let mut state = self.state.borrow_mut();
            state.call_log.push("notification_show".to_string());
            state
                .notifications
                .push((title.to_string(), body.to_string()));
            Ok(())
        })
    }

    fn agent_focus<'a>(&'a self, target: &'a str) -> LocalFuture<'a, Result<(), RuntimeError>> {
        Box::pin(async move {
            if !self.capabilities.focus {
                return Err(RuntimeError::unsupported(self.name(), "focus"));
            }
            let mut state = self.state.borrow_mut();
            state.call_log.push("agent_focus".to_string());
            state.focus_calls += 1;
            let pane_id = if state.panes.contains_key(target) {
                target.to_string()
            } else {
                state.find_agent_pane(target).ok_or_else(|| {
                    err(runtime_code::AGENT_NOT_FOUND, format!("{target} not found"))
                })?
            };
            state.focused.push(pane_id);
            Ok(())
        })
    }

    fn pane_report_metadata<'a>(
        &'a self,
        pane_id: &'a str,
        report: MetadataReport<'a>,
    ) -> LocalFuture<'a, Result<(), RuntimeError>> {
        Box::pin(async move {
            let mut state = self.state.borrow_mut();
            state.call_log.push("pane_report_metadata".to_string());
            state.metadata_calls += 1;
            if !self.capabilities.metadata {
                return Err(RuntimeError::unsupported(self.name(), "metadata"));
            }
            state
                .displayed
                .insert(pane_id.to_string(), report.display_agent.to_string());
            let entry = state.tokens.entry(pane_id.to_string()).or_default();
            for (key, value) in report.tokens {
                entry.insert(key.clone(), value.clone());
            }
            Ok(())
        })
    }
}
