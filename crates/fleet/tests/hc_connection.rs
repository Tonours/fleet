use fleet::runtime::hc::{Hc, HcOptions, create_hc};
use fleet::runtime::{AgentPane, AgentStart, AgentStatus};
use serde_json::{Value, json};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::time::Duration;
use tempfile::TempDir;

struct Rig {
    root: TempDir,
    hc: Hc,
}

impl Rig {
    fn new() -> Self {
        Self::with_health(None)
    }

    fn with_health(health: Option<fleet::health::Recorder>) -> Self {
        Self::build(health, "/bin/zsh")
    }

    fn build(health: Option<fleet::health::Recorder>, shell: &str) -> Self {
        let parent = std::env::var_os("FLEET_TEST_TMP")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let root = tempfile::Builder::new()
            .prefix("hc-connection-")
            .tempdir_in(parent)
            .unwrap();
        let output = std::process::Command::new("node")
            .args(["-p", "process.execPath"])
            .output()
            .expect("node installed");
        assert!(output.status.success());
        let node = String::from_utf8(output.stdout).unwrap();
        let source = fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake-hc.cjs"),
        )
        .unwrap();
        let binary = root.path().join("hc");
        fs::write(&binary, format!("#!{}\n{source}", node.trim())).unwrap();
        fs::set_permissions(&binary, fs::Permissions::from_mode(0o755)).unwrap();
        Self {
            hc: create_hc(HcOptions {
                health,
                binary: binary.to_string_lossy().into_owned(),
                env: vec![
                    (
                        "FAKE_HC_ROOT".into(),
                        root.path().to_string_lossy().into_owned(),
                    ),
                    ("SHELL".into(), shell.into()),
                ],
                ..HcOptions::default()
            }),
            root,
        }
    }

    fn mode(&self, mode: &str) {
        fs::write(self.root.path().join("mode"), mode).unwrap();
    }

    fn events(&self) -> Vec<Value> {
        fs::read_to_string(self.root.path().join("events"))
            .unwrap_or_default()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    fn pids(&self) -> Vec<u32> {
        self.events()
            .iter()
            .filter_map(|e| e["spawn"].as_u64().map(|p| p as u32))
            .collect()
    }

    fn calls(&self, method: &str) -> Vec<Value> {
        self.events()
            .into_iter()
            .map(|event| event["request"].clone())
            .filter(|request| request["method"] == method)
            .map(|request| request["params"].clone())
            .collect()
    }

    async fn start_agent(&self) {
        let args = ["--label".to_string(), "it's mine".to_string()];
        let created = self
            .hc
            .agent_pane(AgentPane {
                workspace_id: None,
                cwd: "/repo",
                label: "fleet:a",
                env: &[],
                name: "fleet-a",
                kind: "claude",
                args: &args,
            })
            .await
            .unwrap();
        let info = self
            .hc
            .agent_start(AgentStart {
                name: "fleet-a",
                kind: "claude",
                pane_id: &created.pane_id,
                timeout_ms: Some(3_000),
                args: &args,
            })
            .await
            .unwrap();
        assert_eq!(info.status, AgentStatus::Idle);
    }

    async fn requests(&self, count: usize) {
        tokio::time::timeout(Duration::from_secs(3), async {
            while self
                .events()
                .iter()
                .filter(|e| e.get("request").is_some())
                .count()
                < count
            {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("fake hc received requests");
    }
}

#[tokio::test(flavor = "current_thread")]
async fn health_counts_actual_spawns_and_settled_host_outcomes_before_close() {
    let recorder = fleet::health::Recorder::default();
    let rig = Rig::with_health(Some(recorder.clone()));
    let path = rig.root.path().join("health.sqlite");
    let storage = fleet::storage::db::Storage::open(&path).unwrap();
    storage.set_health_recorder(recorder).unwrap();
    for _ in 0..20 {
        assert!(rig.hc.server_running().await.unwrap());
    }
    let mut cancelled = Box::pin(rig.hc.pane_list("delay-1000"));
    tokio::select! {
        _ = &mut cancelled => panic!("call must still be pending"),
        () = rig.requests(21) => {},
    }
    drop(cancelled);
    rig.mode("rpc-error");
    assert!(rig.hc.pane_process_info("t1").await.is_err());
    rig.mode("");
    rig.hc.tab_rename("t1", "updated").await.unwrap();
    rig.hc.shutdown().await;
    let now = fleet::time::now_ms();
    let metrics = storage
        .metrics(
            &fleet::time::iso_string(now - 3_600_000),
            &fleet::time::iso_string(now + 1),
        )
        .unwrap()
        .0;
    assert_eq!(metrics["health"]["command"]["hc.spawn"]["calls"], 2);
    assert_eq!(metrics["health"]["host"]["terminal.list"]["cancelled"], 1);
    storage.close().unwrap();
    let raw = rusqlite::Connection::open(&path).unwrap();
    let count_sql =
        "SELECT sum(calls),sum(ok),sum(failed),sum(cancelled) FROM health_buckets WHERE key=?";
    let counts = |key: &str| {
        raw.query_row::<(i64, i64, i64, i64), _, _>(count_sql, [key], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })
        .unwrap()
    };
    assert_eq!(counts("command.hc.spawn"), (2, 2, 0, 0));
    assert_eq!(counts("host.server.status"), (20, 20, 0, 0));
    assert_eq!(counts("host.terminal.list"), (1, 0, 0, 1));
    assert_eq!(counts("host.terminal.get"), (1, 0, 1, 0));
    assert_eq!(counts("host.terminal.label"), (1, 1, 0, 0));
    let one_shots: i64 = raw
        .query_row(
            "SELECT count(*) FROM health_buckets WHERE key = 'command.hc'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(one_shots, 0, "short writes use their persistent connection");
}

#[tokio::test(flavor = "current_thread")]
async fn failed_real_spawn_reaches_the_health_sink_once_before_close() {
    let recorder = fleet::health::Recorder::default();
    let rig = Rig::with_health(Some(recorder.clone()));
    let path = rig.root.path().join("health.sqlite");
    let storage = fleet::storage::db::Storage::open(&path).unwrap();
    storage.set_health_recorder(recorder).unwrap();
    fs::remove_file(rig.root.path().join("hc")).unwrap();
    let error = rig.hc.server_running().await.unwrap_err();
    assert_eq!(error.code, "hc_failed");
    assert!(error.message.contains("ENOENT"));
    rig.hc.shutdown().await;
    storage.close().unwrap();
    let raw = rusqlite::Connection::open(path).unwrap();
    let counts: (i64, i64, i64) = raw.query_row(
        "SELECT sum(calls),sum(ok),sum(failed) FROM health_buckets WHERE key='command.hc.spawn'",
        [], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    ).unwrap();
    assert_eq!(counts, (1, 0, 1));
    assert!(rig.pids().is_empty(), "failed creation starts no child");
}

#[tokio::test(flavor = "current_thread")]
async fn idle_disconnect_invalidates_observations_before_the_next_reader() {
    let rig = Rig::new();
    assert!(rig.hc.server_running().await.unwrap());
    assert_eq!(rig.hc.observation_generation(), 0);
    assert_eq!(
        unsafe { libc::kill(rig.pids()[0] as i32, libc::SIGKILL) },
        0
    );
    tokio::time::timeout(Duration::from_secs(3), async {
        while rig.hc.observation_generation() == 0 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("supervisor invalidates without a new caller");
    let generation = rig.hc.observation_generation();
    assert!(rig.hc.server_running().await.unwrap());
    assert_eq!(rig.hc.observation_generation(), generation);
    rig.hc.tab_rename("t1", "changed").await.unwrap();
    assert!(rig.hc.observation_generation() > generation);
    rig.hc.shutdown().await;
}

#[tokio::test(flavor = "current_thread")]
async fn the_output_budget_recycles_after_delivering_successful_frames() {
    let rig = Rig::new();
    rig.mode("stdout-drip");
    for _ in 0..31 {
        assert!(rig.hc.server_running().await.unwrap());
    }
    assert_eq!(rig.pids().len(), 1);
    assert!(
        rig.hc.server_running().await.unwrap(),
        "the crossing reply is delivered"
    );
    rig.mode("");
    assert!(rig.hc.server_running().await.unwrap());
    assert_eq!(rig.pids().len(), 2);
    rig.hc.shutdown().await;
}

#[tokio::test(flavor = "current_thread")]
async fn twenty_reads_share_one_child_and_increasing_ids() {
    let rig = Rig::new();
    assert!(rig.pids().is_empty(), "construction must not spawn hc");
    for _ in 0..20 {
        assert!(rig.hc.server_running().await.unwrap());
    }
    assert_eq!(rig.pids().len(), 1, "reads must reuse hc connect");
    let ids: Vec<u64> = rig
        .events()
        .iter()
        .filter_map(|e| e["request"]["id"].as_u64())
        .collect();
    assert!(ids.windows(2).all(|pair| pair[0] < pair[1]));
}

#[tokio::test(flavor = "current_thread")]
async fn dead_child_reconnects_once_on_next_read() {
    let rig = Rig::new();
    assert!(rig.hc.server_running().await.unwrap());
    let pid = rig.pids()[0];
    assert_eq!(unsafe { libc::kill(pid as i32, libc::SIGKILL) }, 0);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(rig.hc.server_running().await.unwrap());
    assert!(rig.hc.server_running().await.unwrap());
    assert_eq!(rig.pids().len(), 2);
    let ids: Vec<u64> = rig
        .events()
        .iter()
        .filter_map(|e| e["request"]["id"].as_u64())
        .collect();
    assert!(
        ids.windows(2).all(|pair| pair[0] < pair[1]),
        "ids survive generations"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn overlap_out_of_order_and_fragmented_replies_keep_their_waiters() {
    let rig = Rig::new();
    rig.mode("reverse");
    let (a, b) = tokio::join!(rig.hc.pane_list("first"), rig.hc.pane_list("second"));
    assert_eq!(a.unwrap()[0].pane_id, "first");
    assert_eq!(b.unwrap()[0].pane_id, "second");
    rig.mode("fragmented");
    let (a, b) = tokio::join!(rig.hc.pane_list("third"), rig.hc.pane_list("fourth"));
    assert_eq!(a.unwrap()[0].pane_id, "third");
    assert_eq!(b.unwrap()[0].pane_id, "fourth");
    assert_eq!(rig.pids().len(), 1);
}

#[tokio::test(flavor = "current_thread")]
async fn abandoning_board_observers_keeps_another_call_and_late_ids_safe() {
    let rig = Rig::new();
    let mut active = Box::pin(rig.hc.pane_list("delay-1000"));
    for count in 1..=20 {
        let mut abandoned = Box::pin(rig.hc.pane_list("delay-500"));
        tokio::select! {
            _ = &mut abandoned => panic!("observer should still be pending"),
            _ = &mut active => panic!("other call should still be pending"),
            () = rig.requests(count + 1) => {}
        }
        drop(abandoned);
    }
    rig.mode("late-old-id");
    assert_eq!(rig.hc.pane_list("fresh").await.unwrap()[0].pane_id, "fresh");
    assert_eq!(active.await.unwrap()[0].pane_id, "delay-1000");
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(rig.hc.server_running().await.unwrap());
    assert_eq!(
        rig.pids().len(),
        1,
        "cancellation must not restart the child"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn eof_and_protocol_errors_settle_all_waiters_then_reconnect() {
    for mode in ["eof", "noisy", "wrong-id", "oversized", "whitespace-flood"] {
        let rig = Rig::new();
        rig.mode(mode);
        let (a, b) = tokio::join!(rig.hc.pane_list("one"), rig.hc.pane_list("two"));
        assert_eq!(a.unwrap_err().code, "hc_failed", "{mode}");
        assert_eq!(b.unwrap_err().code, "hc_failed", "{mode}");
        rig.mode("");
        assert!(
            rig.hc.server_running().await.unwrap(),
            "recover from {mode}"
        );
        assert_eq!(rig.pids().len(), 2);
    }
}

#[tokio::test(flavor = "current_thread")]
async fn stdout_eof_keeps_the_bounded_stderr_cause_and_can_reconnect() {
    let rig = Rig::new();
    rig.mode("eof-cause");
    let error = rig.hc.server_running().await.unwrap_err();
    assert_eq!(error.code, "hc_failed");
    assert!(error.message.contains("fixture-cause"), "{error:?}");
    assert!(
        error.message.chars().count() < 5000,
        "stderr remains bounded"
    );
    rig.mode("");
    assert!(rig.hc.server_running().await.unwrap());
    assert_eq!(rig.pids().len(), 2);
    rig.hc.shutdown().await;
}

#[tokio::test(flavor = "current_thread")]
async fn stderr_is_drained_and_its_generation_budget_is_bounded() {
    let rig = Rig::new();
    rig.mode("stderr");
    for _ in 0..20 {
        assert!(rig.hc.server_running().await.unwrap());
    }
    assert_eq!(rig.pids().len(), 1);
    rig.mode("stderr-flood");
    let error = rig.hc.server_running().await.unwrap_err();
    assert!(error.message.ends_with("connect: output is too large"));
    rig.mode("");
    assert!(rig.hc.server_running().await.unwrap());
    assert_eq!(rig.pids().len(), 2);
}

#[tokio::test(flavor = "current_thread")]
async fn mute_host_uses_the_existing_deadline_error_text() {
    let rig = Rig::new();
    rig.mode("mute");
    let started = std::time::Instant::now();
    let error = rig.hc.server_running().await.unwrap_err();
    assert_eq!(error.code, "timeout");
    assert!(
        error
            .message
            .ends_with("connect did not answer within 10000 ms")
    );
    assert!(started.elapsed() < Duration::from_secs(11));
    rig.mode("");
    assert!(rig.hc.server_running().await.unwrap());
    assert_eq!(rig.pids().len(), 2);
}

#[tokio::test(flavor = "current_thread")]
async fn short_writes_reuse_the_child_and_are_never_replayed() {
    let rig = Rig::new();
    assert!(rig.hc.server_running().await.unwrap());
    rig.hc.tab_rename("t1", "first").await.unwrap();
    rig.hc.tab_rename("t1", "second").await.unwrap();
    assert_eq!(rig.pids().len(), 2);
    rig.mode("eof");
    assert!(rig.hc.tab_rename("t1", "third").await.is_err());
    rig.mode("");
    assert!(rig.hc.server_running().await.unwrap());
    rig.hc.tab_rename("t1", "fourth").await.unwrap();
    let events = rig.events();
    assert_eq!(
        events
            .iter()
            .filter(|e| e["request"]["method"] == "terminal.label")
            .count(),
        4
    );
    assert_eq!(rig.pids().len(), 3);
    rig.hc.shutdown().await;
}

#[tokio::test(flavor = "current_thread")]
async fn shutdown_settles_pending_and_reaps_before_returning() {
    let rig = Rig::new();
    let (pending, ()) = tokio::join!(rig.hc.pane_list("mute"), async {
        rig.requests(1).await;
        rig.hc.shutdown().await;
        rig.hc.shutdown().await;
    });
    assert_eq!(pending.unwrap_err().code, "hc_failed");
    for pid in rig.pids() {
        assert_eq!(
            unsafe { libc::kill(pid as i32, 0) },
            -1,
            "shutdown reaped {pid}"
        );
        assert_eq!(
            std::io::Error::last_os_error().raw_os_error(),
            Some(libc::ESRCH)
        );
    }
    assert!(rig.hc.server_running().await.is_err());
    assert_eq!(rig.pids().len(), 1, "closed Hc must never reconnect");
}

#[test]
fn cancellation_and_overlap_leave_no_fds_or_children() {
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--ignored",
            "--exact",
            "shutdown_resource_probe",
            "--nocapture",
        ])
        .status()
        .unwrap();
    assert!(status.success());
}

#[tokio::test(flavor = "current_thread")]
#[ignore = "invoked in an isolated test process by cancellation_and_overlap_leave_no_fds_or_children"]
async fn shutdown_resource_probe() {
    fn fds() -> usize {
        fs::read_dir(if cfg!(target_os = "linux") {
            "/proc/self/fd"
        } else {
            "/dev/fd"
        })
        .unwrap()
        .count()
    }
    let rig = Rig::new();
    // Warm Tokio's process signal driver before comparing descriptor counts.
    assert!(rig.hc.server_running().await.unwrap());
    let connected = fds();
    for _ in 0..10 {
        let mut live = Box::pin(rig.hc.pane_list("delay-50"));
        let mut abandoned = Box::pin(rig.hc.pane_list("delay-20"));
        tokio::select! {
            _ = &mut live => panic!("live call finished too soon"),
            _ = &mut abandoned => panic!("observer finished too soon"),
            () = tokio::time::sleep(Duration::from_millis(5)) => {}
        }
        drop(abandoned);
        assert_eq!(live.await.unwrap()[0].pane_id, "delay-50");
    }
    assert_eq!(rig.pids().len(), 1);
    assert!(
        fds() <= connected,
        "overlap and cancellation grew descriptors"
    );
    rig.hc.shutdown().await;
    assert!(
        fds() + 3 <= connected,
        "shutdown must close all child pipes"
    );
    for pid in rig.pids() {
        assert_eq!(
            unsafe { libc::kill(pid as i32, 0) },
            -1,
            "child survived shutdown"
        );
    }
}

#[tokio::test(flavor = "current_thread")]
async fn terminal_get_reuses_connection_and_preserves_host_error_text() {
    let rig = Rig::new();
    for _ in 0..3 {
        assert_eq!(
            rig.hc.pane_process_info("t1").await.unwrap().shell_pid,
            Some(42)
        );
    }
    rig.mode("rpc-error");
    let error = rig.hc.pane_process_info("t1").await.unwrap_err();
    assert_eq!(error.code, "pane_not_found");
    assert_eq!(error.message, "hc terminal.get: terminal not found");
    rig.mode("");
    assert!(rig.hc.server_running().await.unwrap());
    assert_eq!(
        rig.pids().len(),
        1,
        "an RPC application error keeps its connection"
    );
    rig.hc.shutdown().await;
}

#[tokio::test(flavor = "current_thread")]
async fn dropping_hc_reaps_its_idle_child_as_a_fallback() {
    let Rig { root, hc } = Rig::new();
    assert!(hc.server_running().await.unwrap());
    let event: Value = serde_json::from_str(
        fs::read_to_string(root.path().join("events"))
            .unwrap()
            .lines()
            .next()
            .unwrap(),
    )
    .unwrap();
    let pid = event["spawn"].as_u64().unwrap() as i32;
    drop(hc);
    tokio::time::timeout(Duration::from_secs(3), async {
        while unsafe { libc::kill(pid, 0) } == 0 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("dropped Hc must terminate and reap its child");
    assert_eq!(
        std::io::Error::last_os_error().raw_os_error(),
        Some(libc::ESRCH)
    );
}

#[tokio::test(flavor = "current_thread")]
async fn cancellation_during_a_fragmented_frame_preserves_the_parser() {
    let rig = Rig::new();
    rig.mode("fragment-held");
    let mut cancelled = Box::pin(rig.hc.pane_list("cancelled"));
    let fragment = async {
        tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                let events = rig.events();
                let id = events
                    .iter()
                    .find(|e| e["request"]["params"]["labels"]["fleet.workspace"] == "cancelled")
                    .and_then(|e| e["request"]["id"].as_u64());
                if id.is_some_and(|id| events.iter().any(|e| e["fragment"].as_u64() == Some(id))) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        })
        .await
        .expect("partial frame started");
    };
    tokio::select! {
        _ = &mut cancelled => panic!("cancelled frame should still be partial"),
        () = fragment => {}
    }
    // Establish which frame is held before admitting the second caller;
    // select! may otherwise submit it first and hold the wrong frame forever.
    let mut live = Box::pin(rig.hc.pane_list("live"));
    tokio::select! {
        _ = &mut cancelled => panic!("cancelled frame should still be partial"),
        _ = &mut live => panic!("other call should still be pending"),
        () = rig.requests(2) => {}
    }
    drop(cancelled);
    fs::write(rig.root.path().join("release"), "").unwrap();
    assert_eq!(live.await.unwrap()[0].pane_id, "live");
    rig.mode("");
    assert!(rig.hc.server_running().await.unwrap());
    assert_eq!(rig.pids().len(), 1);
    rig.hc.shutdown().await;
}

#[tokio::test(flavor = "current_thread")]
async fn opens_a_pane_with_its_agent_and_types_nothing() {
    let rig = Rig::build(None, "/bin/zsh");
    rig.start_agent().await;
    let [run] = &rig.calls("terminal.run")[..] else {
        panic!("one terminal: {:?}", rig.events());
    };
    assert_eq!(
        run["argv"],
        json!([
            "/bin/zsh",
            "-l",
            "-i",
            "-c",
            r"trap : INT; 'claude' '--label' 'it'\''s mine'; while fg 2>/dev/null; do :; done; exec '/bin/zsh' -l"
        ])
    );
    assert_eq!(run["labels"]["fleet.agent"], "fleet-a");
    assert_eq!(run["labels"]["fleet.kind"], "claude");
    assert_eq!(rig.calls("terminal.send"), [] as [Value; 0]);
    assert_eq!(
        rig.calls("terminal.label"),
        [json!({"terminal": "t1", "labels": {"fleet.pid": "43"}})]
    );
    rig.hc.shutdown().await;
}

#[tokio::test(flavor = "current_thread")]
async fn types_the_agent_in_a_shell_fleet_cannot_launch_it_from() {
    let rig = Rig::build(None, "/usr/bin/fish");
    rig.start_agent().await;
    let run = &rig.calls("terminal.run")[0];
    assert!(run["argv"].is_null(), "{run}");
    assert!(run["labels"]["fleet.agent"].is_null(), "{run}");
    let sent = rig.calls("terminal.send");
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["text"], r"'claude' '--label' 'it'\''s mine'");
    rig.hc.shutdown().await;
}

#[tokio::test(flavor = "current_thread")]
async fn restarts_an_agent_in_its_pane_by_typing_it() {
    let rig = Rig::build(None, "/bin/bash");
    rig.start_agent().await;
    let restart = AgentStart {
        name: "fleet-a",
        kind: "claude",
        pane_id: "t1",
        timeout_ms: Some(200),
        args: &[],
    };
    let busy = rig.hc.agent_start(restart).await.unwrap_err();
    assert_eq!(busy.code, "agent_pane_busy", "the first agent is in front");
    rig.hc.shutdown().await;
}
