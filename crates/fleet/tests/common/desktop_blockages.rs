//! Dated observations over the real storage schema, pane manager and runtime
//! adapters. The processes are synthetic and both hosts are inert scripts.
use super::super::desktop_attention::LIFETIME_MS;
use super::super::panes::{PaneDeps, PaneStatus, Seed, create_panes};
use super::*;
use crate::database::open_storage;
use crate::harness::run::ProcessScanner;
use crate::peer::native::{NativeError, ProcessInfo, ProcessTable};
use crate::runtime::hc::{HcOptions, create_hc};
use crate::runtime::herdr::{HerdrOptions, create_herdr};
use crate::runtime::{AgentStatus, PaneRuntime};
use crate::storage::db::PaneFields;
use crate::time::iso_string;
use rusqlite::{Connection, params};
use serde_json::json;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fs;
use std::future::Future;
use std::os::unix::fs::PermissionsExt;
use tokio::time::Instant;

const NOW: i64 = 1_790_000_000_000;
const STARTED: f64 = 1234.;
/// Part of every workspace, folder, session id and host message. No reply may
/// carry it.
const SECRET: &str = "customer-private";

const HC: &str = r#"#!/usr/bin/env node
const fs = require('node:fs');
const root = process.env.OBS_ROOT;
require('node:readline').createInterface({input:process.stdin}).on('line', line => {
 const req = JSON.parse(line), state = JSON.parse(fs.readFileSync(root + '/state.json'));
 fs.appendFileSync(root + '/calls', req.method + '\n');
 const reply = state.error ? {error:{message:state.error}} : {result:req.method === 'terminal.list' ? {terminals:state.terminals} : {}};
 setTimeout(() => console.log(JSON.stringify({jsonrpc:'2.0',id:req.id,...reply})), state.delay ?? 0);
});
"#;

/// Reads the last argument as the pane and answers from its file. `marks`
/// counts the commands running together. On Linux one that Fleet killed takes a
/// moment to go: with `settled`, a slow one counts those still there after 0.2 s.
const HERDR: &str = r#"#!/bin/sh
for pane; do :; done
echo "$1 $2 $pane" >> "$OBS_ROOT/calls"
if [ -f "$OBS_ROOT/slow" ]; then exec sleep "$(cat "$OBS_ROOT/slow")"; fi
if [ -f "$OBS_ROOT/mixed" ]; then
  : > "$OBS_ROOT/marks/$$"
  # A timed-out process cannot remove its marker. Count only live commands.
  n=0
  for mark in "$OBS_ROOT/marks/"*; do
    if kill -0 "${mark##*/}" 2>/dev/null; then n=$((n+1)); fi
  done
  echo "$n" >> "$OBS_ROOT/together"
  case "$pane" in
    *0|*5) ;; # Fast panes complete even on a busy runner.
    *) exec sleep 3 ;;
  esac
fi
if [ -f "$OBS_ROOT/settled" ]; then
  : > "$OBS_ROOT/marks/$$"
  case "$pane" in
    *0) ;; # With more fast panes, five commands at once go unseen.
    *)
      seen=
      for mark in "$OBS_ROOT/marks/"*; do
        if kill -0 "${mark##*/}" 2>/dev/null; then seen="$seen ${mark##*/}"; fi
      done
      sleep 0.2
      n=0
      for pid in $seen; do if kill -0 "$pid" 2>/dev/null; then n=$((n+1)); fi; done
      echo "$n" >> "$OBS_ROOT/together"
      exec sleep 3
      ;;
  esac
fi
file="$OBS_ROOT/$1-$pane"
if [ "$1" = agent ] && [ -f "$file.swap" ]; then mv "$file.swap" "$OBS_ROOT/pane-$pane"; fi
if [ -f "$file.err" ]; then cat "$file.err" >&2; exit "$(cat "$file.code")"; fi
exec cat "$file"
"#;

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

struct Rig {
    dir: tempfile::TempDir,
    raw: Connection,
    storage: Rc<Storage>,
    table: Rc<Table>,
    panes: Rc<Panes>,
    clock: Rc<Cell<i64>>,
    read: Rc<DesktopBlockages>,
    run_id: i64,
}

fn pid(i: usize) -> i32 {
    1_000_000 + i as i32
}

fn id(i: usize) -> String {
    format!("{SECRET}-s{i}")
}

fn seeded() -> Seed {
    Seed {
        started: Some(STARTED),
        ..Seed::default()
    }
}

/// What `hc terminal.list` says of pane `i`.
fn terminal(i: usize, status: &str) -> Value {
    json!({"address":format!("t{i}"), "state":"live", "pid":pid(i), "created_ms":10, "status_ms":20,
        "foreground":{"pid":pid(i)+500_000,"name":"claude"}, "status":{"state":status},
        "labels":{"fleet.agent":"iris","fleet.pid":(pid(i)+500_000).to_string(),
            "fleet.workspace":SECRET}})
}

