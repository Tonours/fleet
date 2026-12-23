mod common;
#[path = "common/fixtures.rs"]
mod fixtures;
#[path = "common/hc.rs"]
mod hc;
#[path = "common/platform.rs"]
mod platform;

use common::support::{Setup, call, run};
use common::{FleetFixture, temp_dir, text, write_fleet};
use fixtures::raw_rows;
use fleet::config::schema::{HarnessKind, HarnessProfile};
use fleet::daemon::adversary_tab::{self, AdversaryLog};
use fleet::daemon::daemon::{Daemon, DaemonOptions, start_daemon};
use fleet::daemon::panes::{PanePromptResult, PaneRequest, PaneStartResult, PaneStatus};
use fleet::runtime::hc::{HcOptions, create_hc, terminal_name};
use fleet::runtime::{AgentStatus, MetadataReport, PaneRuntime};
use hc::IsolatedHc;
use platform::{node_path, wait_for};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;
use tempfile::TempDir;

struct Rig {
    core: IsolatedHc,
    setup: Setup,
    lines: Rc<RefCell<Vec<String>>>,
    cwd: TempDir,
}

impl Rig {
    fn start() -> Option<Self> {
        let core = IsolatedHc::start()?;
        let claude = core.install_agent("claude");
        let pi = core.install_agent("pi");
        let fleet = write_fleet(FleetFixture {
            toml: Some(format!(
                "timezone = \"Europe/Paris\"\nruntime = \"hc\"\n[binaries]\nnode = \"{}\"\nherdr = \"/usr/bin/false\"\nhc = \"{}\"\nclaude = \"{}\"\npi = \"{}\"\n",
                node_path().display(),
                core.binary.display(),
                claude.display(),
                pi.display()
            )),
            agents: None,
            projects: None,
        });
        Some(Self {
            core,
            setup: Setup::with_fleet(fleet),
            lines: Rc::default(),
            cwd: temp_dir(),
        })
    }

    fn options(&self) -> DaemonOptions {
        let mut options = self.setup.options();
        let sink = Rc::clone(&self.lines);
        options.log = Some(Rc::new(move |line: &str| {
            sink.borrow_mut().push(line.to_string())
        }));
        options.environment = Some(self.core.env());
        options.runtime.hc_env = self.core.env();
        options.runtime.notifier = Some("/usr/bin/true".to_string());
        options
    }

    fn any_line(&self, part: &str) -> bool {
        self.lines.borrow().iter().any(|line| line.contains(part))
    }

    fn row(&self, id: &str) -> Value {
        Value::Object(
            raw_rows(
                &self.setup.data_dir(),
                "SELECT * FROM sessions WHERE id = ?",
                &[&id],
            )
            .into_iter()
            .next()
            .expect("session row"),
        )
    }

    fn request(&self, name: &str) -> PaneRequest {
        PaneRequest {
            label: Default::default(),
            name: name.into(),
            harness: HarnessProfile {
                kind: HarnessKind::Claude,
                model: Some("m1".into()),
                args: None,
                context_limit: None,
            },
            cwd: text(self.cwd.path()),
            timeout_ms: Some(15_000),
            agent: None,
            thread: None,
        }
    }

    async fn owner(&self, method: &str) -> Value {
        call(&self.setup.socket(), json!({ "method": method })).await
    }

    fn terminals(&self) -> Vec<Value> {
        self.core.cli(&["ls", "--json", "--all"]).expect("hc ls")["terminals"]
            .as_array()
            .cloned()
            .unwrap_or_default()
    }
}

async fn started(daemon: &Daemon, rig: &Rig, name: &str) -> String {
    match daemon
        .start_pane_session(rig.request(name))
        .await
        .expect("start")
    {
        PaneStartResult::Started { session_id } => session_id,
        other => panic!("not started: {other:?}; log: {:?}", rig.lines.borrow()),
    }
}

async fn recent(daemon: &Daemon, id: &str) -> String {
    daemon
        .read_pane_session(id, "recent", 20)
        .await
        .expect("read")
}

