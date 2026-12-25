//! Board-only host observations. All processes are synthetic; the hc fixture
//! speaks the real JSON request shape without a core or native host.
mod common;

use common::database::open_storage;
use common::support::run;
use fleet::daemon::board::{BoardPaneState, read_pane_state};
use fleet::daemon::panes::{PaneDeps, PaneStateFn, PaneStatus, Panes, create_panes};
use fleet::harness::run::ProcessScanner;
use fleet::peer::native::{Native, NativeError, ProcessInfo, ProcessTable};
use fleet::runtime::hc::{HcOptions, create_hc};
use fleet::runtime::{AgentStatus, PaneRuntime};
use fleet::storage::db::{PaneFields, Storage};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::os::unix::fs::PermissionsExt;
use std::rc::Rc;
use std::time::Duration;
use tempfile::TempDir;

#[derive(Default)]
struct Table(RefCell<HashMap<i32, ProcessInfo>>);
impl ProcessTable for Table {
    fn process_info(&self, pid: i32) -> Option<ProcessInfo> {
        self.0.borrow().get(&pid).copied()
    }
    fn list_pids(&self) -> Result<Vec<i32>, NativeError> {
        Ok(self.0.borrow().keys().copied().collect())
    }
}

impl Native for Table {
    fn peer_pid(&self, _: std::os::fd::RawFd) -> Result<i32, NativeError> {
        Ok(std::process::id() as i32)
    }
}