impl Rig {
    fn new(host: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("marks")).unwrap();
        let binary = dir.path().join("host");
        fs::write(&binary, if host == "hc" { HC } else { HERDR }).unwrap();
        fs::set_permissions(&binary, fs::Permissions::from_mode(0o755)).unwrap();
        let binary = binary.to_string_lossy().into_owned();
        let env = vec![(
            "OBS_ROOT".to_string(),
            dir.path().to_string_lossy().into_owned(),
        )];
        let herdr: Rc<dyn PaneRuntime> = if host == "hc" {
            Rc::new(create_hc(HcOptions {
                binary,
                env,
                ..Default::default()
            }))
        } else {
            Rc::new(create_herdr(HerdrOptions {
                binary,
                session: None,
                env,
            }))
        };
        let path = dir.path().join("fleet.sqlite");
        let storage = Rc::new(open_storage(&path).unwrap());
        let (run, _) = storage.begin_run(1).unwrap();
        let table = Rc::new(Table::default());
        let panes = create_panes(PaneDeps {
            storage: Rc::clone(&storage),
            herdr,
            scanner: ProcessScanner::with_interval(table.clone(), 600_000),
            table: table.clone(),
            run_id: run.id,
            socket_path: String::new(),
            env: vec![],
            log: Rc::new(|line| panic!("nothing is logged: {line}")),
            on_fatal: Rc::new(|e| panic!("fatal: {e}")),
            paused: Rc::new(|| false),
            stopping: Rc::new(|| false),
            kill_grace_ms: 0,
        });
        let raw = Connection::open(path).unwrap();
        raw.execute_batch("PRAGMA foreign_keys=OFF").unwrap();
        let mut rig = Self {
            dir,
            raw,
            read: Rc::new(DesktopBlockages::new(
                Rc::clone(&storage),
                Rc::clone(&panes),
            )),
            storage,
            table,
            panes,
            clock: Rc::new(Cell::new(NOW)),
            run_id: run.id,
        };
        rig.timed(Duration::from_secs(30), Duration::from_secs(10));
        rig.terminals(&[]);
        rig
    }

    /// A reader of its own, as after a daemon restart.
    fn timed(&mut self, budget: Duration, read: Duration) {
        let clock = Rc::clone(&self.clock);
        let mut next = DesktopBlockages::new(Rc::clone(&self.storage), Rc::clone(&self.panes));
        next.clock = Box::new(move || clock.get());
        next.budget = budget;
        next.read = read;
        self.read = Rc::new(next);
    }

    /// The delays of the shipped reader.
    fn shipped(&mut self) {
        self.timed(BUDGET, READ);
    }

    fn file(&self, name: &str, text: impl AsRef<[u8]>) {
        fs::write(self.dir.path().join(name), text).unwrap();
    }

    fn lines(&self, name: &str) -> Vec<String> {
        fs::read_to_string(self.dir.path().join(name))
            .unwrap_or_default()
            .lines()
            .map(|line| line.trim().to_owned())
            .collect()
    }

    fn terminals(&self, terminals: &[Value]) {
        self.hc(json!({"terminals":terminals}));
    }

    fn hc(&self, state: Value) {
        self.file("state.json", state.to_string());
    }

    /// What herdr says of pane `i`.
    fn pane(&self, i: usize, status: &str) {
        self.process(i, pid(i), pid(i) + 500_000);
        self.agent(i, status, &format!("t{i}"), SECRET);
    }

    fn process(&self, i: usize, shell: i32, front: i32) {
        self.file(&format!("pane-t{i}"), info(shell, front));
    }

    fn agent(&self, i: usize, status: &str, pane: &str, workspace: &str) {
        let agent = json!({"result":{"agent":{"name":"iris","agent_status":status,
            "pane_id":pane,"workspace_id":workspace}}});
        self.file(&format!("agent-t{i}"), agent.to_string());
    }

    fn fails(&self, file: &str, code: i32, stderr: &str) {
        self.file(&format!("{file}.err"), stderr);
        self.file(&format!("{file}.code"), code.to_string());
    }

    /// An open session with its process, without any pane in the manager.
    fn session(&self, i: usize, name: &str, runtime: Option<&str>) {
        self.table.0.borrow_mut().insert(
            pid(i),
            ProcessInfo {
                ppid: 1,
                pgid: pid(i),
                sid: pid(i),
                started_at_ms: STARTED,
            },
        );
        let pane = PaneFields {
            agent_name: name.into(),
            cwd: format!("/{SECRET}"),
            thread: None,
        };
        self.storage
            .begin_session(&id(i), self.run_id, "claude", Some(&pane), None, None, None)
            .unwrap();
        self.set(
            i,
            "workspace_id=?2, pane_id=?3, runtime=?4, pid=?5, pid_started_at_ms=?6, started_at=?7",
            params![
                id(i),
                SECRET,
                format!("t{i}"),
                runtime,
                pid(i),
                STARTED,
                iso_string(NOW - 3_600_000 + i as i64 * 1000)
            ],
        );
    }

    fn set(&self, _i: usize, columns: &str, values: impl rusqlite::Params) {
        let sql = format!("UPDATE sessions SET {columns} WHERE id=?1");
        assert_eq!(self.raw.execute(&sql, values).unwrap(), 1);
    }

    fn seed(&self, i: usize, seed: Seed) {
        let session = self.storage.session(&id(i)).unwrap().unwrap();
        self.panes.seed(&session, seed);
    }

    /// An open session whose pane the manager controls.
    fn open(&self, i: usize, name: &str) {
        self.session(i, name, Some(self.panes.runtime_name()));
        self.seed(i, seeded());
    }

    fn epoch(&self) -> String {
        self.storage.journal_epoch().unwrap()
    }

    async fn ask(&self, params: Value) -> CallResult<Value> {
        ask(&self.read, params).await
    }

    async fn call(&self, params: Value) -> Value {
        self.ask(params).await.unwrap()
    }

    async fn first(&self) -> Value {
        let page = self.call(json!({"epoch":self.epoch()})).await;
        assert_eq!(page["state"], "page", "{page}");
        page
    }

    async fn next(&self, page: &Value) -> Value {
        self.call(json!({"epoch":self.epoch(),"instance":page["instance"],"cursor":page["next"]}))
            .await
    }

    async fn stop(self) {
        self.panes.runtime().shutdown().await;
    }
}

