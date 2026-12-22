mod common;
#[path = "common/fake_runtime.rs"]
mod fake_runtime;
#[path = "common/hc.rs"]
mod hc;
#[path = "common/platform.rs"]
mod platform;

use common::{temp_dir, text};
use fake_runtime::FakeRuntime;
use fleet::runtime::hc::{HcOptions, create_hc, hc_newer_than_tested};
use fleet::runtime::herdr::{HerdrOptions, create_herdr};
use fleet::runtime::{
    AgentInfo, AgentPane, AgentStart, AgentStatus, Capabilities, Identity, MetadataReport,
    PaneRuntime, PromptOptions, ReadOptions, ReadSource, RuntimeError, Sound, WorkspaceCreated,
    WorkspaceEntry, code as runtime_code,
};
use hc::IsolatedHc;
use platform::{FakeHerdr, fake_herdr};
use serde_json::{Value, json};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};
use tempfile::TempDir;

const AGENT: &str = "a";
const KIND: &str = "claude";
const START_TIMEOUT_MS: u64 = 15_000;
const PROMPT_TIMEOUT_MS: u64 = 20_000;
const SETTLE_TIMEOUT: Duration = Duration::from_secs(15);
const ARG_END: char = '\u{1f}';
const CALL_END: char = '\u{1e}';

enum Backend {
    Herdr(FakeHerdr),
    Hc {
        core: IsolatedHc,
        notifier: PathBuf,
        app: PathBuf,
    },
    Fake(Rc<FakeRuntime>),
}

enum AgentMode {
    StartBlocked,
    ResetStall,
}

struct Rig {
    backend: Backend,
    runtime: Rc<dyn PaneRuntime>,
    cwd: TempDir,
}

fn pairs(items: &[(&str, &str)]) -> Vec<(String, String)> {
    items
        .iter()
        .map(|(key, value)| ((*key).to_string(), (*value).to_string()))
        .collect()
}

fn install_recorder(dir: &Path, name: &str) -> PathBuf {
    let path = dir.join(name);
    let log = dir.join(format!("{name}.log"));
    fs::write(
        &path,
        format!(
            "#!/bin/sh\nfor arg in \"$@\"; do printf '%s{ARG_END}' \"$arg\" >> '{}'; done\nprintf '{CALL_END}' >> '{}'\n",
            log.display(),
            log.display()
        ),
    )
    .expect("write recorder");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("chmod recorder");
    path
}

fn recorded(binary: &Path) -> Vec<Vec<String>> {
    let log = fs::read_to_string(binary.with_extension("log")).unwrap_or_default();
    log.split(CALL_END)
        .filter(|call| !call.is_empty())
        .map(|call| {
            call.split(ARG_END)
                .filter(|arg| !arg.is_empty())
                .map(str::to_string)
                .collect()
        })
        .collect()
}

impl Rig {
    fn herdr() -> Self {
        let fake = fake_herdr();
        let runtime = create_herdr(HerdrOptions {
            binary: text(&fake.binary),
            session: None,
            env: vec![("FAKE_HERDR_DIR".to_string(), text(&fake.dir))],
        });
        Self {
            backend: Backend::Herdr(fake),
            runtime: Rc::new(runtime),
            cwd: temp_dir(),
        }
    }

    fn hc() -> Option<Self> {
        let core = IsolatedHc::start()?;
        core.install_agent(KIND);
        let notifier = install_recorder(&core.root, "osascript");
        let app = install_recorder(&core.root, "herdr-app");
        let runtime = create_hc(HcOptions {
            health: None,
            binary: text(&core.binary),
            env: core.env(),
            notifier: text(&notifier),
            app: Some(text(&app)),
        });
        Some(Self {
            backend: Backend::Hc {
                core,
                notifier,
                app,
            },
            runtime: Rc::new(runtime),
            cwd: temp_dir(),
        })
    }

    fn fake() -> Self {
        let fake = Rc::new(FakeRuntime::new());
        let runtime: Rc<dyn PaneRuntime> = Rc::clone(&fake) as Rc<dyn PaneRuntime>;
        Self {
            backend: Backend::Fake(fake),
            runtime,
            cwd: temp_dir(),
        }
    }

    fn cwd(&self) -> String {
        text(self.cwd.path())
    }