#[test]
fn names_hc_terminals_from_fleet_labels() {
    assert_eq!(terminal_name("fleet:fleet/hc-backend"), "fleet-hc-backend");
    assert_eq!(terminal_name("fleet:Fix Login!"), "fix-login");
    assert_eq!(terminal_name("fleet:t7"), "f-t7");
    assert_eq!(terminal_name("fleet:t4q"), "f-t4q");
    assert_eq!(terminal_name("fleet:t1c6"), "f-t1c6");
    assert_eq!(terminal_name("fleet:tests"), "tests");
    assert_eq!(terminal_name("fleet:"), "fleet");
    assert_eq!(terminal_name("fleet:---"), "fleet");
    let long = terminal_name(&format!("fleet:{}", "a".repeat(80)));
    assert_eq!(long.len(), 32);
}

#[test]
fn drives_a_pane_session_through_its_life_on_hc() {
    run(async {
        let Some(rig) = Rig::start() else {
            return;
        };
        let daemon = Rc::new(start_daemon(rig.options()).await.expect("daemon"));
        let id = started(&daemon, &rig, "ship-it").await;
        let row = rig.row(&id);
        assert_eq!(row["kind"], "pane");
        let pane = row["pane_id"].as_str().expect("pane id").to_string();
        let terminal = rig.core.get(&pane);
        assert_eq!(
            row["pid"], terminal["pid"],
            "the session records the pane shell"
        );
        assert!(row["pid_started_at_ms"].as_f64().is_some());
        assert_eq!(terminal["name"], "ship-it");
        assert_eq!(terminal["labels"]["fleet.agent"], "ship-it");
        assert_eq!(
            daemon.pane_session_state(&id).await.expect("state"),
            PaneStatus::Agent(AgentStatus::Idle)
        );

        assert_eq!(
            daemon
                .prompt_pane_session(&id, "reply e2e-ok", 20_000, true)
                .await
                .expect("prompt"),
            PanePromptResult::Settled {
                status: AgentStatus::Idle
            }
        );
        assert!(recent(&daemon, &id).await.contains("e2e-ok"));
        assert_ne!(std::env::var("FLEET_SESSION_ID").ok(), Some(id.clone()));
        for (name, wanted) in [
            ("FLEET_SESSION_ID", id.clone()),
            ("FLEET_SOCKET", text(&rig.setup.socket())),
        ] {
            daemon
                .prompt_pane_session(&id, &format!("env {name}"), 20_000, true)
                .await
                .expect("prompt env");
            let screen = recent(&daemon, &id).await;
            assert!(
                screen.contains(&format!("{name}={wanted}")),
                "{name} in the agent: {screen}"
            );
        }

        let herdr: Rc<dyn PaneRuntime> = Rc::new(create_hc(HcOptions {
            health: None,
            binary: text(&rig.core.binary),
            env: rig.core.env(),
            ..HcOptions::default()
        }));
        herdr
            .pane_report_metadata(
                &pane,
                MetadataReport {
                    source: "fleet",
                    seq: 1,
                    ttl_ms: 60_000,
                    agent: "claude",
                    display_agent: "shown",
                    tokens: &[],
                },
            )
            .await
            .expect("metadata");
        drop(herdr);
        let labels = &rig.core.get(&pane)["labels"];
        assert_eq!(labels["herdr.space"], labels["fleet.workspace"]);
        assert_eq!(labels["herdr.tab"], "fleet-ship-it");
        assert_eq!(labels["fleet.display"], "shown");

        let runner = Rc::clone(&daemon);
        let target = id.clone();
        let pending = tokio::task::spawn_local(async move {
            runner
                .prompt_pane_session(&target, "work 60000", 30_000, true)
                .await
        });
        let core = &rig.core;
        wait_for(|| core.get(&pane)["status"]["state"] == "working", 15_000).await;
        rig.owner("pause").await;
        assert_eq!(
            pending.await.expect("join").expect("prompt"),
            PanePromptResult::Settled {
                status: AgentStatus::Idle
            }
        );
        assert!(recent(&daemon, &id).await.contains("interrupted"));
        rig.owner("resume").await;

        assert_eq!(daemon.end_pane_session(&id).await.expect("end"), "ended");
        assert!(daemon.pane_session_state(&id).await.is_err());
        assert!(rig.row(&id)["outcome"].is_string());
        assert!(
            rig.terminals()
                .iter()
                .all(|terminal| terminal["address"] != pane.as_str() || terminal["state"] != "live")
        );
        daemon.stop().await.expect("stop");
    });
}

