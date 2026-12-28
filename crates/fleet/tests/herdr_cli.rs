//! Port of `test/herdr-cli.test.ts`.

mod common;
#[path = "common/platform.rs"]
mod platform;

use common::clock::skip_to_deadline;
use common::{temp_dir, text};
use fleet::runtime::herdr::{HerdrOptions, create_herdr};
use fleet::runtime::{
    AgentInfo, AgentStart, AgentStatus, MetadataReport, PaneProcess, PaneRuntime, PromptOptions,
    ReadOptions, ReadSource, RuntimeError, Sound, WorkspaceCreated,
};
use platform::{FakeHerdr, fake_herdr, is_alive, wait_for};
use serde_json::{Value, json};
use std::rc::Rc;
use std::time::Duration;

fn setup() -> (FakeHerdr, Rc<dyn PaneRuntime>) {
    let fake = fake_herdr();
    let herdr = create_herdr(HerdrOptions {
        binary: text(&fake.binary),
        session: None,
        env: vec![("FAKE_HERDR_DIR".to_string(), text(&fake.dir))],
    });
    (fake, Rc::new(herdr))
}

fn last_call(fake: &FakeHerdr) -> Vec<String> {
    fake.calls().pop().expect("a call")
}

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| (*item).to_string()).collect()
}

fn env(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs
        .iter()
        .map(|(key, value)| ((*key).to_string(), (*value).to_string()))
        .collect()
}

fn code<T: std::fmt::Debug>(result: Result<T, RuntimeError>) -> String {
    result.expect_err("expected a RuntimeError").code
}

fn prompt(timeout_ms: u64) -> PromptOptions {
    PromptOptions {
        timeout_ms,
        wait: true,
    }
}

fn recent(lines: u64) -> ReadOptions {
    ReadOptions {
        source: ReadSource::Recent,
        lines,
        ansi: false,
    }
}

async fn start_agent(fake: &FakeHerdr, herdr: &dyn PaneRuntime) -> WorkspaceCreated {
    let cwd = temp_dir();
    let created = herdr
        .workspace_create(
            &text(cwd.path()),
            "fleet:a",
            &env(&[("FLEET_SESSION_ID", "s-1")]),
        )
        .await
        .expect("create");
    herdr
        .agent_start(AgentStart {
            name: "a",
            kind: "claude",
            pane_id: &created.pane_id,
            timeout_ms: Some(5000),
            args: &strings(&["--model", "m1"]),
        })
        .await
        .expect("start");
    let _ = fake;
    std::mem::forget(cwd);
    created
}

// it: reads the version and whether the server runs
#[tokio::test(flavor = "current_thread")]
async fn reads_the_version_and_whether_the_server_runs() {
    let (fake, herdr) = setup();
    assert_eq!(herdr.version().await.expect("version"), "0.9.0");
    assert_eq!(last_call(&fake), strings(&["--version"]));
    fake.set("version.json", &json!({"version": "0.10.1"}));
    assert_eq!(herdr.version().await.expect("version"), "0.10.1");
    assert!(herdr.server_running().await.expect("status"));
    assert_eq!(last_call(&fake), strings(&["status"]));
    fake.set("server-down", &json!(""));
    assert!(!herdr.server_running().await.expect("status"));
}

// it: runs a whole line in a pane as one argument
#[tokio::test(flavor = "current_thread")]
async fn runs_a_whole_line_in_a_pane_as_one_argument() {
    let (fake, herdr) = setup();
    let cwd = temp_dir();
    let created = herdr
        .workspace_create(&text(cwd.path()), "fleet:a", &[])
        .await
        .expect("create");
    herdr
        .pane_run(&created.pane_id, "sh -c 'a b' c")
        .await
        .expect("run");
    assert_eq!(
        last_call(&fake),
        strings(&["pane", "run", &created.pane_id, "sh -c 'a b' c"])
    );
    assert_eq!(code(herdr.pane_run("gone", "a").await), "pane_not_found");
}