struct Rig {
    dir: TempDir,
    storage: Rc<Storage>,
    table: Rc<Table>,
    herdr: Rc<dyn PaneRuntime>,
    panes: Rc<Panes>,
    paused: Rc<Cell<bool>>,
    run_id: i64,
}
impl Rig {
    async fn new(n: usize) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let binary = dir.path().join("hc");
        std::fs::write(&binary, r#"#!/usr/bin/env node
const fs = require('node:fs');
const root = process.env.OBS_ROOT;
require('node:readline').createInterface({input:process.stdin}).on('line', line => {
 const req = JSON.parse(line), state = JSON.parse(fs.readFileSync(root + '/state.json'));
 fs.appendFileSync(root + '/calls', req.method + '\n');
 fs.appendFileSync(root + '/requests', JSON.stringify(req) + '\n');
 fs.appendFileSync(root + '/pids', process.pid + '\n');
 const send = () => {
  let result;
  if (state.error) { console.log(JSON.stringify({jsonrpc:"2.0",id:req.id,error:{message:'offline'}})); return; }
  if (req.method === 'terminal.list') result = state.list ?? {terminals:state.terminals};
  else if (req.method === 'terminal.get') result = state.terminals.find(t => t.address === req.params.terminal);
  else result = {};
  console.log(JSON.stringify({jsonrpc:"2.0",id:req.id,result}));
 };
 setTimeout(send, state.delay ?? 0);
});
"#).unwrap();
        std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o755)).unwrap();
        let storage = Rc::new(open_storage(dir.path().join("fleet.sqlite")).unwrap());
        let (run, _) = storage.begin_run(1).unwrap();
        let table = Rc::new(Table::default());
        let herdr: Rc<dyn PaneRuntime> = Rc::new(create_hc(HcOptions {
            binary: binary.to_string_lossy().into_owned(),
            env: vec![("OBS_ROOT".into(), dir.path().to_string_lossy().into_owned())],
            ..Default::default()
        }));
        let paused = Rc::new(Cell::new(false));
        let panes = create_panes(PaneDeps {
            storage: storage.clone(),
            herdr: herdr.clone(),
            scanner: ProcessScanner::with_interval(table.clone(), 60_000),
            table: table.clone(),
            run_id: run.id,
            socket_path: String::new(),
            env: vec![],
            log: Rc::new(|_| {}),
            on_fatal: Rc::new(|e| panic!("fatal: {e}")),
            paused: {
                let paused = paused.clone();
                Rc::new(move || paused.get())
            },
            stopping: Rc::new(|| false),
            kill_grace_ms: 0,
        });
        let rig = Self {
            dir,
            storage,
            table,
            herdr,
            panes,
            paused,
            run_id: run.id,
        };
        rig.set(json!({"terminals":(0..n).map(terminal).collect::<Vec<_>>()}));
        for i in 0..n {
            rig.add(i).await;
        }
        rig.clear_calls();
        rig
    }
    async fn add(&self, i: usize) {
        let id = format!("s{i}");
        self.table.0.borrow_mut().insert(
            pid(i),
            ProcessInfo {
                ppid: 1,
                pgid: pid(i),
                sid: pid(i),
                started_at_ms: 1234.,
            },
        );
        self.storage
            .begin_session(
                &id,
                self.run_id,
                "claude",
                Some(&PaneFields {
                    agent_name: id.clone(),
                    cwd: "/tmp".into(),
                    thread: None,
                }),
                None,
                None,
                None,
            )
            .unwrap();
        self.storage
            .set_session_pane(&id, "workspace", &format!("t{i}"), "hc")
            .unwrap();
        self.storage
            .set_session_process(&id, i64::from(pid(i)), Some(1234.))
            .unwrap();
        self.panes
            .sweep(&self.storage.session(&id).unwrap().unwrap())
            .await
            .unwrap();
    }
    fn set(&self, state: Value) {
        std::fs::write(self.dir.path().join("state.json"), state.to_string()).unwrap();
    }
    fn state(&self) -> Value {
        serde_json::from_slice(&std::fs::read(self.dir.path().join("state.json")).unwrap()).unwrap()
    }
    fn clear_calls(&self) {
        std::fs::write(self.dir.path().join("calls"), "").unwrap();
    }
    fn calls(&self) -> Vec<String> {
        std::fs::read_to_string(self.dir.path().join("calls"))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }
    fn reader(&self) -> PaneStateFn {
        let panes = self.panes.clone();
        Rc::new(move |id| {
            let panes = panes.clone();
            let id = id.to_owned();
            Box::pin(async move { panes.observe(&id).await })
        })
    }
    async fn read(&self, i: usize) -> BoardPaneState {
        read_pane_state(&self.reader(), &format!("s{i}"), None)
            .await
            .unwrap()
    }
    async fn stop(&self) {
        self.panes.stop().await;
        self.herdr.shutdown().await;
        self.storage.close().unwrap();
    }
}
fn pid(i: usize) -> i32 {
    1_000_000 + i as i32
}
fn terminal(i: usize) -> Value {
    json!({"address":format!("t{i}"), "state":"live", "pid":pid(i),
        "foreground":{"pid":pid(i)+100,"name":"claude"}, "status":{"state":"idle"},
        "labels":{"fleet.agent":format!("a{i}"),"fleet.pid":(pid(i)+100).to_string()}})
}

#[test]
fn eight_sessions_share_one_list_and_no_get() {
    run(async {
        let rig = Rig::new(8).await;
        let results = futures_util::future::join_all((0..8).map(|i| rig.read(i))).await;
        assert_eq!(results, vec![BoardPaneState::Agent(AgentStatus::Idle); 8]);
        assert_eq!(rig.calls(), ["terminal.list"]);
        assert_eq!(rig.read(0).await, BoardPaneState::Agent(AgentStatus::Idle));
        assert_eq!(rig.calls(), ["terminal.list"]);
        rig.stop().await;
    });
}

#[test]
fn a_resume_before_the_walk_leaves_a_working_agent_uninterrupted() {
    run(async {
        let rig = Rig::new(1).await;
        let mut state = rig.state();
        state["terminals"][0]["status"]["state"] = json!("working");
        rig.set(state);
        assert!(rig.panes.interrupt().await.is_empty());
        assert!(!rig.calls().contains(&"terminal.keys".to_string()));
        rig.paused.set(true);
        assert_eq!(rig.panes.interrupt().await, ["s0"]);
        assert!(rig.calls().contains(&"terminal.keys".to_string()));
        rig.stop().await;
    });
}