fn info(shell: i32, front: i32) -> String {
    json!({"result":{"process_info":{"shell_pid":shell,"foreground_process_group_id":front,
        "foreground_processes":[]}}})
    .to_string()
}

/// Every reply keeps its closed shape, its sums and its silence.
async fn ask(read: &Rc<DesktopBlockages>, params: Value) -> CallResult<Value> {
    let reply = Rc::clone(read)
        .call(Some(params), Rc::new(AbortSignal::default()))
        .await;
    let said = format!("{reply:?}");
    for private in [SECRET, "\"t0\"", "1000000", "workspace", "stderr", "/"] {
        assert!(!said.contains(private), "{private}: {said}");
    }
    if let Ok(page) = &reply
        && page["state"] == "page"
    {
        assert!(page.to_string().len() < 256 * 1024);
        let n = |key: &str| page["counts"][key].as_u64().unwrap();
        assert_eq!(n("open"), n("blocked") + n("clear") + n("unresolved"));
        let reasons = page["counts"]["reasons"].as_object().unwrap();
        assert_eq!(reasons.len(), 10);
        assert_eq!(
            reasons.values().map(|v| v.as_u64().unwrap()).sum::<u64>(),
            n("unresolved")
        );
        assert_eq!(
            page["partial"],
            n("blocked") > 0 || n("unresolved") > 0,
            "{page}"
        );
        assert_eq!(
            page["observed"].as_u64().unwrap() + page["omitted"].as_u64().unwrap(),
            n("blocked")
        );
    }
    reply
}

fn run<F: Future>(work: F) -> F::Output {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    tokio::task::LocalSet::new().block_on(&runtime, work)
}

/// `open`, `blocked`, `clear`, `unresolved`.
fn counts(page: &Value) -> [u64; 4] {
    ["open", "blocked", "clear", "unresolved"].map(|key| page["counts"][key].as_u64().unwrap())
}

/// The reasons that are not zero.
fn reasons(page: &Value) -> Value {
    let all = page["counts"]["reasons"].as_object().unwrap();
    Value::Object(
        all.iter()
            .filter(|(_, n)| **n != json!(0))
            .map(|(k, n)| (k.clone(), n.clone()))
            .collect(),
    )
}

fn stale(reply: &Value) -> bool {
    *reply == json!({"version":1,"state":"stale"})
}