// it: shows a notification with the title first, a body starting with a dash behind a space, and succeeds on any stdout
#[tokio::test(flavor = "current_thread")]
async fn shows_a_notification_with_the_title_first() {
    let (fake, herdr) = setup();
    herdr
        .notification_show("-fleet: blocked", "-x\nsecond line", Sound::Request)
        .await
        .expect("show");
    assert_eq!(
        last_call(&fake),
        strings(&[
            "notification",
            "show",
            "-fleet: blocked",
            "--body",
            " -x\nsecond line",
            "--sound",
            "request"
        ])
    );
    herdr
        .notification_show("fleet: blocked", "a body", Sound::Request)
        .await
        .expect("show");
    assert_eq!(last_call(&fake)[3..5], strings(&["--body", "a body"])[..]);
    herdr
        .notification_show("fleet: PR #7 ready for review", "b", Sound::Done)
        .await
        .expect("show");
    assert_eq!(
        fake.notifications(),
        vec![
            json!({"title": "-fleet: blocked", "body": " -x\nsecond line", "sound": "request"}),
            json!({"title": "fleet: blocked", "body": "a body", "sound": "request"}),
            json!({"title": "fleet: PR #7 ready for review", "body": "b", "sound": "done"}),
        ]
    );
    fake.set("notification-fails", &json!(""));
    let error = herdr
        .notification_show("t", "b", Sound::Request)
        .await
        .expect_err("fails");
    assert_eq!(
        (error.code.as_str(), error.message.as_str()),
        ("notification_failed", "cannot show the notification")
    );
    fake.clear("notification-fails");
    fake.set("server-down", &json!(""));
    assert_eq!(
        code(herdr.notification_show("t", "b", Sound::Request).await),
        "server_not_running"
    );
    assert_eq!(fake.notifications().len(), 3);
}

// it: focuses an agent and reports pane metadata with the pane first and each option value in its own argument
#[tokio::test(flavor = "current_thread")]
async fn focuses_an_agent_and_reports_pane_metadata() {
    let (fake, herdr) = setup();
    let cwd = temp_dir();
    let created = herdr
        .workspace_create(&text(cwd.path()), "fleet:a", &[])
        .await
        .expect("create");
    let pane = created.pane_id;
    herdr.agent_focus(&pane).await.expect("focus");
    assert_eq!(last_call(&fake), strings(&["agent", "focus", &pane]));
    assert_eq!(fake.focused(), vec![pane.clone()]);
    let tokens = env(&[("fleet_state", "needs you"), ("fleet_thread", "-x=y")]);
    herdr
        .pane_report_metadata(
            &pane,
            MetadataReport {
                source: "fleet",
                seq: 7,
                ttl_ms: 60_000,
                agent: "claude",
                display_agent: "fix login",
                tokens: &tokens,
            },
        )
        .await
        .expect("metadata");
    assert_eq!(
        last_call(&fake),
        strings(&[
            "pane",
            "report-metadata",
            &pane,
            "--source",
            "fleet",
            "--seq",
            "7",
            "--ttl-ms",
            "60000",
            "--agent",
            "claude",
            "--display-agent",
            "fix login",
            "--token",
            "fleet_state=needs you",
            "--token",
            "fleet_thread=-x=y"
        ])
    );
    assert_eq!(
        fake.metadata(),
        vec![json!({
            "pane": pane, "source": "fleet", "seq": 7, "ttlMs": 60_000, "agent": "claude",
            "displayAgent": "fix login",
            "tokens": {"fleet_state": "needs you", "fleet_thread": "-x=y"}
        })]
    );
    assert_eq!(code(herdr.agent_focus("w9:p9").await), "agent_not_found");
    fake.set("focus-fails", &json!(""));
    assert_eq!(code(herdr.agent_focus(&pane).await), "focus_failed");
    fake.set("metadata-fails", &json!(""));
    let report = |seq| MetadataReport {
        source: "fleet",
        seq,
        ttl_ms: 1,
        agent: "claude",
        display_agent: "a",
        tokens: &[],
    };
    assert_eq!(
        code(herdr.pane_report_metadata(&pane, report(8)).await),
        "metadata_failed"
    );
    assert_eq!(
        code(herdr.pane_report_metadata("w9:p9", report(8)).await),
        "pane_not_found"
    );
    assert_eq!(fake.metadata().len(), 1);
    fake.clear("metadata-fails");
    let nameless = MetadataReport {
        display_agent: "-",
        ..report(9)
    };
    herdr
        .pane_report_metadata(&pane, nameless)
        .await
        .expect("a dash is a value");
    assert_eq!(fake.metadata()[1]["displayAgent"], "-");
}