#[test]
fn a_resume_during_the_walk_sends_no_esc_to_a_working_agent() {
    run(async {
        let rig = Rig::new(1).await;
        let mut state = rig.state();
        state["delay"] = json!(400);
        state["terminals"][0]["status"]["state"] = json!("working");
        rig.set(state);
        rig.paused.set(true);
        let paused = rig.paused.clone();
        let resume = tokio::task::spawn_local(async move {
            tokio::time::sleep(Duration::from_millis(150)).await;
            paused.set(false);
        });
        assert!(rig.panes.interrupt().await.is_empty());
        resume.await.unwrap();
        assert!(!rig.calls().contains(&"terminal.keys".to_string()));
        rig.stop().await;
    });
}

#[test]
fn board_deadline_keeps_shared_observation_and_fresh_reader_alive() {
    run(async {
        let rig = Rig::new(1).await;
        let mut state = rig.state();
        state["delay"] = json!(700);
        state["terminals"][0]["status"]["state"] = json!("working");
        rig.set(state);
        let reader = rig.reader();
        let (board, follower, fresh) = tokio::time::timeout(Duration::from_secs(5), async {
            tokio::join!(
                read_pane_state(&reader, "s0", Some(500)),
                rig.read(0),
                rig.panes.state("s0"),
            )
        })
        .await
        .expect("shared and fresh readers must finish after the board deadline");
        assert_eq!(board.unwrap(), BoardPaneState::Unreadable);
        assert_eq!(follower, BoardPaneState::Agent(AgentStatus::Working));
        assert_eq!(fresh.unwrap(), PaneStatus::Agent(AgentStatus::Working));
        let calls = rig.calls();
        assert_eq!(calls.iter().filter(|m| *m == "terminal.list").count(), 1);
        assert_eq!(calls.iter().filter(|m| *m == "terminal.get").count(), 2);
        rig.stop().await;
    });
}

#[test]
fn malformed_list_is_unreadable_never_gone() {
    run(async {
        let rig = Rig::new(1).await;
        let mut state = rig.state();
        state["list"] = json!({});
        rig.set(state);
        assert_eq!(rig.read(0).await, BoardPaneState::Unreadable);
        rig.stop().await;
    });
}

#[test]
fn working_agent_is_observed() {
    run(async {
        let rig = Rig::new(1).await;
        let mut state = rig.state();
        state["terminals"][0]["status"]["state"] = json!("working");
        rig.set(state);
        assert_eq!(
            rig.read(0).await,
            BoardPaneState::Agent(AgentStatus::Working)
        );
        assert_eq!(
            rig.panes.state("s0").await.unwrap(),
            PaneStatus::Agent(AgentStatus::Working)
        );
        rig.stop().await;
    });
}

#[test]
fn idle_observation_never_replaces_fresh_working_state() {
    run(async {
        let rig = Rig::new(1).await;
        assert_eq!(rig.read(0).await, BoardPaneState::Agent(AgentStatus::Idle));
        let mut state = rig.state();
        state["terminals"][0]["status"]["state"] = json!("working");
        rig.set(state);
        assert_eq!(rig.read(0).await, BoardPaneState::Agent(AgentStatus::Idle));
        assert_eq!(
            rig.panes.state("s0").await.unwrap(),
            PaneStatus::Agent(AgentStatus::Working)
        );
        assert!(rig.calls().iter().any(|method| method == "terminal.get"));
        assert!(
            rig.storage
                .session("s0")
                .unwrap()
                .unwrap()
                .ended_at
                .is_none()
        );
        rig.stop().await;
    });
}