    fn agent_env(&self, mode: AgentMode) -> Vec<(String, String)> {
        match (&self.backend, mode) {
            (Backend::Herdr(fake), AgentMode::StartBlocked) => {
                fake.set("start-mode.json", &json!({"mode": "blocked"}));
                Vec::new()
            }
            (Backend::Herdr(fake), AgentMode::ResetStall) => {
                fake.set("reset-mode.json", &json!({"mode": "stall"}));
                Vec::new()
            }
            (Backend::Hc { .. } | Backend::Fake(_), AgentMode::StartBlocked) => {
                pairs(&[("FAKE_AGENT_START", "blocked")])
            }
            (Backend::Hc { .. } | Backend::Fake(_), AgentMode::ResetStall) => {
                pairs(&[("FAKE_AGENT_RESET", "stall")])
            }
        }
    }

    fn refuse_next_start_as_busy(&self) {
        match &self.backend {
            Backend::Herdr(fake) => fake.set("start-busy.json", &json!({"remaining": 1})),
            Backend::Fake(fake) => fake.refuse_next_start_as_busy(),
            Backend::Hc { .. } => {}
        }
    }

    fn notified(&self) -> Vec<(String, String)> {
        match &self.backend {
            Backend::Herdr(fake) => fake
                .notifications()
                .iter()
                .map(|entry| {
                    (
                        entry["title"].as_str().unwrap_or("").to_string(),
                        entry["body"].as_str().unwrap_or("").to_string(),
                    )
                })
                .collect(),
            Backend::Hc { notifier, .. } => recorded(notifier)
                .into_iter()
                .map(|args| (args[7].clone(), args[8].clone()))
                .collect(),
            Backend::Fake(fake) => fake.notifications(),
        }
    }

    fn focused(&self) -> Vec<String> {
        match &self.backend {
            Backend::Herdr(fake) => fake.focused(),
            Backend::Hc { app, .. } => recorded(app)
                .into_iter()
                .map(|args| {
                    assert_eq!(args[..2], ["do".to_string(), "agent.focus".to_string()]);
                    let target: Value = serde_json::from_str(&args[2]).expect("focus json");
                    target["terminal"].as_str().expect("terminal").to_string()
                })
                .collect(),
            Backend::Fake(fake) => fake.focused(),
        }
    }

    fn token(&self, pane: &str, token: &str) -> Option<String> {
        match &self.backend {
            Backend::Herdr(fake) => fake
                .metadata()
                .iter()
                .rev()
                .find(|entry| entry["pane"] == pane)
                .and_then(|entry| entry["tokens"][token].as_str())
                .map(str::to_string),
            Backend::Hc { core, .. } => {
                let label = format!("fleet.{}", token.trim_start_matches("fleet_"));
                core.get(pane)["labels"][label].as_str().map(str::to_string)
            }
            Backend::Fake(fake) => fake.token(pane, token),
        }
    }

    fn displayed(&self, pane: &str) -> Option<String> {
        match &self.backend {
            Backend::Herdr(fake) => fake
                .metadata()
                .iter()
                .rev()
                .find(|entry| entry["pane"] == pane)
                .and_then(|entry| entry["displayAgent"].as_str())
                .map(str::to_string),
            Backend::Hc { core, .. } => core.get(pane)["labels"]["fleet.display"]
                .as_str()
                .map(str::to_string),
            Backend::Fake(fake) => fake.displayed(pane),
        }
    }

    async fn create(&self, label: &str, env: &[(String, String)]) -> WorkspaceCreated {
        self.runtime
            .workspace_create(&self.cwd(), label, env)
            .await
            .expect("workspace create")
    }

    async fn start_in(&self, pane: &str) -> Result<AgentInfo, RuntimeError> {
        self.runtime
            .agent_start(AgentStart {
                name: AGENT,
                kind: KIND,
                pane_id: pane,
                timeout_ms: Some(START_TIMEOUT_MS),
                args: &["--model".to_string(), "m1".to_string()],
            })
            .await
    }

    async fn open_with_agent(
        &self,
        workspace_id: Option<&str>,
        name: &str,
    ) -> (WorkspaceCreated, AgentInfo) {
        let args = ["--model".to_string(), "m1".to_string()];
        let created = self
            .runtime
            .agent_pane(AgentPane {
                workspace_id,
                cwd: &self.cwd(),
                label: "fleet:a",
                env: &[],
                name,
                kind: KIND,
                args: &args,
            })
            .await
            .expect("agent pane");
        let info = self
            .runtime
            .agent_start(AgentStart {
                name,
                kind: KIND,
                pane_id: &created.pane_id,
                timeout_ms: Some(START_TIMEOUT_MS),
                args: &args,
            })
            .await
            .expect("agent start");
        (created, info)
    }

    async fn started(&self, env: &[(String, String)]) -> (WorkspaceCreated, AgentInfo) {
        let created = self.create("fleet:a", env).await;
        let info = self.start_in(&created.pane_id).await.expect("agent start");
        (created, info)
    }