#[test]
fn every_open_session_counts_once_with_its_own_reason() {
    run(async {
        let t = Rig::new("hc");
        for (i, name) in ["iris", "iris", "noor", "noor"].iter().enumerate() {
            t.open(i, name);
        }
        // Someone else's runtime, one kept from before runtimes were recorded,
        // and one that has no pane yet.
        t.session(4, "iris", Some("herdr"));
        t.session(5, "iris", None);
        t.session(6, "iris", None);
        t.set(6, "pane_id=NULL, workspace_id=NULL", [id(6)]);
        for (i, seed) in [
            (
                7,
                Seed {
                    starting: true,
                    ..seeded()
                },
            ),
            (
                8,
                Seed {
                    closing: true,
                    ..seeded()
                },
            ),
            (
                9,
                Seed {
                    dialog: true,
                    ..seeded()
                },
            ),
        ] {
            t.session(i, "iris", Some("hc"));
            t.seed(i, seed);
        }
        // Open in the database, unknown to the manager.
        t.session(10, "iris", Some("hc"));
        // A one-shot session is no pane agent.
        t.storage
            .begin_session("one-shot", t.run_id, "claude", None, None, None, None)
            .unwrap();
        let mut seen: Vec<_> = (0..11).map(|i| terminal(i, "blocked")).collect();
        seen[2] = terminal(2, "working");
        seen[3] = terminal(3, "idle");
        t.terminals(&seen);
        let page = t.first().await;
        assert_eq!(counts(&page), [11, 2, 2, 7]);
        assert_eq!(
            reasons(&page),
            json!({"foreign":2,"transition":3,"dialog":1,"identity":1})
        );
        assert!(t.panes.shows_dialog(&id(9)));
        assert_eq!(t.lines("calls"), ["terminal.list"]);
        // Two homonyms: a rank among the open sessions of that name, an
        // opening time and a reference each.
        let rows = page["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 2);
        for (i, row) in rows.iter().enumerate() {
            let reference = row["reference"].as_str().unwrap();
            assert!(hex(reference, 64));
            assert_eq!(
                *row,
                json!({"reference":reference,"agent":"iris","rank":{"ordinal":i + 1,"total":9},
                    "openedAt":NOW - 3_600_000 + i as i64 * 1000,"state":"blockedOrError"})
            );
        }
        assert_ne!(rows[0]["reference"], rows[1]["reference"]);
        assert_eq!(page["next"], Value::Null);
        t.stop().await;
    });
}

#[test]
fn hc_gives_one_reason_for_each_terminal_it_cannot_settle() {
    run(async {
        let t = Rig::new("hc");
        for i in 0..9 {
            t.open(i, "iris");
        }
        let mut seen: Vec<_> = (0..9).map(|i| terminal(i, "blocked")).collect();
        seen[1]["pid"] = json!(pid(1) + 7);
        seen[2]["labels"]["fleet.workspace"] = json!("elsewhere");
        seen[3]["labels"]
            .as_object_mut()
            .unwrap()
            .remove("fleet.workspace");
        seen[4]["foreground"] = json!({"pid":pid(4),"name":"-zsh"});
        seen[5]["status"]["state"] = json!("resting");
        seen[6]["status"]["state"] = json!("error");
        // Another terminal took the place of `t7` and only carries its name.
        seen[7]["address"] = json!("t70");
        seen[7]["labels"]["name"] = json!("t7");
        seen[7]["labels"]["fleet.agent"] = json!("t7");
        seen[8]["state"] = json!("ended");
        t.terminals(&seen);
        let page = t.first().await;
        assert_eq!(counts(&page), [9, 2, 0, 7]);
        assert_eq!(
            reasons(&page),
            json!({"identity":3,"background":2,"pane":1,"unknown":1})
        );
        assert!(
            page["rows"]
                .as_array()
                .unwrap()
                .iter()
                .all(|row| row["state"] == "blockedOrError")
        );
        assert_eq!(t.lines("calls"), ["terminal.list"]);
        t.stop().await;
    });
}

#[test]
fn an_unknown_start_time_or_a_missing_process_is_never_an_identity() {
    run(async {
        let t = Rig::new("hc");
        // Neither side knows when pane 0 started, and its process is gone:
        // nothing equals nothing.
        t.session(0, "iris", Some("hc"));
        t.set(0, "pid_started_at_ms=NULL", [id(0)]);
        t.seed(0, Seed::default());
        t.table.0.borrow_mut().remove(&pid(0));
        // Here the process exists but nobody recorded its start.
        t.session(1, "iris", Some("hc"));
        t.set(1, "pid_started_at_ms=NULL", [id(1)]);
        t.seed(1, Seed::default());
        // A reused pid, then a process that ended.
        t.open(2, "iris");
        t.table
            .0
            .borrow_mut()
            .get_mut(&pid(2))
            .unwrap()
            .started_at_ms += 1.;
        t.open(3, "iris");
        t.table.0.borrow_mut().remove(&pid(3));
        // A start time that is no time at all, on both sides.
        for (i, start) in [(4, 0.), (5, f64::INFINITY)] {
            t.session(i, "iris", Some("hc"));
            t.set(i, "pid_started_at_ms=?2", params![id(i), start]);
            t.seed(
                i,
                Seed {
                    started: Some(start),
                    ..Seed::default()
                },
            );
            t.table
                .0
                .borrow_mut()
                .get_mut(&pid(i))
                .unwrap()
                .started_at_ms = start;
        }
        // The record and the manager name different panes.
        t.open(6, "iris");
        t.set(6, "pane_id='t60'", [id(6)]);
        t.terminals(&(0..7).map(|i| terminal(i, "blocked")).collect::<Vec<_>>());
        let page = t.first().await;
        assert_eq!(counts(&page), [7, 0, 0, 7]);
        assert_eq!(reasons(&page), json!({"identity":7}));
        assert_eq!(page["rows"], json!([]));
        assert_eq!(t.lines("calls"), [""; 0], "no host is asked for nothing");
        t.stop().await;
    });
}

#[test]
fn a_session_of_an_earlier_run_is_observed_and_one_pane_holds_one_session() {
    run(async {
        let t = Rig::new("hc");
        t.open(0, "iris");
        t.set(0, "run_id=run_id+40", [id(0)]);
        // Two open sessions claim pane `t1`: neither may be named.
        for i in [1, 2] {
            t.session(i, "noor", Some("hc"));
        }
        t.set(2, "pane_id='t1', pid=?2", params![id(2), pid(1)]);
        for i in [1, 2] {
            t.seed(i, seeded());
        }
        t.terminals(&[terminal(0, "blocked"), terminal(1, "blocked")]);
        let page = t.first().await;
        assert_eq!(counts(&page), [3, 1, 0, 2]);
        assert_eq!(reasons(&page), json!({"pane":2}));
        assert_eq!(page["rows"][0]["agent"], "iris");
        t.stop().await;
    });
}

#[test]
fn no_session_is_told_apart_from_no_block() {
    run(async {
        let t = Rig::new("hc");
        let empty = t.first().await;
        assert_eq!(counts(&empty), [0; 4]);
        assert_eq!(empty["partial"], false);
        assert_eq!(
            (&empty["evaluatedAt"], &empty["observedAt"]),
            (&json!(NOW), &json!(NOW))
        );
        assert_eq!(t.lines("calls"), [""; 0]);
        t.open(0, "iris");
        t.terminals(&[terminal(0, "working")]);
        let clear = t.first().await;
        assert_eq!(counts(&clear), [1, 0, 1, 0]);
        assert_eq!(clear["partial"], false);
        t.session(1, "iris", Some("herdr"));
        let partial = t.first().await;
        assert_eq!(counts(&partial), [2, 0, 1, 1]);
        assert_eq!(partial["partial"], true);
        t.stop().await;
    });
}

#[test]
fn an_unsafe_name_is_left_out() {
    run(async {
        let t = Rig::new("hc");
        t.open(0, &format!("/{SECRET}/x"));
        t.set(0, "agent_name=?2", params![id(0), format!("/{SECRET}/x")]);
        t.open(1, "iris");
        t.set(1, "agent_name=NULL, cwd=NULL", [id(1)]);
        t.terminals(&[terminal(0, "blocked"), terminal(1, "blocked")]);
        let page = t.first().await;
        assert_eq!(counts(&page), [2, 2, 0, 0]);
        for (i, row) in page["rows"].as_array().unwrap().iter().enumerate() {
            assert_eq!(row["agent"], Value::Null);
            assert_eq!(row["rank"], json!({"ordinal":i + 1,"total":2}));
        }
        t.stop().await;
    });
}

#[test]
fn the_101st_blocked_agent_is_on_a_second_dated_page() {
    run(async {
        let t = Rig::new("hc");
        let mut seen = Vec::new();
        for i in 0..103 {
            t.open(i, "iris");
            seen.push(terminal(i, if i >= 101 { "working" } else { "blocked" }));
        }
        t.terminals(&seen);
        let first = t.first().await;
        assert_eq!(counts(&first), [103, 101, 2, 0]);
        assert_eq!(
            (&first["observed"], &first["omitted"]),
            (&json!(100), &json!(1))
        );
        assert_eq!(first["rows"].as_array().unwrap().len(), 100);
        // Idle and working come and go without touching the list.
        seen[101] = terminal(101, "idle");
        seen[101]["status_ms"] = json!(99);
        seen[102]["status"]["state"] = json!("done");
        t.terminals(&seen);
        t.clock.set(NOW + 60_000);
        let second = t.next(&first).await;
        assert_eq!(second["state"], "page", "{second}");
        assert_eq!(second["evaluatedAt"], NOW);
        assert_eq!(second["observedAt"], NOW + 60_000);
        assert_eq!(counts(&second), [103, 101, 2, 0]);
        assert_eq!(
            (&second["observed"], &second["omitted"]),
            (&json!(101), &json!(0))
        );
        assert_eq!(second["next"], Value::Null);
        assert_eq!(second["rows"][0]["openedAt"], NOW - 3_500_000);
        assert_eq!(t.lines("calls"), ["terminal.list"; 2]);
        // Two minutes count from the first page. The second renews nothing.
        t.clock.set(NOW + LIFETIME_MS - 1);
        assert_eq!(t.next(&first).await["state"], "page");
        t.clock.set(NOW + LIFETIME_MS);
        assert!(stale(&t.next(&first).await));
        t.stop().await;
    });
}

#[test]
fn any_change_to_the_blocked_rows_or_to_the_coverage_ends_the_traversal() {
    run(async {
        let t = Rig::new("hc");
        let mut seen = Vec::new();
        for i in 0..102 {
            t.open(i, "iris");
            seen.push(terminal(i, "blocked"));
        }
        seen[101] = terminal(101, "working");
        t.terminals(&seen);
        let first = t.first().await;
        for (change, i, key, value) in [
            ("left", 3, "status", json!({"state":"working"})),
            ("joined", 101, "status", json!({"state":"blocked"})),
            ("unknown", 101, "status", json!({"state":"resting"})),
            // Blocked, working, blocked again between two reads.
            ("blocked again", 3, "status_ms", json!(21)),
            ("recreated", 3, "created_ms", json!(11)),
        ] {
            let mut next = seen.clone();
            next[i][key] = value;
            t.terminals(&next);
            assert!(stale(&t.next(&first).await), "{change}");
        }
        // The same hints continue. They still prove no episode: the page stays
        // partial and nothing in it says otherwise.
        t.terminals(&seen);
        let second = t.next(&first).await;
        assert_eq!(second["state"], "page");
        assert_eq!(second["partial"], true);
        t.storage
            .end_session(
                &id(50),
                &crate::storage::db::SessionEnd {
                    outcome: crate::storage::db::SessionOutcome::Gone,
                    exit_code: None,
                    tokens: None,
                },
            )
            .unwrap();
        assert!(stale(&t.next(&first).await));
        t.stop().await;
    });
}

#[test]
fn a_list_ends_with_its_daemon_and_its_database() {
    run(async {
        let mut t = Rig::new("hc");
        let mut seen = Vec::new();
        for i in 0..101 {
            t.open(i, "iris");
            seen.push(terminal(i, "blocked"));
        }
        t.terminals(&seen);
        let first = t.first().await;
        let reference = first["rows"][0]["reference"].clone();
        let (epoch, instance) = (t.epoch(), first["instance"].clone());
        for request in [
            json!({"epoch":"another"}),
            json!({"epoch":"another","instance":instance,"cursor":first["next"]}),
            json!({"epoch":epoch,"instance":"0".repeat(32),"cursor":first["next"]}),
        ] {
            assert!(stale(&t.call(request).await));
        }
        t.timed(BUDGET, READ);
        assert!(stale(&t.next(&first).await));
        let again = t.first().await;
        assert_ne!(again["rows"][0]["reference"], reference);
        t.stop().await;
    });
}

#[test]
fn malformed_requests_are_refused_before_any_read() {
    run(async {
        let t = Rig::new("hc");
        t.open(0, "iris");
        let epoch = t.epoch();
        let instance = "0".repeat(32);
        for request in [
            json!(null),
            json!({}),
            json!({"epoch":"x".repeat(129)}),
            json!({"epoch":epoch,"more":1}),
            json!({"epoch":epoch,"instance":instance}),
            json!({"epoch":epoch,"cursor":"x"}),
            json!({"epoch":epoch,"instance":"short","cursor":"x"}),
            json!({"epoch":epoch,"instance":instance,"row":{"reference":"0".repeat(64)}}),
        ] {
            let error = t.ask(request.clone()).await.unwrap_err();
            assert_eq!(error.message(), "invalid blockages request", "{request}");
        }
        let instance = t.read.keys.instance.clone();
        let forged = t
            .ask(json!({"epoch":epoch,"instance":instance,"cursor":"forged"}))
            .await
            .unwrap_err();
        assert_eq!(forged.message(), "invalid blockages request");
        assert_eq!(t.lines("calls"), [""; 0]);
        t.stop().await;
    });
}

#[test]
fn one_malformed_terminal_withdraws_the_whole_hc_list() {
    run(async {
        let t = Rig::new("hc");
        for i in 0..3 {
            t.open(i, "iris");
        }
        let mut seen: Vec<_> = (0..3).map(|i| terminal(i, "blocked")).collect();
        seen.push(json!({"address":"unrelated","state":"live","labels":{}}));
        t.terminals(&seen);
        let page = t.first().await;
        assert_eq!(counts(&page), [3, 0, 0, 3]);
        assert_eq!(reasons(&page), json!({"unreadable":3}));
        seen[3] = seen[0].clone();
        t.terminals(&seen);
        assert_eq!(reasons(&t.first().await), json!({"unreadable":3}));
        // An errored list is not retried pane by pane.
        assert_eq!(t.lines("calls"), ["terminal.list"; 2]);
        t.stop().await;
    });
}

#[test]
fn a_real_hc_error_is_a_constant_reason_and_ends_shared_observations() {
    run(async {
        let t = Rig::new("hc");
        t.open(0, "iris");
        t.terminals(&[terminal(0, "working")]);
        t.panes.observe(&id(0)).await.unwrap();
        let before = t.panes.runtime().observation_generation();
        t.hc(json!({"error":format!("refused at /{SECRET} stderr")}));
        let page = t.first().await;
        assert_eq!(reasons(&page), json!({"unreadable":1}));
        assert_ne!(t.panes.runtime().observation_generation(), before);
        t.stop().await;
    });
}

#[test]
fn a_late_hc_list_is_left_without_touching_the_board() {
    run(async {
        let mut t = Rig::new("hc");
        t.shipped();
        t.open(0, "iris");
        t.terminals(&[terminal(0, "working")]);
        // The host is warm: only its answer is late.
        t.panes.runtime().observe_panes().await.unwrap();
        t.hc(json!({"terminals":[terminal(0, "working")],"delay":1200}));
        let generation = t.panes.runtime().observation_generation();
        let began = Instant::now();
        let session = id(0);
        let (page, board) = tokio::join!(
            async {
                let page = t.first().await;
                (page, began.elapsed())
            },
            t.panes.observe(&session)
        );
        let (page, took) = page;
        assert_eq!(reasons(&page), json!({"timeout":1}));
        assert!(took < Duration::from_millis(1000), "{took:?}");
        assert_eq!(board.unwrap(), PaneStatus::Agent(AgentStatus::Working));
        assert_eq!(t.panes.runtime().observation_generation(), generation);
        t.stop().await;
    });
}

/// Runs `change` while the host holds its answer.
async fn during(t: &Rig, change: impl FnOnce()) -> Value {
    let calls = t.lines("calls").len();
    tokio::join!(t.call(json!({"epoch":t.epoch()})), async {
        let began = Instant::now();
        while t.lines("calls").len() == calls {
            assert!(began.elapsed() < Duration::from_secs(5), "no host call");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        change();
    })
    .0
}

#[test]
fn what_changed_during_the_wait_is_never_named() {
    run(async {
        let t = Rig::new("hc");
        for i in 0..2 {
            t.open(i, "iris");
        }
        let seen = [terminal(0, "blocked"), terminal(1, "blocked")];
        t.hc(json!({"terminals":seen,"delay":150}));
        // The same pane, a process of its own.
        let page = during(&t, || {
            t.table
                .0
                .borrow_mut()
                .get_mut(&pid(0))
                .unwrap()
                .started_at_ms += 1.;
        })
        .await;
        assert_eq!(counts(&page), [2, 1, 0, 1]);
        assert_eq!(reasons(&page), json!({"identity":1}));
        // A dialog that opened meanwhile keeps its own count.
        let page = during(&t, || {
            t.seed(
                1,
                Seed {
                    dialog: true,
                    ..seeded()
                },
            );
        })
        .await;
        assert_eq!(reasons(&page), json!({"dialog":1,"identity":1}));
        // Another set of sessions, or another binding.
        t.seed(1, seeded());
        assert!(stale(&during(&t, || t.open(2, "iris")).await));
        assert!(stale(
            &during(&t, || t.set(0, "pane_id='t9'", [id(0)])).await
        ));
        t.stop().await;
    });
}

#[test]
fn a_traversal_can_expire_while_it_observes() {
    run(async {
        let t = Rig::new("hc");
        let mut seen = Vec::new();
        for i in 0..101 {
            t.open(i, "iris");
            seen.push(terminal(i, "blocked"));
        }
        t.terminals(&seen);
        let first = t.first().await;
        t.hc(json!({"terminals":seen,"delay":150}));
        t.clock.set(NOW + LIFETIME_MS - 1);
        let (reply, ()) = tokio::join!(t.next(&first), async {
            tokio::time::sleep(Duration::from_millis(50)).await;
            t.clock.set(NOW + LIFETIME_MS);
        });
        assert!(stale(&reply));
        t.stop().await;
    });
}

#[test]
fn one_reader_at_a_time_and_a_cancelled_one_gives_its_place_back() {
    run(async {
        let mut t = Rig::new("hc");
        t.timed(Duration::from_millis(400), Duration::from_millis(300));
        t.open(0, "iris");
        t.terminals(&[terminal(0, "blocked")]);
        t.panes.runtime().observe_panes().await.unwrap();
        t.hc(json!({"terminals":[terminal(0, "blocked")],"delay":5000}));
        let epoch = json!({"epoch":t.epoch()});
        let (held, refused) = tokio::join!(t.call(epoch.clone()), t.call(epoch.clone()));
        assert_eq!(reasons(&held), json!({"timeout":1}));
        assert_eq!(refused, json!({"version":1,"state":"busy"}));
        t.timed(Duration::from_secs(30), Duration::from_secs(20));
        let signal = Rc::new(AbortSignal::default());
        let began = Instant::now();
        let call = Rc::clone(&t.read).call(Some(epoch.clone()), Rc::clone(&signal));
        let (cancelled, ()) = tokio::join!(call, async {
            tokio::time::sleep(Duration::from_millis(50)).await;
            signal.abort();
        });
        assert_eq!(cancelled.unwrap_err().message(), "blockages read cancelled");
        assert!(began.elapsed() < Duration::from_secs(2));
        assert_eq!(t.read.admission.available_permits(), 1);
        t.stop().await;
    });
}

#[test]
fn herdr_proves_the_pane_before_and_after_its_agent() {
    run(async {
        let t = Rig::new("herdr");
        for i in 0..13 {
            t.open(i, "iris");
            t.pane(i, "blocked");
        }
        t.pane(1, "working");
        t.agent(2, "blocked", "t20", SECRET);
        t.agent(3, "blocked", "t3", "elsewhere");
        t.process(4, pid(4) + 7, pid(4) + 500_000);
        // Another shell answers the second proof only.
        t.file("agent-t5.swap", info(pid(5) + 7, pid(5) + 500_000));
        t.process(6, pid(6), pid(6));
        t.fails(
            "agent-t7",
            1,
            &json!({"error":{"code":"agent_not_found","message":SECRET}}).to_string(),
        );
        t.fails(
            "pane-t8",
            1,
            &json!({"error":{"code":"pane_not_found","message":SECRET}}).to_string(),
        );
        t.fails("agent-t9", 3, &format!("stderr: cannot open /{SECRET}"));
        t.pane(10, "unknown");
        t.pane(11, "resting");
        t.file("agent-t12.swap", info(pid(12), pid(12)));
        let page = t.first().await;
        assert_eq!(counts(&page), [13, 1, 1, 11]);
        assert_eq!(
            reasons(&page),
            json!({"identity":4,"background":3,"pane":1,"unreadable":2,"unknown":1})
        );
        assert_eq!(page["rows"][0]["state"], "blocked");
        let of_pane = |i: usize| -> Vec<String> {
            t.lines("calls")
                .into_iter()
                .filter(|line| line.ends_with(&format!(" t{i}")))
                .collect()
        };
        assert_eq!(
            of_pane(0),
            [
                "pane process-info t0",
                "agent get t0",
                "pane process-info t0"
            ]
        );
        t.stop().await;
    });
}

#[test]
fn herdr_keeps_no_trace_of_a_block_that_came_back() {
    run(async {
        let t = Rig::new("herdr");
        for i in 0..101 {
            t.open(i, "iris");
            t.pane(i, "blocked");
        }
        let first = t.first().await;
        assert_eq!(first["partial"], true);
        t.pane(3, "working");
        assert!(stale(&t.next(&first).await));
        // herdr gives no hint: the same answer continues and stays partial.
        t.pane(3, "blocked");
        let second = t.next(&first).await;
        assert_eq!(second["state"], "page");
        assert_eq!(second["partial"], true);
        t.stop().await;
    });
}

#[test]
fn slow_herdr_panes_share_the_budget_and_take_turns() {
    run(async {
        let mut t = Rig::new("herdr");
        for i in 0..101 {
            t.open(i, "iris");
            t.pane(i, "blocked");
        }
        t.shipped();
        // Mix immediate replies with panes that exceed READ. Sleeping on
        // all three commands made success depend on process launch speed.
        let mode = if cfg!(target_os = "linux") {
            "settled"
        } else {
            "mixed"
        };
        t.file(mode, "");
        let mut asked = std::collections::HashSet::new();
        for _ in 0..2 {
            fs::write(t.dir.path().join("calls"), "").unwrap();
            let began = Instant::now();
            let page = t.first().await;
            assert!(began.elapsed() < BUDGET + Duration::from_millis(300));
            let [open, blocked, clear, _] = counts(&page);
            assert_eq!((open, clear), (101, 0));
            let skipped = page["counts"]["reasons"]["skipped"].as_u64().unwrap();
            assert!(skipped > 0, "{page}");
            assert!(
                reasons(&page)["timeout"].as_u64().unwrap_or(0) > 0,
                "{page}"
            );
            assert!(blocked > 0, "{page}");
            assert_eq!(page["partial"], true);
            assert_eq!(page["next"], Value::Null);
            // The rows keep the order of the sessions whoever was read first.
            let opened: Vec<_> = page["rows"]
                .as_array()
                .unwrap()
                .iter()
                .map(|row| row["openedAt"].as_i64().unwrap())
                .collect();
            assert!(opened.is_sorted());
            let panes: std::collections::HashSet<_> = t
                .lines("calls")
                .iter()
                .map(|line| line.rsplit(' ').next().unwrap().to_owned())
                .collect();
            assert!(panes.len() < 60, "{}", panes.len());
            assert!(asked.is_disjoint(&panes), "the same panes went first");
            asked.extend(panes);
        }
        let together = t.lines("together");
        assert!(!together.is_empty());
        assert!(
            together.iter().all(|n| n.parse::<usize>().unwrap() <= 4),
            "{together:?}"
        );
        t.stop().await;
    });
}

#[test]
fn rows_past_the_page_are_disclosed_when_the_budget_ran_out() {
    run(async {
        let t = Rig::new("herdr");
        for i in 0..102 {
            t.open(i, "iris");
            t.pane(i, "blocked");
        }
        let scope = Scope::load(&t.storage).unwrap();
        let mut found = vec![
            Found::Blocked {
                created: None,
                changed: None
            };
            102
        ];
        let list = t.read.list(&scope, &found);
        let full = t.read.page(&t.epoch(), list, [NOW, NOW], None);
        assert_eq!(full["omitted"], 2);
        assert!(full["next"].is_string());
        found[0] = Found::Gap(Gap::Skipped);
        let list = t.read.list(&scope, &found);
        let cut = t.read.page(&t.epoch(), list, [NOW, NOW], None);
        assert_eq!(
            (&cut["observed"], &cut["omitted"]),
            (&json!(100), &json!(1))
        );
        assert_eq!(cut["next"], Value::Null);
        t.stop().await;
    });
}

#[test]
fn a_late_herdr_pane_stops_alone_and_its_commands_with_it() {
    run(async {
        let mut t = Rig::new("herdr");
        // Allow the shell to start and record the call on a loaded Mac.
        // The command sleeps for 3 s, so the 2 s bound still proves cancellation.
        t.timed(Duration::from_secs(20), Duration::from_secs(1));
        t.open(0, "iris");
        t.pane(0, "blocked");
        t.file("slow", "3");
        let began = Instant::now();
        let page = t.first().await;
        assert_eq!(reasons(&page), json!({"timeout":1}));
        assert!(began.elapsed() < Duration::from_secs(2));
        tokio::time::sleep(Duration::from_millis(100)).await;
        // One command started. Its two successors never did.
        assert_eq!(t.lines("calls"), ["pane process-info t0"]);
        t.stop().await;
    });
}

#[test]
fn observing_writes_nothing_and_settles_no_dialog() {
    run(async {
        let t = Rig::new("herdr");
        t.open(0, "iris");
        t.pane(0, "blocked");
        t.session(1, "iris", Some("herdr"));
        t.seed(
            1,
            Seed {
                dialog: true,
                ..seeded()
            },
        );
        t.pane(1, "idle");
        let version = || -> i64 {
            t.raw
                .query_row("PRAGMA data_version", [], |row| row.get(0))
                .unwrap()
        };
        let before = version();
        let page = t.first().await;
        assert_eq!(reasons(&page), json!({"dialog":1}));
        assert_eq!(version(), before);
        assert!(t.panes.shows_dialog(&id(1)));
        assert!(t.lines("calls").iter().all(|line| line.ends_with(" t0")));
        t.stop().await;
    });
}