#[test]
fn expired_cache_and_failed_refresh_never_return_idle_or_gone() {
    run(async {
        let rig = Rig::new(1).await;
        assert_eq!(rig.read(0).await, BoardPaneState::Agent(AgentStatus::Idle));
        let mut state = rig.state();
        state["error"] = json!(true);
        rig.set(state);
        tokio::time::sleep(Duration::from_millis(1050)).await;
        assert_eq!(rig.read(0).await, BoardPaneState::Unreadable);
        assert_eq!(rig.read(0).await, BoardPaneState::Unreadable);
        assert_eq!(
            rig.calls().iter().filter(|m| *m == "terminal.list").count(),
            3
        );
        rig.stop().await;
    });
}

#[test]
fn successful_absence_ended_replacement_and_shell_in_front_are_gone() {
    run(async {
        for change in ["absent", "ended", "replacement", "shell", "other-agent"] {
            let rig = Rig::new(1).await;
            let mut state = rig.state();
            match change {
                "absent" => state["terminals"] = json!([]),
                "ended" => state["terminals"][0]["state"] = json!("ended"),
                "replacement" => state["terminals"][0]["pid"] = json!(999999),
                "shell" => {
                    state["terminals"][0]["foreground"] = json!({"pid":pid(0),"name":"-bash"})
                }
                _ => state["terminals"][0]["foreground"]["pid"] = json!(999998),
            }
            rig.set(state);
            assert_eq!(rig.read(0).await, BoardPaneState::Gone, "{change}");
            rig.stop().await;
        }
    });
}

#[test]
fn pid_reuse_is_checked_even_when_list_is_cached() {
    run(async {
        let rig = Rig::new(1).await;
        assert_eq!(rig.read(0).await, BoardPaneState::Agent(AgentStatus::Idle));
        rig.table
            .0
            .borrow_mut()
            .get_mut(&pid(0))
            .unwrap()
            .started_at_ms += 1.;
        assert_eq!(rig.read(0).await, BoardPaneState::Gone);
        assert_eq!(rig.calls(), ["terminal.list"]);
        rig.stop().await;
    });
}

#[test]
fn identity_is_checked_after_the_list_returns() {
    run(async {
        let rig = Rig::new(1).await;
        let mut state = rig.state();
        state["delay"] = json!(150);
        rig.set(state);
        let read = rig.read(0);
        tokio::pin!(read);
        tokio::select! { _ = &mut read => panic!("host should still be pending"), _ = tokio::time::sleep(Duration::from_millis(60)) => {} }
        rig.table
            .0
            .borrow_mut()
            .get_mut(&pid(0))
            .unwrap()
            .started_at_ms += 1.;
        assert_eq!(read.await, BoardPaneState::Gone);
        rig.stop().await;
    });
}

#[test]
fn new_session_cannot_be_declared_absent_by_an_older_snapshot() {
    run(async {
        let rig = Rig::new(1).await;
        assert_eq!(rig.read(0).await, BoardPaneState::Agent(AgentStatus::Idle));
        let mut state = rig.state();
        state["terminals"].as_array_mut().unwrap().push(terminal(1));
        rig.set(state);
        rig.add(1).await;
        rig.clear_calls();
        assert_eq!(rig.read(1).await, BoardPaneState::Agent(AgentStatus::Idle));
        assert_eq!(rig.calls(), ["terminal.list"]);
        rig.stop().await;
    });
}

#[test]
fn dropping_leader_does_not_cancel_another_observer() {
    run(async {
        let rig = Rig::new(2).await;
        let mut state = rig.state();
        state["delay"] = json!(200);
        rig.set(state);
        let panes = rig.panes.clone();
        let leader = tokio::task::spawn_local(async move { panes.observe("s0").await });
        tokio::time::sleep(Duration::from_millis(30)).await;
        let follower = rig.read(1);
        tokio::pin!(follower);
        tokio::select! { _ = &mut follower => panic!("host should still be pending"), _ = tokio::time::sleep(Duration::from_millis(30)) => {} }
        leader.abort();
        let _ = leader.await;
        assert_eq!(follower.await, BoardPaneState::Agent(AgentStatus::Idle));
        assert_eq!(rig.calls(), ["terminal.list"]);
        rig.stop().await;
    });
}