// it: creates and closes a workspace with its flags, and kills the pane tree
#[tokio::test(flavor = "current_thread")]
async fn creates_and_closes_a_workspace_with_its_flags() {
    let (fake, herdr) = setup();
    let cwd = temp_dir();
    let cwd_text = text(cwd.path());
    let created = herdr
        .workspace_create(
            &cwd_text,
            "fleet:a",
            &env(&[("FLEET_SESSION_ID", "s-1"), ("FLEET_SOCKET", "/tmp/f.sock")]),
        )
        .await
        .expect("create");
    assert_eq!(
        created,
        WorkspaceCreated {
            workspace_id: "w1".to_string(),
            tab_id: "w1:t1".to_string(),
            pane_id: "w1:p1".to_string(),
        }
    );
    assert_eq!(
        last_call(&fake),
        strings(&[
            "workspace",
            "create",
            "--cwd",
            &cwd_text,
            "--label",
            "fleet:a",
            "--env",
            "FLEET_SESSION_ID=s-1",
            "--env",
            "FLEET_SOCKET=/tmp/f.sock",
            "--no-focus"
        ])
    );
    let shell = fake.state()["workspaces"]["w1"]["shellPid"]
        .as_i64()
        .expect("shell pid");
    assert!(is_alive(shell));
    herdr.workspace_close("w1").await.expect("close");
    assert_eq!(last_call(&fake), strings(&["workspace", "close", "w1"]));
    wait_for(|| !is_alive(shell), 1000).await;
    assert_eq!(
        code(herdr.workspace_close("w1").await),
        "workspace_not_found"
    );
}