    async fn prompt(&self, prompt: &str) -> Result<AgentStatus, RuntimeError> {
        self.runtime
            .agent_prompt(
                AGENT,
                prompt,
                PromptOptions {
                    timeout_ms: PROMPT_TIMEOUT_MS,
                    wait: true,
                },
            )
            .await
    }

    async fn recent(&self, target: &str) -> String {
        self.runtime
            .agent_read(
                target,
                ReadOptions {
                    source: ReadSource::Recent,
                    lines: 50,
                    ansi: false,
                },
            )
            .await
            .expect("read")
    }

    async fn status(&self) -> Option<AgentStatus> {
        self.runtime
            .agent_get(AGENT)
            .await
            .expect("agent get")
            .map(|info| info.status)
    }

    async fn settles(&self, wanted: Option<AgentStatus>) {
        let deadline = Instant::now() + SETTLE_TIMEOUT;
        loop {
            let status = self.status().await;
            if status == wanted {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "agent status {status:?}, wanted {wanted:?}"
            );
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
}

fn code<T: std::fmt::Debug>(result: Result<T, RuntimeError>) -> String {
    result.expect_err("expected a RuntimeError").code
}

async fn starts_an_agent_inside_the_pane_shell(rig: Rig) {
    let (created, info) = rig.started(&[]).await;
    assert_eq!(info.name.as_deref(), Some(AGENT));
    assert_eq!(info.status, AgentStatus::Idle);
    assert_eq!(info.pane_id, created.pane_id);
    assert_eq!(info.workspace_id, created.workspace_id);
    assert_eq!(info.cwd.as_deref(), Some(rig.cwd().as_str()));
    let processes = rig
        .runtime
        .pane_process_info(&created.pane_id)
        .await
        .expect("process info");
    let shell = processes.shell_pid.expect("shell pid");
    assert!(processes.foreground_process_group_id.is_some());
    assert_ne!(processes.foreground_process_group_id, Some(shell));
}

async fn opens_a_pane_with_its_agent(rig: Rig) {
    let (first, info) = rig.open_with_agent(None, AGENT).await;
    assert_eq!(info.name.as_deref(), Some(AGENT));
    assert_eq!(info.status, AgentStatus::Idle);
    assert_eq!(info.pane_id, first.pane_id);
    let processes = rig
        .runtime
        .pane_process_info(&first.pane_id)
        .await
        .expect("process info");
    assert_ne!(processes.foreground_process_group_id, processes.shell_pid);
    assert_eq!(
        rig.prompt("reply pong-43").await.expect("prompt"),
        AgentStatus::Idle
    );
    assert!(rig.recent(AGENT).await.contains("pong-43"));

    let (second, info) = rig
        .open_with_agent(Some(&first.workspace_id), "fleet-beside")
        .await;
    assert_eq!(second.workspace_id, first.workspace_id);
    assert_ne!(second.pane_id, first.pane_id);
    assert_eq!(info.name.as_deref(), Some("fleet-beside"));

    assert_eq!(rig.prompt("exit").await.expect("prompt"), AgentStatus::Done);
    rig.settles(None).await;
    let panes = rig
        .runtime
        .pane_list(&first.workspace_id)
        .await
        .expect("panes");
    assert_eq!(panes.len(), 2, "the shell outlives its agent");
    let restarted = rig.start_in(&first.pane_id).await.expect("start again");
    assert_eq!(restarted.pane_id, first.pane_id);
}

async fn finds_the_agent_by_name_and_by_pane(rig: Rig) {
    let (created, _) = rig.started(&[]).await;
    for target in [AGENT, created.pane_id.as_str()] {
        let found = rig
            .runtime
            .agent_get(target)
            .await
            .expect("get")
            .expect("found");
        assert_eq!(found.name.as_deref(), Some(AGENT));
        assert_eq!(found.pane_id, created.pane_id);
    }
    assert_eq!(rig.runtime.agent_get("nobody").await.expect("get"), None);
}

async fn prompts_and_reads_the_reply(rig: Rig) {
    let (created, _) = rig.started(&[]).await;
    assert_eq!(
        rig.prompt("reply pong-42").await.expect("prompt"),
        AgentStatus::Idle
    );
    assert!(rig.recent(AGENT).await.contains("pong-42"));
    assert!(rig.recent(&created.pane_id).await.contains("pong-42"));
}

async fn refuses_a_prompt_while_the_agent_is_blocked(rig: Rig) {
    rig.started(&[]).await;
    assert_eq!(
        rig.prompt("block").await.expect("prompt"),
        AgentStatus::Blocked
    );
    assert_eq!(rig.status().await, Some(AgentStatus::Blocked));
    assert_eq!(code(rig.prompt("reply late").await), "agent_blocked");
}

async fn interrupts_work_with_escape(rig: Rig) {
    rig.started(&[]).await;
    rig.runtime
        .agent_prompt(
            AGENT,
            "work 60000",
            PromptOptions {
                timeout_ms: PROMPT_TIMEOUT_MS,
                wait: false,
            },
        )
        .await
        .expect("prompt");
    rig.settles(Some(AgentStatus::Working)).await;
    rig.runtime
        .agent_send_keys(AGENT, &["esc".to_string()])
        .await
        .expect("esc");
    rig.settles(Some(AgentStatus::Idle)).await;
    assert!(rig.recent(AGENT).await.contains("interrupted"));
}

async fn lists_workspaces_tabs_and_panes(rig: Rig) {
    let (created, _) = rig.started(&[]).await;
    let label = |workspaces: Vec<WorkspaceEntry>| {
        workspaces
            .into_iter()
            .find(|entry| entry.workspace_id == created.workspace_id)
            .map(|entry| entry.label)
    };
    assert_eq!(
        label(rig.runtime.workspace_list().await.expect("workspaces")).as_deref(),
        Some("fleet:a")
    );
    // A renamed tab keeps its workspace's label, and a tab opened after the
    // rename takes the workspace's label, not the new tab name.
    rig.runtime
        .tab_rename(&created.tab_id, "coordinator")
        .await
        .expect("tab rename");
    if let Backend::Hc { core, .. } = &rig.backend {
        assert_eq!(
            core.get(&created.pane_id)["labels"]["fleet.label"],
            "coordinator"
        );
    }
    assert_eq!(
        label(rig.runtime.workspace_list().await.expect("workspaces")).as_deref(),
        Some("fleet:a")
    );
    let tab = rig
        .runtime
        .tab_create(&created.workspace_id, &rig.cwd(), "fleet:extra", &[])
        .await
        .expect("tab create");
    assert_eq!(tab.workspace_id, created.workspace_id);
    let panes = rig
        .runtime
        .pane_list(&created.workspace_id)
        .await
        .expect("panes");
    let agent_of = |pane: &str| {
        panes
            .iter()
            .find(|entry| entry.pane_id == pane)
            .unwrap_or_else(|| panic!("pane {pane} listed"))
            .agent
            .clone()
    };
    assert_eq!(agent_of(&created.pane_id).as_deref(), Some(KIND));
    assert_eq!(agent_of(&tab.pane_id), None);
    rig.runtime
        .pane_close(&created.pane_id)
        .await
        .expect("pane close");
    assert_eq!(
        label(rig.runtime.workspace_list().await.expect("workspaces")).as_deref(),
        Some("fleet:a")
    );
    assert_eq!(
        code(rig.runtime.tab_create("w-none", &rig.cwd(), "x", &[]).await),
        "workspace_not_found"
    );
}

async fn forgets_an_agent_that_exits(rig: Rig) {
    let (created, _) = rig.started(&[]).await;
    assert_eq!(rig.prompt("exit").await.expect("prompt"), AgentStatus::Done);
    rig.settles(None).await;
    let panes = rig
        .runtime
        .pane_list(&created.workspace_id)
        .await
        .expect("panes");
    assert_eq!(panes.len(), 1);
    assert_eq!(code(rig.prompt("reply gone").await), "agent_not_found");
}

async fn closes_panes_and_workspaces(rig: Rig) {
    let (created, _) = rig.started(&[]).await;
    let tab = rig
        .runtime
        .tab_create(&created.workspace_id, &rig.cwd(), "fleet:extra", &[])
        .await
        .expect("tab create");
    rig.runtime.tab_close(&tab.tab_id).await.expect("tab close");
    assert_eq!(
        code(rig.runtime.pane_close(&tab.pane_id).await),
        "pane_not_found"
    );
    rig.runtime
        .workspace_close(&created.workspace_id)
        .await
        .expect("workspace close");
    assert_eq!(rig.runtime.agent_get(AGENT).await.expect("get"), None);
    let workspaces = rig.runtime.workspace_list().await.expect("workspaces");
    assert!(
        workspaces
            .iter()
            .all(|entry| entry.workspace_id != created.workspace_id)
    );
    assert_eq!(
        code(rig.runtime.pane_process_info(&created.pane_id).await),
        "pane_not_found"
    );
}

async fn refuses_to_start_in_a_busy_pane(rig: Rig) {
    let (created, _) = rig.started(&[]).await;
    rig.refuse_next_start_as_busy();
    assert_eq!(
        code(rig.start_in(&created.pane_id).await),
        "agent_pane_busy"
    );
}

async fn reports_an_agent_blocked_at_start(rig: Rig) {
    let env = rig.agent_env(AgentMode::StartBlocked);
    let created = rig.create("fleet:a", &env).await;
    assert_eq!(
        code(rig.start_in(&created.pane_id).await),
        "agent_not_ready"
    );
    if matches!(rig.backend, Backend::Fake(_)) {
        assert_eq!(rig.status().await, Some(AgentStatus::Blocked));
    }
}

async fn reports_a_reset_that_never_starts(rig: Rig) {
    let env = rig.agent_env(AgentMode::ResetStall);
    rig.started(&env).await;
    assert_eq!(code(rig.prompt("/clear").await), "agent_prompt_stalled");
}

async fn notifies_focuses_and_reports_metadata(rig: Rig) {
    let (created, _) = rig.started(&[]).await;
    rig.runtime
        .notification_show("-fleet: blocked", "a body", Sound::Request)
        .await
        .expect("notify");
    assert_eq!(
        rig.notified(),
        vec![("-fleet: blocked".to_string(), "a body".to_string())]
    );
    rig.runtime
        .agent_focus(&created.pane_id)
        .await
        .expect("focus");
    assert_eq!(rig.focused(), vec![created.pane_id.clone()]);
    let tokens = pairs(&[("fleet_state", "needs you")]);
    rig.runtime
        .pane_report_metadata(
            &created.pane_id,
            MetadataReport {
                source: "fleet",
                seq: 1,
                ttl_ms: 60_000,
                agent: KIND,
                display_agent: "fix login",
                tokens: &tokens,
            },
        )
        .await
        .expect("metadata");
    assert_eq!(
        rig.displayed(&created.pane_id).as_deref(),
        Some("fix login")
    );
    assert_eq!(
        rig.token(&created.pane_id, "fleet_state").as_deref(),
        Some("needs you")
    );
}

macro_rules! contract {
    ($($scenario:ident),* $(,)?) => {
        mod on_herdr {
            $(
                #[tokio::test(flavor = "current_thread")]
                async fn $scenario() {
                    super::$scenario(super::Rig::herdr()).await;
                }
            )*
        }
        mod on_hc {
            $(
                #[tokio::test(flavor = "current_thread")]
                async fn $scenario() {
                    if let Some(rig) = super::Rig::hc() {
                        super::$scenario(rig).await;
                    }
                }
            )*
        }
        mod on_fake {
            $(
                #[tokio::test(flavor = "current_thread")]
                async fn $scenario() {
                    super::$scenario(super::Rig::fake()).await;
                }
            )*
        }
    };
}

contract!(
    starts_an_agent_inside_the_pane_shell,
    opens_a_pane_with_its_agent,
    finds_the_agent_by_name_and_by_pane,
    prompts_and_reads_the_reply,
    refuses_a_prompt_while_the_agent_is_blocked,
    interrupts_work_with_escape,
    lists_workspaces_tabs_and_panes,
    forgets_an_agent_that_exits,
    closes_panes_and_workspaces,
    refuses_to_start_in_a_busy_pane,
    reports_an_agent_blocked_at_start,
    reports_a_reset_that_never_starts,
    notifies_focuses_and_reports_metadata,
);

#[tokio::test(flavor = "current_thread")]
async fn fake_runtime_limits_recent_reads_to_output_lines() {
    let rig = Rig::fake();
    rig.started(&[]).await;
    rig.prompt("reply first\nsecond").await.expect("prompt");
    let reply = rig
        .runtime
        .agent_read(
            AGENT,
            ReadOptions {
                source: ReadSource::Recent,
                lines: 1,
                ansi: false,
            },
        )
        .await
        .expect("read");
    assert_eq!(reply, "second");
}

fn hc_core(rig: &Rig) -> &IsolatedHc {
    match &rig.backend {
        Backend::Hc { core, .. } => core,
        Backend::Herdr(_) | Backend::Fake(_) => unreachable!("an hc rig"),
    }
}

#[tokio::test(flavor = "current_thread")]
async fn fake_runtime_resolves_pane_ids_before_agent_names() {
    let rig = Rig::fake();
    let shell = rig.create("fleet:shell", &[]).await;
    let agent_pane = rig.create("fleet:agent", &[]).await;
    rig.runtime
        .agent_start(AgentStart {
            name: &shell.pane_id,
            kind: KIND,
            pane_id: &agent_pane.pane_id,
            timeout_ms: None,
            args: &[],
        })
        .await
        .expect("start named agent");

    assert_eq!(rig.runtime.agent_get(&shell.pane_id).await.unwrap(), None);
}

#[tokio::test(flavor = "current_thread")]
async fn fake_runtime_reads_shell_panes_and_keeps_their_output() {
    let rig = Rig::fake();
    let shell = rig.create("fleet:shell", &[]).await;
    assert_eq!(rig.recent(&shell.pane_id).await, "");

    rig.start_in(&shell.pane_id).await.expect("agent start");
    rig.prompt("reply pane output").await.expect("prompt");
    rig.prompt("exit").await.expect("agent exit");
    assert_eq!(rig.recent(&shell.pane_id).await, "pane output");
}

#[tokio::test(flavor = "current_thread")]
async fn observes_a_real_running_and_ended_agent_from_the_full_list_on_hc() {
    let Some(rig) = Rig::hc() else {
        return;
    };
    let (created, info) = rig.started(&[]).await;
    let observations = rig
        .runtime
        .observe_panes()
        .await
        .expect("valid terminal list")
        .unwrap();
    let observed = observations
        .iter()
        .find(|p| p.pane_id == created.pane_id)
        .unwrap();
    let shell_pid = hc_core(&rig).get(&created.pane_id)["pid"]
        .as_i64()
        .expect("live shell pid");
    assert_eq!(observed.shell_pid, Some(shell_pid));
    assert_eq!(observed.status, Some(info.status));
    assert_eq!(
        rig.prompt("exit").await.expect("agent exit"),
        AgentStatus::Done
    );
    rig.settles(None).await;
    let observations = rig
        .runtime
        .observe_panes()
        .await
        .expect("valid ended list")
        .unwrap();
    let observed = observations
        .iter()
        .find(|p| p.pane_id == created.pane_id)
        .unwrap();
    assert_eq!(observed.status, None);
    rig.runtime.shutdown().await;
}

// it: fails a start on hc as soon as the typed command exits before its status report, not at the timeout
#[tokio::test(flavor = "current_thread")]
async fn fails_a_start_whose_command_exits_before_reporting_on_hc() {
    let Some(rig) = Rig::hc() else {
        return;
    };
    let agent = hc_core(&rig).bin().join(KIND);
    fs::write(
        &agent,
        "#!/bin/sh\nsleep 0.5\necho 'geder: E_PREFLIGHT: sp2' >&2\nexit 1\n",
    )
    .expect("write exiting agent");
    fs::set_permissions(&agent, fs::Permissions::from_mode(0o755)).expect("chmod agent");
    let created = rig.create("fleet:a", &[]).await;
    let began = Instant::now();
    let error = rig.start_in(&created.pane_id).await.expect_err("start");
    assert_eq!(error.code, runtime_code::AGENT_EXITED);
    assert!(
        began.elapsed() < Duration::from_millis(START_TIMEOUT_MS / 2),
        "the start waited {:?}",
        began.elapsed()
    );
    assert!(rig.recent(&created.pane_id).await.contains("E_PREFLIGHT"));
}

async fn runs_sleep(core: &IsolatedHc, pane: &str) {
    core.cli(&["send", "--json", "--force", pane, "sleep 30"])
        .expect("hc send");
    let deadline = Instant::now() + SETTLE_TIMEOUT;
    while core.get(pane)["foreground"]["name"] != "sleep" {
        assert!(Instant::now() < deadline, "sleep never came in front");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

// it: finds a terminal by its address on hc even when another running terminal carries that address as its agent label
#[tokio::test(flavor = "current_thread")]
async fn finds_a_terminal_by_its_address_over_a_label_that_claims_it_on_hc() {
    let Some(rig) = Rig::hc() else {
        return;
    };
    let core = hc_core(&rig);
    let (created, _) = rig.started(&[]).await;
    let other = rig.create("fleet:b", &[]).await;
    let claim = format!("fleet.agent={}", created.pane_id);
    core.cli(&["label", "--json", &other.pane_id, &claim])
        .expect("hc label");
    runs_sleep(core, &other.pane_id).await;
    let found = rig
        .runtime
        .agent_get(&created.pane_id)
        .await
        .expect("get")
        .expect("found");
    assert_eq!(found.pane_id, created.pane_id);
    assert_eq!(found.name.as_deref(), Some(AGENT));
}

// it: keeps an ended agent ended on hc when another program runs in its terminal
#[tokio::test(flavor = "current_thread")]
async fn keeps_an_ended_agent_ended_when_another_program_runs_in_its_terminal_on_hc() {
    let Some(rig) = Rig::hc() else {
        return;
    };
    let core = hc_core(&rig);
    let (created, _) = rig.started(&[]).await;
    let terminal = core.get(&created.pane_id);
    assert_eq!(
        terminal["labels"]["fleet.pid"].as_str(),
        terminal["foreground"]["pid"]
            .as_i64()
            .map(|pid| pid.to_string())
            .as_deref()
    );
    assert_eq!(rig.prompt("exit").await.expect("prompt"), AgentStatus::Done);
    rig.settles(None).await;
    runs_sleep(core, &created.pane_id).await;
    assert_eq!(rig.runtime.agent_get(AGENT).await.expect("get"), None);
    assert_eq!(
        rig.runtime.agent_get(&created.pane_id).await.expect("get"),
        None
    );
    let panes = rig
        .runtime
        .pane_list(&created.workspace_id)
        .await
        .expect("panes");
    assert_eq!(panes[0].agent, None);
}

// it: lists a workspace on hc by its own label through a second tab once its first terminal is gone
#[tokio::test(flavor = "current_thread")]
async fn lists_a_workspace_by_its_label_through_a_second_tab_on_hc() {
    let Some(rig) = Rig::hc() else {
        return;
    };
    let (created, _) = rig.started(&[]).await;
    rig.runtime
        .tab_rename(&created.tab_id, "coordinator")
        .await
        .expect("tab rename");
    assert_eq!(
        hc_core(&rig).get(&created.pane_id)["labels"]["fleet.label"],
        "coordinator"
    );
    rig.runtime
        .tab_create(&created.workspace_id, &rig.cwd(), "fleet:extra", &[])
        .await
        .expect("tab create");
    rig.runtime
        .pane_close(&created.pane_id)
        .await
        .expect("pane close");
    let workspaces = rig.runtime.workspace_list().await.expect("workspaces");
    let listed = workspaces
        .iter()
        .find(|entry| entry.workspace_id == created.workspace_id)
        .expect("workspace listed");
    assert_eq!(listed.label, "fleet:a");
}

// it: lists a workspace opened before fleet.space by its tab label on hc, and its later tabs inherit it
#[tokio::test(flavor = "current_thread")]
async fn lists_a_workspace_opened_before_its_space_label_on_hc() {
    let Some(rig) = Rig::hc() else {
        return;
    };
    let core = hc_core(&rig);
    let (created, _) = rig.started(&[]).await;
    core.cli(&["label", "--json", &created.pane_id, "fleet.space="])
        .expect("hc label");
    let label = || async {
        rig.runtime
            .workspace_list()
            .await
            .expect("workspaces")
            .into_iter()
            .find(|entry| entry.workspace_id == created.workspace_id)
            .map(|entry| entry.label)
    };
    assert_eq!(label().await.as_deref(), Some("fleet:a"));
    let tab = rig
        .runtime
        .tab_create(&created.workspace_id, &rig.cwd(), "fleet:extra", &[])
        .await
        .expect("tab create");
    assert_eq!(core.get(&tab.pane_id)["labels"]["fleet.space"], "fleet:a");
    // The older terminal's renamed tab label gives way to the newer one's space.
    rig.runtime
        .tab_rename(&created.tab_id, "coordinator")
        .await
        .expect("tab rename");
    assert_eq!(
        core.get(&created.pane_id)["labels"]["fleet.label"],
        "coordinator"
    );
    assert_eq!(label().await.as_deref(), Some("fleet:a"));
    let second = rig
        .runtime
        .tab_create(&created.workspace_id, &rig.cwd(), "fleet:second", &[])
        .await
        .expect("tab create");
    assert_eq!(core.get(&second.tab_id)["labels"]["fleet.space"], "fleet:a");
    rig.runtime
        .pane_close(&created.pane_id)
        .await
        .expect("pane close");
    assert_eq!(label().await.as_deref(), Some("fleet:a"));
}

// it: lists an older workspace by its oldest terminal's tab label alone on hc
#[tokio::test(flavor = "current_thread")]
async fn lists_an_older_workspace_by_its_oldest_terminal_on_hc() {
    let Some(rig) = Rig::hc() else {
        return;
    };
    let core = hc_core(&rig);
    let (created, _) = rig.started(&[]).await;
    let tab = rig
        .runtime
        .tab_create(&created.workspace_id, &rig.cwd(), "fleet:extra", &[])
        .await
        .expect("tab create");
    for (pane, labels) in [
        (&created.pane_id, &["fleet.space=", "fleet.label="][..]),
        (&tab.pane_id, &["fleet.space="][..]),
    ] {
        let mut args = vec!["label", "--json", pane.as_str()];
        args.extend(labels);
        core.cli(&args).expect("hc label");
    }
    let listed = rig
        .runtime
        .workspace_list()
        .await
        .expect("workspaces")
        .into_iter()
        .find(|entry| entry.workspace_id == created.workspace_id)
        .map(|entry| entry.label);
    assert_eq!(listed.as_deref(), Some(""));
}

// it: an hc client takes the tested range, warns on a newer 0.1 patch and refuses the rest
#[test]
fn an_hc_client_takes_the_tested_range_and_refuses_other_series() {
    let herdr: Rc<dyn PaneRuntime> = Rc::new(create_hc(HcOptions::default()));
    assert_eq!(herdr.untested_version("0.1.0"), None);
    assert_eq!(herdr.untested_version("0.1.17"), None);
    assert!(!hc_newer_than_tested("0.1.17"));
    assert_eq!(herdr.untested_version("0.1.18"), None);
    assert!(hc_newer_than_tested("0.1.18"));
    assert!(hc_newer_than_tested("0.1.200"));
    assert!(hc_newer_than_tested("0.1.99999999999999999999999"));
    assert_eq!(
        herdr.untested_version("0.2.0").as_deref(),
        Some("hc 0.2.0 is outside the tested range 0.1.0 to 0.1.17")
    );
    assert_eq!(
        herdr.untested_version("1.0.0").as_deref(),
        Some("hc 1.0.0 is outside the tested range 0.1.0 to 0.1.17")
    );
    assert!(!hc_newer_than_tested("0.2.0"));
}

#[tokio::test(flavor = "current_thread")]
async fn herdr_and_hc_advertise_configured_capabilities() {
    let dir = temp_dir();
    let hc_recorder = install_recorder(dir.path(), "hc");
    let herdr: Rc<dyn PaneRuntime> = Rc::new(create_herdr(HerdrOptions::default()));
    assert_eq!(herdr.name(), "herdr");
    assert_eq!(
        herdr.capabilities(),
        Capabilities {
            focus: true,
            notify: true,
            metadata: true,
            identity: Identity::Reported,
        }
    );

    let hc_with_app: Rc<dyn PaneRuntime> = Rc::new(create_hc(HcOptions {
        app: Some("/usr/local/bin/herdr-app".to_string()),
        ..Default::default()
    }));
    assert_eq!(hc_with_app.name(), "hc");
    assert_eq!(
        hc_with_app.capabilities(),
        Capabilities {
            focus: true,
            notify: true,
            metadata: true,
            identity: Identity::Reported,
        }
    );

    let hc_without_app: Rc<dyn PaneRuntime> = Rc::new(create_hc(HcOptions {
        binary: text(&hc_recorder),
        app: None,
        ..Default::default()
    }));
    assert_eq!(
        hc_without_app.capabilities(),
        Capabilities {
            focus: false,
            notify: true,
            metadata: true,
            identity: Identity::Reported,
        }
    );
    let error = hc_without_app
        .agent_focus("p1")
        .await
        .expect_err("hc without app refuses focus");
    assert_eq!(error.code, "focus_unavailable");
    assert_eq!(
        error.message,
        "focus needs the herdr app: set [binaries] herdr-app in fleet.toml"
    );
    assert!(
        recorded(&hc_recorder).is_empty(),
        "focus refusal must not contact the hc host"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn fake_runtime_with_focus_disabled_reports_unsupported_naming_runtime() {
    let fake = Rc::new(
        FakeRuntime::new()
            .with_name("custom-fake")
            .with_capabilities(Capabilities {
                focus: false,
                notify: true,
                metadata: true,
                identity: Identity::Reported,
            }),
    );
    assert!(!fake.capabilities().focus);
    let error = fake
        .agent_focus("p1")
        .await
        .expect_err("focus disabled must fail");
    assert_eq!(error.code, runtime_code::UNSUPPORTED);
    assert!(
        error.message.contains("custom-fake"),
        "expected runtime name in error: {}",
        error.message
    );
    assert_eq!(fake.focus_calls(), 0);
}

#[tokio::test(flavor = "current_thread")]
async fn fake_runtime_with_notifications_disabled_does_not_record_them() {
    let fake = FakeRuntime::new();
    let capabilities = Capabilities {
        notify: false,
        ..fake.capabilities()
    };
    let fake = fake.with_capabilities(capabilities);
    let plain = fake
        .notification_show("Title", "Body", Sound::Request)
        .await;
    let headed = fake
        .notification_show_with_heading(
            "Title",
            "Body",
            Sound::Request,
            Some(("Fleet", "Agent")),
            None,
        )
        .await;
    for result in [plain, headed] {
        let error = result.expect_err("notifications disabled must fail");
        assert_eq!(error.code, runtime_code::UNSUPPORTED);
        assert_eq!(error.message, "fake does not support notify");
    }
    assert!(fake.notifications().is_empty());
}