#[test]
fn abandoned_leader_settles_and_stop_cancels_owned_producer() {
    run(async {
        let rig = Rig::new(1).await;
        let mut state = rig.state();
        state["delay"] = json!(10_000);
        rig.set(state);
        let panes = rig.panes.clone();
        let leader = tokio::task::spawn_local(async move { panes.observe("s0").await });
        for _ in 0..100 {
            if !rig.calls().is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(rig.calls(), ["terminal.list"]);
        leader.abort();
        let _ = leader.await;
        tokio::time::timeout(Duration::from_secs(1), rig.stop())
            .await
            .expect("stop must await cancellation, not host deadline");
        assert!(rig.panes.observe("s0").await.is_err());
        let pids = std::fs::read_to_string(rig.dir.path().join("pids")).unwrap();
        for pid in pids.lines().filter_map(|s| s.parse::<i32>().ok()) {
            for _ in 0..100 {
                if fleet::peer::native::kill(pid, 0).is_err() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            assert!(
                fleet::peer::native::kill(pid, 0).is_err(),
                "owned hc process outlived stop: {pid}"
            );
        }
    });
}

#[test]
fn reconnect_signal_and_host_mutation_invalidate_successful_cache() {
    run(async {
        let rig = Rig::new(1).await;
        assert_eq!(rig.read(0).await, BoardPaneState::Agent(AgentStatus::Idle));
        let mut state = rig.state();
        state["terminals"][0]["status"]["state"] = json!("working");
        rig.set(state);
        rig.herdr.invalidate_observations();
        assert_eq!(
            rig.read(0).await,
            BoardPaneState::Agent(AgentStatus::Working)
        );
        let mut state = rig.state();
        state["terminals"][0]["status"]["state"] = json!("blocked");
        rig.set(state);
        rig.herdr.tab_rename("t0", "renamed").await.unwrap();
        assert_eq!(
            rig.read(0).await,
            BoardPaneState::Agent(AgentStatus::Blocked)
        );
        assert_eq!(
            rig.calls().iter().filter(|m| *m == "terminal.list").count(),
            3
        );
        rig.stop().await;
    });
}

#[test]
fn malformed_entries_and_missing_foreground_do_not_prove_absence() {
    run(async {
        for list in [
            json!({"terminals":[null]}),
            json!({"terminals":[{}]}),
            json!({"terminals":[{"address":"t0","state":"garbage","pid":pid(0)}]}),
            json!({"terminals":[{"address":"t0","state":"live","pid":pid(0),"labels":[]}]}),
            json!({"terminals":[terminal(0), terminal(0)]}),
            json!({"terminals":[{"address":"t0","state":"live","pid":pid(0),"labels":{"fleet.agent":"a0"}}]}),
        ] {
            let rig = Rig::new(1).await;
            let mut state = rig.state();
            state["list"] = list;
            rig.set(state);
            assert_eq!(rig.read(0).await, BoardPaneState::Unreadable);
            rig.stop().await;
        }
    });
}

#[test]
fn token_report_reads_fresh_state_and_sends_nothing_after_failure() {
    run(async {
        use fleet::daemon::tokens::{TokensOptions, create_tokens};
        let rig = Rig::new(1).await;
        assert_eq!(rig.read(0).await, BoardPaneState::Agent(AgentStatus::Idle));
        let panes = rig.panes.clone();
        let tokens = create_tokens(TokensOptions {
            storage: rig.storage.clone(),
            herdr: rig.herdr.clone(),
            pane_state: Rc::new(move |id| {
                let panes = panes.clone();
                let id = id.to_owned();
                Box::pin(async move { panes.state(&id).await })
            }),
            project_of: Rc::new(|_| None),
            log: Rc::new(|_| {}),
            on_fatal: Rc::new(|e| panic!("{e}")),
            sweep_ms: None,
            now: None,
        });
        let mut state = rig.state();
        state["terminals"][0]["status"]["state"] = json!("working");
        rig.set(state);
        rig.clear_calls();
        tokens.sweep().await;
        assert!(rig.calls().iter().any(|m| m == "terminal.get"));
        assert!(rig.calls().iter().any(|m| m == "terminal.label"));
        let requests = std::fs::read_to_string(rig.dir.path().join("requests")).unwrap();
        let report: Value = requests
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .find(|request| request["method"] == "terminal.label")
            .unwrap();
        assert_eq!(report["params"]["labels"]["fleet.state"], "working");
        assert_eq!(
            rig.read(0).await,
            BoardPaneState::Agent(AgentStatus::Working)
        );
        rig.clear_calls();
        let mut state = rig.state();
        state["error"] = json!(true);
        rig.set(state);
        tokens.sweep().await;
        assert_eq!(rig.calls(), ["terminal.get"]);
        assert_eq!(rig.read(0).await, BoardPaneState::Unreadable);
        tokens.stop().await;
        rig.stop().await;
    });
}

#[test]
fn actual_board_wiring_batches_eight_existing_sessions() {
    run(async {
        use common::{FleetFixture, write_fleet};
        use fleet::daemon::daemon::{DaemonOptions, start_daemon};
        let rig = Rig::new(8).await;
        rig.panes.stop().await;
        rig.herdr.shutdown().await;
        let owner = std::process::id() as i32;
        rig.table.0.borrow_mut().insert(
            owner,
            ProcessInfo {
                ppid: 1,
                pgid: owner,
                sid: owner,
                started_at_ms: 0.,
            },
        );
        let binary = rig.dir.path().join("hc");
        let config = write_fleet(FleetFixture {
            toml: Some(format!(
                "timezone = \"UTC\"\nruntime = \"hc\"\n[binaries]\nnode = \"/usr/bin/env\"\nherdr = \"/usr/bin/false\"\nhc = \"{}\"\n",
                binary.display()
            )),
            ..Default::default()
        });
        let mut options = DaemonOptions::new(
            config.config_dir(),
            rig.dir.path().to_path_buf(),
            Rc::new(|e| panic!("{e}")),
        );
        let table = rig.table.clone();
        options.native = Some(Rc::new(move || Ok(table.clone())));
        options.runtime.hc_env = vec![(
            "OBS_ROOT".into(),
            rig.dir.path().to_string_lossy().into_owned(),
        )];
        options.token_sweep_ms = Some(60_000);
        let daemon = start_daemon(options).await.unwrap();
        // The token worker sweeps once at startup. Let that separate, fresh
        // consumer finish before counting calls belonging to the board.
        tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                if rig
                    .calls()
                    .iter()
                    .filter(|method| *method == "terminal.label")
                    .count()
                    == 8
                {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("initial token reports");
        tokio::time::sleep(Duration::from_millis(100)).await;
        rig.clear_calls();
        let board = common::support::call(
            &rig.dir.path().join("fleet.sock"),
            json!({"method":"board"}),
        )
        .await;
        assert_eq!(board["ok"], true, "{board}");
        assert_eq!(
            board["result"]["panes"].as_array().unwrap().len(),
            8,
            "{board}"
        );
        assert_eq!(rig.calls(), ["terminal.list"]);
        daemon.stop().await.unwrap();
        rig.storage.close().unwrap();
    });
}

#[path = "common/threads.rs"]
mod support;

#[test]
fn lifecycle_sweep_does_not_sleep_or_end_a_now_working_cached_idle_session() {
    run(async {
        use fleet::storage::db::{NewThread, ThreadFields, ThreadState};
        let rig = Rig::new(2).await;
        for (id, parent, session) in [("p", None, "s0"), ("c", Some("p"), "s1")] {
            rig.storage
                .record_thread(&NewThread {
                    id: id.into(),
                    project: "p1".into(),
                    slug: id.into(),
                    repo: None,
                    dir: rig.dir.path().to_string_lossy().into_owned(),
                    task: "do it".into(),
                    created_by: "owner".into(),
                    kind: None,
                    parent: parent.map(str::to_owned),
                    model: None,
                    effort: None,
                    harness: None,
                    profile: None,
                    done_when: None,
                })
                .unwrap();
            rig.storage.prepare_thread(id, None).unwrap();
            rig.storage
                .set_thread_state(
                    id,
                    ThreadState::Working,
                    &ThreadFields {
                        session_id: Some(session.into()),
                        error: None,
                    },
                )
                .unwrap();
        }
        let env = support::setup_with(
            vec![support::project_with(|project| {
                project.rules.question_answered = Some(true);
            })],
            |deps| {
                deps.storage = rig.storage.clone();
                deps.panes = Rc::new(rig.panes.clone());
                deps.sleep_after_ms = Some(0);
            },
        );
        assert_eq!(rig.read(0).await, BoardPaneState::Agent(AgentStatus::Idle));
        let mut state = rig.state();
        for terminal in state["terminals"].as_array_mut().unwrap() {
            terminal["status"]["state"] = json!("working");
        }
        rig.set(state);
        rig.clear_calls();
        std::fs::write(rig.dir.path().join("requests"), "").unwrap();
        env.threads.sweep().await.unwrap();
        assert_eq!(
            rig.storage.thread("p").unwrap().unwrap().state,
            ThreadState::Working
        );
        assert!(
            rig.storage
                .session("s0")
                .unwrap()
                .unwrap()
                .ended_at
                .is_none()
        );
        assert!(rig.calls().iter().any(|m| m == "terminal.get"));
        assert!(!rig.calls().iter().any(|m| m == "terminal.close"));
        let requests = std::fs::read_to_string(rig.dir.path().join("requests")).unwrap();
        assert!(
            requests
                .lines()
                .map(|line| serde_json::from_str::<Value>(line).unwrap())
                .any(|request| request["method"] == "terminal.get"
                    && request["params"]["terminal"] == "t0")
        );
        env.threads.stop().await;
        rig.stop().await;
    });
}

#[test]
fn abandoned_observer_still_fills_then_expires_the_owned_cache() {
    run(async {
        let rig = Rig::new(1).await;
        let mut state = rig.state();
        state["delay"] = json!(150);
        rig.set(state);
        let panes = rig.panes.clone();
        let leader = tokio::task::spawn_local(async move { panes.observe("s0").await });
        tokio::time::sleep(Duration::from_millis(50)).await;
        leader.abort();
        let _ = leader.await;
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(rig.read(0).await, BoardPaneState::Agent(AgentStatus::Idle));
        assert_eq!(rig.calls(), ["terminal.list"]);
        tokio::time::sleep(Duration::from_secs(1)).await;
        let mut state = rig.state();
        state["error"] = json!(true);
        state["delay"] = json!(0);
        rig.set(state);
        assert_eq!(rig.read(0).await, BoardPaneState::Unreadable);
        assert_eq!(rig.calls(), ["terminal.list", "terminal.list"]);
        rig.stop().await;
    });
}

#[test]
fn invalidated_pending_reply_cannot_overwrite_a_new_generation() {
    run(async {
        let rig = Rig::new(1).await;
        let mut state = rig.state();
        state["delay"] = json!(200);
        rig.set(state);
        let old = rig.read(0);
        tokio::pin!(old);
        tokio::select! { _ = &mut old => panic!("host should still be pending"), _ = tokio::time::sleep(Duration::from_millis(50)) => {} }
        rig.herdr.invalidate_observations();
        let mut state = rig.state();
        state["delay"] = json!(0);
        state["terminals"][0]["status"]["state"] = json!("working");
        rig.set(state);
        assert_eq!(
            rig.read(0).await,
            BoardPaneState::Agent(AgentStatus::Working)
        );
        assert_eq!(old.await, BoardPaneState::Unreadable);
        assert_eq!(
            rig.read(0).await,
            BoardPaneState::Agent(AgentStatus::Working)
        );
        assert_eq!(rig.calls(), ["terminal.list", "terminal.list"]);
        rig.stop().await;
    });
}

#[test]
fn hc_observation_works_on_current_thread_without_local_set() {
    let dir = run(async {
        let rig = Rig::new(1).await;
        rig.stop().await;
        rig.dir
    });
    let hc = fleet::runtime::hc::create_hc(HcOptions {
        binary: dir.path().join("hc").to_string_lossy().into_owned(),
        env: vec![("OBS_ROOT".into(), dir.path().to_string_lossy().into_owned())],
        ..Default::default()
    });
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    assert_eq!(runtime.block_on(hc.observe_panes()).unwrap().len(), 1);
    runtime.block_on(hc.shutdown());
}

#[test]
fn sweep_deduplicates_working_pane_state_reads_within_a_single_sweep() {
    run(async {
        use fleet::storage::db::{NewThread, ThreadFields, ThreadState};
        let rig = Rig::new(2).await;
        let mut state = rig.state();
        for terminal in state["terminals"].as_array_mut().unwrap() {
            terminal["status"]["state"] = json!("working");
        }
        rig.set(state);
        for (id, parent, session) in [("p", None, "s0"), ("c", Some("p"), "s1")] {
            rig.storage
                .record_thread(&NewThread {
                    id: id.into(),
                    project: "p1".into(),
                    slug: id.into(),
                    repo: None,
                    dir: rig.dir.path().to_string_lossy().into_owned(),
                    task: "do it".into(),
                    created_by: "owner".into(),
                    kind: None,
                    parent: parent.map(str::to_owned),
                    model: None,
                    effort: None,
                    harness: None,
                    profile: None,
                    done_when: None,
                })
                .unwrap();
            rig.storage.prepare_thread(id, None).unwrap();
            rig.storage
                .set_thread_state(
                    id,
                    ThreadState::Working,
                    &ThreadFields {
                        session_id: Some(session.into()),
                        error: None,
                    },
                )
                .unwrap();
        }
        let env = support::setup_with(
            vec![support::project_with(|project| {
                project.rules.question_answered = Some(true);
            })],
            |deps| {
                deps.storage = rig.storage.clone();
                deps.panes = Rc::new(rig.panes.clone());
                deps.sleep_after_ms = Some(0);
                deps.turn = Some(Rc::new(|_, _, _, _| Box::pin(async { Ok(None) })));
            },
        );
        rig.clear_calls();
        std::fs::write(rig.dir.path().join("requests"), "").unwrap();
        env.threads.sweep().await.unwrap();
        let requests = std::fs::read_to_string(rig.dir.path().join("requests")).unwrap();
        let t0_gets = requests
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .filter(|request| {
                request["method"] == "terminal.get" && request["params"]["terminal"] == "t0"
            })
            .count();
        let t1_gets = requests
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .filter(|request| {
                request["method"] == "terminal.get" && request["params"]["terminal"] == "t1"
            })
            .count();
        // One `panes.state()` call per working session (2 `terminal.get` RPCs: prove + agent_get),
        // reused across failed_turn, rotation, workers, and coordinators within the same sweep.
        assert_eq!(t0_gets, 2, "expected single fresh state read for t0");
        assert_eq!(t1_gets, 2, "expected single fresh state read for t1");
        env.threads.stop().await;
        rig.stop().await;
    });
}