// it: starts, reads, prompts and interrupts an agent
#[tokio::test(flavor = "current_thread")]
async fn starts_reads_prompts_and_interrupts_an_agent() {
    let (fake, herdr) = setup();
    let created = start_agent(&fake, herdr.as_ref()).await;
    let pane = created.pane_id.clone();
    assert_eq!(
        last_call(&fake),
        strings(&[
            "agent",
            "start",
            "a",
            "--kind",
            "claude",
            "--pane",
            "w1:p1",
            "--timeout",
            "5000",
            "--",
            "--model",
            "m1"
        ])
    );
    let info = herdr.agent_get("a").await.expect("get").expect("agent");
    assert_eq!(
        (
            info.name.as_deref(),
            info.status,
            info.pane_id.as_str(),
            info.workspace_id.as_str()
        ),
        (Some("a"), AgentStatus::Idle, pane.as_str(), "w1")
    );
    assert!(info.cwd.is_some());
    assert_eq!(last_call(&fake), strings(&["agent", "get", "a"]));
    assert_eq!(
        herdr.agent_get("nobody").await.expect("get"),
        None::<AgentInfo>
    );
    assert_eq!(
        herdr
            .agent_prompt(&pane, "reply hello", prompt(5000))
            .await
            .expect("prompt"),
        AgentStatus::Idle
    );
    assert_eq!(
        last_call(&fake),
        strings(&[
            "agent",
            "prompt",
            &pane,
            "reply hello",
            "--wait",
            "--timeout",
            "5000"
        ])
    );
    assert_eq!(
        herdr.agent_read(&pane, recent(5)).await.expect("read"),
        "hello"
    );
    assert_eq!(
        last_call(&fake),
        strings(&["agent", "read", &pane, "--source", "recent", "--lines", "5"])
    );
    let no_wait = PromptOptions {
        timeout_ms: 5000,
        wait: false,
    };
    assert_eq!(
        herdr
            .agent_prompt(&pane, "reply later", no_wait)
            .await
            .expect("prompt"),
        AgentStatus::Idle
    );
    assert_eq!(
        last_call(&fake),
        strings(&["agent", "prompt", &pane, "reply later"])
    );
    for _ in 0..100 {
        if herdr.agent_read(&pane, recent(1)).await.expect("read") == "later" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(
        herdr.agent_read(&pane, recent(1)).await.expect("read"),
        "later"
    );
    let working = herdr.agent_prompt(&pane, "work 5000", prompt(10_000));
    let interrupt = async {
        wait_for(
            || {
                fake.calls()
                    .iter()
                    .any(|call| call.contains(&"work 5000".to_string()))
            },
            5000,
        )
        .await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        herdr
            .agent_send_keys(&pane, &strings(&["esc"]))
            .await
            .expect("keys");
        assert_eq!(
            last_call(&fake),
            strings(&["agent", "send-keys", &pane, "esc"])
        );
    };
    let (settled, ()) = tokio::join!(working, interrupt);
    assert_eq!(settled.expect("settled"), AgentStatus::Idle);
    let rule = "─".repeat(20);
    assert_eq!(
        herdr
            .agent_read(
                &pane,
                ReadOptions {
                    source: ReadSource::Visible,
                    lines: 4,
                    ansi: false
                }
            )
            .await
            .expect("read"),
        format!("interrupted\n{rule}\n❯\n{rule}")
    );
    herdr
        .agent_read(
            &pane,
            ReadOptions {
                source: ReadSource::Visible,
                lines: 2,
                ansi: true,
            },
        )
        .await
        .expect("read");
    assert_eq!(
        last_call(&fake),
        strings(&[
            "agent", "read", &pane, "--source", "visible", "--lines", "2", "--format", "ansi"
        ])
    );
    herdr.workspace_close("w1").await.expect("close");
}

// it: reports the pane's real shell and agent pids
#[tokio::test(flavor = "current_thread")]
async fn reports_the_panes_real_shell_and_agent_pids() {
    let (fake, herdr) = setup();
    let created = start_agent(&fake, herdr.as_ref()).await;
    let info = herdr
        .pane_process_info(&created.pane_id)
        .await
        .expect("info");
    assert_eq!(
        last_call(&fake),
        strings(&["pane", "process-info", "--pane", &created.pane_id])
    );
    assert_eq!(
        info.shell_pid,
        fake.state()["workspaces"]["w1"]["shellPid"].as_i64()
    );
    assert_ne!(info.foreground_process_group_id, info.shell_pid);
    assert_eq!(
        info.processes,
        vec![PaneProcess {
            pid: info.foreground_process_group_id.expect("group"),
            name: "node".to_string()
        }]
    );
    assert_eq!(
        code(herdr.pane_process_info("w9:p1").await),
        "pane_not_found"
    );
    herdr.workspace_close("w1").await.expect("close");
}

// it: passes herdr error codes through
#[tokio::test(flavor = "current_thread")]
async fn passes_herdr_error_codes_through() {
    let (fake, herdr) = setup();
    let created = start_agent(&fake, herdr.as_ref()).await;
    herdr
        .agent_prompt(&created.pane_id, "block", prompt(5000))
        .await
        .expect("block");
    assert_eq!(
        code(
            herdr
                .agent_prompt(&created.pane_id, "reply x", prompt(5000))
                .await
        ),
        "agent_blocked"
    );
    herdr.workspace_close("w1").await.expect("close");
    let cwd = temp_dir();
    let second = herdr
        .workspace_create(&text(cwd.path()), "fleet:b", &[])
        .await
        .expect("create");
    fake.set("start-mode.json", &json!({"mode": "blocked"}));
    let start = herdr
        .agent_start(AgentStart {
            name: "b",
            kind: "pi",
            pane_id: &second.pane_id,
            timeout_ms: None,
            args: &[],
        })
        .await;
    assert_eq!(code(start), "agent_not_ready");
    assert_eq!(
        last_call(&fake),
        strings(&[
            "agent",
            "start",
            "b",
            "--kind",
            "pi",
            "--pane",
            &second.pane_id,
            "--timeout",
            "30000"
        ])
    );
    herdr
        .workspace_close(&second.workspace_id)
        .await
        .expect("close");
}

// it: turns garbage output, a usage error and a missing binary into herdr_failed
#[tokio::test(flavor = "current_thread")]
async fn turns_garbage_output_a_usage_error_and_a_missing_binary_into_herdr_failed() {
    let (fake, herdr) = setup();
    fake.set("output-mode.json", &json!({"mode": "garbage"}));
    assert_eq!(code(herdr.agent_get("a").await), "herdr_failed");
    fake.set("output-mode.json", &json!({"mode": "exit2"}));
    let usage = herdr.agent_get("a").await.expect_err("usage");
    assert_eq!(usage.code, "herdr_failed");
    assert!(
        usage
            .message
            .contains("exited with code 2: error: forced usage error"),
        "{}",
        usage.message
    );
    let dir = temp_dir();
    let missing: Rc<dyn PaneRuntime> = Rc::new(create_herdr(HerdrOptions {
        binary: text(&dir.path().join("nope")),
        ..HerdrOptions::default()
    }));
    assert_eq!(code(missing.version().await), "herdr_failed");
}

// it: reads the settled status from a wait_matched prompt answer
#[tokio::test(flavor = "current_thread")]
async fn reads_the_settled_status_from_a_wait_matched_prompt_answer() {
    let (fake, herdr) = setup();
    let created = start_agent(&fake, herdr.as_ref()).await;
    fake.set("prompt-shape.json", &json!({"shape": "matched"}));
    assert_eq!(
        herdr
            .agent_prompt(&created.pane_id, "block", prompt(5000))
            .await
            .expect("prompt"),
        AgentStatus::Blocked
    );
    herdr.workspace_close("w1").await.expect("close");
}

// it: reports herdr killed by an outside signal as herdr_failed
#[tokio::test(flavor = "current_thread")]
async fn reports_herdr_killed_by_an_outside_signal_as_herdr_failed() {
    let (fake, herdr) = setup();
    fake.set("output-mode.json", &json!({"mode": "self-kill"}));
    let error = herdr.agent_get("a").await.expect_err("killed");
    assert_eq!(error.code, "herdr_failed");
    assert!(error.message.contains("SIGKILL"), "{}", error.message);
}

// it: kills a call that outlives its deadline
#[tokio::test(flavor = "current_thread")]
async fn kills_a_call_that_outlives_its_deadline() {
    let (fake, herdr) = setup();
    fake.set("output-mode.json", &json!({"mode": "hang"}));
    let started = tokio::time::Instant::now();
    let asked = herdr.agent_prompt("a", "x", prompt(1));
    assert_eq!(
        code(skip_to_deadline(asked, || !fake.calls().is_empty()).await),
        "timeout"
    );
    assert!(started.elapsed() < Duration::from_millis(9000));
}

// it: prefixes --session when a session is named
#[tokio::test(flavor = "current_thread")]
async fn prefixes_session_when_a_session_is_named() {
    let (fake, _) = setup();
    let named: Rc<dyn PaneRuntime> = Rc::new(create_herdr(HerdrOptions {
        binary: text(&fake.binary),
        session: Some("fleet-smoke".to_string()),
        env: vec![("FAKE_HERDR_DIR".to_string(), text(&fake.dir))],
    }));
    named.version().await.expect("version");
    assert_eq!(
        last_call(&fake),
        strings(&["--session", "fleet-smoke", "--version"])
    );
    assert_eq!(named.agent_get("a").await.expect("get"), None);
    assert_eq!(
        last_call(&fake),
        strings(&["--session", "fleet-smoke", "agent", "get", "a"])
    );
}

fn _unused(_: Value) {}

#[tokio::test(flavor = "current_thread")]
async fn opens_a_tab_in_a_workspace_and_reads_its_root_pane() {
    let (fake, herdr) = setup();
    let cwd = temp_dir();
    let workspace = herdr
        .workspace_create(&text(cwd.path()), "fleet:p1/topic", &[])
        .await
        .expect("workspace");
    let tab = herdr
        .tab_create(
            &workspace.workspace_id,
            &text(cwd.path()),
            "worker",
            &env(&[("FLEET_SESSION_ID", "s-2")]),
        )
        .await
        .expect("tab");
    assert_eq!(
        last_call(&fake),
        strings(&[
            "tab",
            "create",
            "--workspace",
            &workspace.workspace_id,
            "--cwd",
            &text(cwd.path()),
            "--label",
            "worker",
            "--env",
            "FLEET_SESSION_ID=s-2",
            "--no-focus",
        ])
    );
    assert_eq!(tab.workspace_id, workspace.workspace_id);
    assert_ne!(tab.tab_id, workspace.tab_id);
    assert_ne!(tab.pane_id, workspace.pane_id);
    let panes = herdr
        .pane_list(&workspace.workspace_id)
        .await
        .expect("panes");
    assert_eq!(panes.len(), 2);
    herdr.tab_close(&tab.tab_id).await.expect("close tab");
    assert_eq!(
        herdr
            .pane_list(&workspace.workspace_id)
            .await
            .expect("panes")
            .len(),
        1
    );
    let _ = herdr.workspace_close(&workspace.workspace_id).await;
}