#[test]
fn closes_an_idle_shell_tab_in_a_fleet_workspace_on_hc() {
    run(async {
        let Some(rig) = Rig::start() else {
            return;
        };
        let mut options = rig.options();
        options.reap_ms = Some(100);
        let daemon = start_daemon(options).await.expect("daemon");
        let id = started(&daemon, &rig, "reaped").await;
        let workspace = rig.row(&id)["workspace_id"]
            .as_str()
            .expect("workspace id")
            .to_string();
        let herdr: Rc<dyn PaneRuntime> = Rc::new(create_hc(HcOptions {
            health: None,
            binary: text(&rig.core.binary),
            env: rig.core.env(),
            notifier: "/usr/bin/true".to_string(),
            app: None,
        }));
        let tab = herdr
            .tab_create(&workspace, &text(rig.cwd.path()), "fleet:spare", &[])
            .await
            .expect("tab");
        let closed = format!(
            "pane sessions: closed idle shell tab {} in {workspace}",
            tab.tab_id
        );
        wait_for(|| rig.any_line(&closed), 15_000).await;
        assert_eq!(
            daemon.pane_session_state(&id).await.expect("state"),
            PaneStatus::Agent(AgentStatus::Idle)
        );
        daemon.end_pane_session(&id).await.expect("end");
        daemon.stop().await.expect("stop");
    });
}

// it: shows a plan adversary's log in a tab of the workspace, and closes it once the run ended
#[test]
fn shows_a_plan_adversary_in_a_tab_until_its_run_ends_on_hc() {
    run(async {
        let Some(rig) = Rig::start() else {
            return;
        };
        let mut options = rig.options();
        options.reap_ms = Some(3_000);
        let daemon = start_daemon(options).await.expect("daemon");
        let id = started(&daemon, &rig, "judged").await;
        let workspace = rig.row(&id)["workspace_id"]
            .as_str()
            .expect("workspace id")
            .to_string();
        let herdr: Rc<dyn PaneRuntime> = Rc::new(create_hc(HcOptions {
            health: None,
            binary: text(&rig.core.binary),
            env: rig.core.env(),
            notifier: "/usr/bin/true".to_string(),
            app: None,
        }));
        let cwd = text(rig.cwd.path());
        let path = adversary_tab::log_path(&format!("{cwd}/it's a plan"));
        let mut log = AdversaryLog::create(&path, HarnessKind::Codex, "judge").expect("log");
        let tab = adversary_tab::open_tab(
            herdr.as_ref(),
            &workspace,
            &cwd,
            "relay:judge",
            &path,
            std::process::id(),
        )
        .await
        .expect("tab");
        log.line(r#"{"type":"item.completed","item":{"type":"agent_message","text":"Reading the plan."}}"#)
            .expect("line");
        let screen = || {
            rig.core
                .cli(&["read", "--json", &tab])
                .map(|value| value.to_string())
                .unwrap_or_default()
        };
        wait_for(|| screen().contains("Reading the plan."), 15_000).await;
        let closed = format!("pane sessions: closed idle shell tab {tab} in {workspace}");
        tokio::time::sleep(Duration::from_millis(4_000)).await;
        assert!(!rig.any_line(&closed), "closed while the adversary runs");
        log.end("ok").expect("end");
        wait_for(|| rig.any_line(&closed), 15_000).await;
        assert_eq!(
            daemon.pane_session_state(&id).await.expect("state"),
            PaneStatus::Agent(AgentStatus::Idle)
        );
        daemon.end_pane_session(&id).await.expect("end");
        daemon.stop().await.expect("stop");
    });
}

// it: starts pi on hc, since Pi reports its status (OSC 7501)
#[test]
fn starts_pi_on_hc() {
    run(async {
        let Some(rig) = Rig::start() else {
            return;
        };
        let daemon = start_daemon(rig.options()).await.expect("daemon");
        let mut request = rig.request("pi-agent");
        request.harness.kind = HarnessKind::Pi;
        request.harness.model = None;
        match daemon.start_pane_session(request).await.expect("start") {
            PaneStartResult::Started { session_id } => {
                let pane = rig.row(&session_id)["pane_id"]
                    .as_str()
                    .expect("pane id")
                    .to_string();
                assert_eq!(rig.core.get(&pane)["labels"]["fleet.kind"], "pi");
            }
            other => panic!("pi did not start on hc: {other:?}"),
        }
        daemon.stop().await.expect("stop");
    });
}
