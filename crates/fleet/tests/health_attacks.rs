mod common;
#[path = "common/platform.rs"]
mod platform;

use common::database::open_storage;
use common::support::{Setup, call, run};
use fleet::daemon::daemon::start_daemon;
use fleet::harness::run::{ReadCommandOptions, read_command};
use fleet::health::{Outcome, Recorder};
use fleet::peer::native;
use fleet::time::{iso_string, now_ms};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

#[test]
fn a_window_that_waits_for_a_change_is_not_slow() {
    run(async {
        let setup = Setup::new();
        let lines: Rc<RefCell<Vec<String>>> = Rc::default();
        let log = Rc::clone(&lines);
        let mut options = setup.options();
        options.log = Some(Rc::new(move |line| log.borrow_mut().push(line.into())));
        let daemon = start_daemon(options).await.unwrap();
        let socket = &daemon.socket_path;
        let first = call(socket, json!({"method": "desktop-orders"})).await;
        let mark = &first["result"]["mark"];
        let follow = json!({"method": "desktop-orders", "params": {"after": mark}});
        let from = Instant::now();
        let follow = async { (call(socket, follow).await, from.elapsed()) };
        let ((next, took), _) = tokio::join!(follow, async {
            tokio::time::sleep(Duration::from_millis(1_200)).await;
            call(socket, json!({"method": "pause"})).await
        });
        let next = &next["result"]["mark"];
        assert!(next.is_string() && next != mark, "{next}");
        assert!(took.as_secs() >= 1, "{took:?}");
        let metrics = call(socket, json!({"method": "metrics"})).await;
        let orders = &metrics["result"]["health"]["socket"]["desktop-orders"];
        assert_eq!(orders["calls"], 2, "{metrics}");
        assert!(orders["maxMs"].as_f64().unwrap() < 1_000.0, "{orders}");
        let slow = |line: &String| line.contains("slow socket.desktop-orders");
        assert!(!lines.borrow().iter().any(slow));
        daemon.stop().await.unwrap();
    });
}

#[test]
fn native_metrics_refuse_a_forged_caller_and_let_open_sessions_read() {
    run(async {
        let setup = Setup::new();
        let daemon = start_daemon(setup.options()).await.unwrap();
        let other_setup = Setup::new();
        let other = start_daemon(other_setup.options()).await.unwrap();
        let dir = common::temp_dir();
        let script = dir.path().join("caller.cjs");
        // Both clients stay alive while the parent binds their real birth identities.
        fs::write(&script, r#"
const fs = require('node:fs'), net = require('node:net');
const [input, output] = process.argv.slice(2);
let busy = false;
setInterval(() => {
 if (busy || !fs.existsSync(input)) return;
 busy = true;
 const {socket, body} = JSON.parse(fs.readFileSync(input)); fs.unlinkSync(input);
 const client = net.connect(socket); let text = '';
 client.on('connect', () => client.write(JSON.stringify(body) + '\n'));
 client.on('data', chunk => { text += chunk; if (!text.includes('\n')) return;
   client.end(); fs.writeFileSync(output + '.tmp', text.split('\n')[0]); fs.renameSync(output + '.tmp', output); busy = false;
 });
 client.on('error', error => { fs.writeFileSync(output + '.tmp', JSON.stringify({error:error.message})); fs.renameSync(output + '.tmp', output); busy = false; });
}, 10);
"#).unwrap();
        let mut clients = Vec::new();
        let storage = open_storage(setup.data_dir().join("fleet.sqlite")).unwrap();
        let raw = rusqlite::Connection::open(setup.data_dir().join("fleet.sqlite")).unwrap();
        for id in ["s-worker", "s-coordinator"] {
            let input = dir.path().join(format!("{id}.in"));
            let output = dir.path().join(format!("{id}.out"));
            let child = platform::TrackedChild(
                Command::new(platform::node_path())
                    .arg(&script)
                    .arg(&input)
                    .arg(&output)
                    .env("FLEET_SESSION_ID", "s-coordinator")
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                    .unwrap(),
            );
            let pid = child.0.id() as i32;
            let birth = native::process_info(pid).unwrap().started_at_ms;
            storage
                .begin_session(id, daemon.run.id, "claude", None, None, None, None)
                .unwrap();
            storage
                .set_session_process(id, i64::from(pid), Some(birth))
                .unwrap();
            clients.push((child, input, output));
        }
        raw.execute_batch("INSERT INTO threads(id,project,slug,dir,task,state,created_by,created_at,updated_at,session_id) VALUES ('t-coordinator','p','coordinator','/scratch','guard','working','owner','2026-11-17','2026-11-17','s-coordinator'); UPDATE sessions SET kind='pane',thread='t-coordinator' WHERE id='s-coordinator';").unwrap();
        async fn send(
            client: &(
                platform::TrackedChild,
                std::path::PathBuf,
                std::path::PathBuf,
            ),
            socket: &std::path::Path,
            body: Value,
        ) -> Value {
            if client.2.exists() {
                fs::remove_file(&client.2).unwrap();
            }
            let whole = client.1.with_extension("tmp");
            fs::write(&whole, json!({"socket":socket,"body":body}).to_string()).unwrap();
            fs::rename(&whole, &client.1).unwrap();
            platform::wait_for(|| client.2.exists(), 5000).await;
            serde_json::from_str(&fs::read_to_string(&client.2).unwrap()).unwrap()
        }
        let request = json!({"method":"metrics","params":{"since":"1h"}});
        let owner = call(&daemon.socket_path, request.clone()).await;
        assert_eq!(owner["ok"], true);
        assert!(owner["result"]["health"].is_object());
        let missing = send(&clients[0], &daemon.socket_path, request.clone()).await;
        assert_eq!(missing["ok"], true, "{missing}");
        assert!(missing["result"]["health"].is_object());
        let forged = send(
            &clients[0],
            &daemon.socket_path,
            json!({"method":"metrics","session":"s-coordinator","params":{"since":"1h"}}),
        )
        .await;
        assert_eq!(forged["ok"], false);
        assert!(
            forged["error"]
                .as_str()
                .unwrap()
                .contains("runs in session s-worker")
        );
        let genuine = send(&clients[1], &daemon.socket_path, request.clone()).await;
        assert_eq!(genuine["ok"], true, "{genuine}");
        assert!(genuine["result"]["health"].is_object());
        // Same real process/session, but the thread no longer points back to it.
        raw.execute(
            "UPDATE threads SET session_id='s-worker' WHERE id='t-coordinator'",
            [],
        )
        .unwrap();
        let unbound = send(&clients[1], &daemon.socket_path, request.clone()).await;
        assert_eq!(unbound["ok"], true, "{unbound}");
        assert!(unbound["result"]["health"].is_object());
        // Register the same actual worker in B: selecting another socket grants no role.
        let b = open_storage(other_setup.data_dir().join("fleet.sqlite")).unwrap();
        b.begin_session("s-worker", other.run.id, "claude", None, None, None, None)
            .unwrap();
        let pid = clients[0].0.0.id() as i32;
        b.set_session_process(
            "s-worker",
            i64::from(pid),
            Some(native::process_info(pid).unwrap().started_at_ms),
        )
        .unwrap();
        let selected = send(&clients[0], &other.socket_path, request.clone()).await;
        assert_eq!(selected["ok"], true, "{selected}");
        assert!(forged["result"]["health"].is_null());
        assert_eq!(call(&other.socket_path, request).await["ok"], true);
        drop(clients); // Only owned children are signalled and reaped.
        b.close().unwrap();
        storage.close().unwrap();
        other.stop().await.unwrap();
        daemon.stop().await.unwrap();
    });
}

#[test]
fn real_dispatch_refuses_bad_windows_and_keeps_markers_out_of_health() {
    run(async {
        let setup = Setup::new();
        let lines = Rc::new(RefCell::new(Vec::<String>::new()));
        let sink = lines.clone();
        let mut options = setup.options();
        options.log = Some(Rc::new(move |line| sink.borrow_mut().push(line.into())));
        let daemon = start_daemon(options).await.unwrap();
        let marker = "TOKENMARK_private_health_attack";
        for body in [
            json!({"id":marker,"method":marker,"params":{"token":marker}}),
            json!({"method":7}),
            json!({"method":"metrics","params":{"since":"0d"}}),
            json!({"method":"metrics","params":{"since":"36501d"}}),
            json!({"method":"metrics","params":{"since":"1h","project":"other"}}),
        ] {
            let result = call(&daemon.socket_path, body).await;
            assert_eq!(result["ok"], false, "{result}");
            assert!(result["result"].is_null());
        }
        let mut stream = tokio::net::UnixStream::connect(&daemon.socket_path)
            .await
            .unwrap();
        stream
            .write_all(format!("{{{marker}\n").as_bytes())
            .await
            .unwrap();
        let mut line = String::new();
        BufReader::new(stream).read_line(&mut line).await.unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&line).unwrap()["error"],
            "malformed JSON"
        );
        assert_eq!(
            call(&daemon.socket_path, json!({"method":"status"})).await["ok"],
            true
        );
        let result = call(
            &daemon.socket_path,
            json!({"method":"metrics","params":{"since":"1h"}}),
        )
        .await;
        assert_eq!(result["ok"], true);
        let health = &result["result"]["health"];
        assert_eq!(health["socket"]["other"]["calls"], 3);
        assert_eq!(health["socket"]["other"]["failed"], 3);
        assert_eq!(health["socket"]["status"]["ok"], 1);
        assert!(!health.to_string().contains(marker));
        daemon.stop().await.unwrap();
        let db = rusqlite::Connection::open(setup.data_dir().join("fleet.sqlite")).unwrap();
        let keys: Vec<String> = db
            .prepare("SELECT key FROM health_buckets")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert!(!keys.join(" ").contains(marker));
        assert!(
            lines
                .borrow()
                .iter()
                .filter(|line| line.starts_with("health:"))
                .all(|line| !line.contains(marker))
        );
    });
}

#[tokio::test(flavor = "current_thread")]
async fn real_commands_bound_basenames_across_restart_and_hide_payloads() {
    let dir = common::temp_dir();
    let path = dir.path().join("health.sqlite");
    let storage = open_storage(&path).unwrap();
    let lines = Rc::new(RefCell::new(Vec::<String>::new()));
    let sink = lines.clone();
    let recorder = Recorder::new(
        Rc::new(move |line| sink.borrow_mut().push(line.into())),
        Rc::new(now_ms),
    );
    storage.set_health_recorder(recorder.clone()).unwrap();
    let options = ReadCommandOptions {
        health: Some(recorder.clone()),
        ..Default::default()
    };
    let since = now_ms() - 1;
    for i in 0..1000 {
        let bin = dir.path().join(format!("b{i:03}"));
        fs::write(&bin, "#!/bin/sh\nexit 0\n").unwrap();
        fs::set_permissions(&bin, fs::Permissions::from_mode(0o700)).unwrap();
        read_command(bin.to_str().unwrap(), &[], 5000, Some(&options))
            .await
            .unwrap();
    }
    let marker = "TOKENMARK_args_env_stdout_stderr";
    let privacy = ReadCommandOptions {
        health: Some(recorder.clone()),
        env: Some(vec![
            ("PAYLOAD".into(), marker.into()),
            ("PATH".into(), "/usr/bin:/bin".into()),
        ]),
        ..Default::default()
    };
    let error = read_command(
        "/bin/sh",
        &[
            "-c".into(),
            "printf '%s' \"$PAYLOAD\"; printf '%s' \"$PAYLOAD\" >&2; sleep 1.1; exit 7".into(),
        ],
        5000,
        Some(&privacy),
    )
    .await;
    assert!(error.is_err());
    recorder.host(marker).finish(Outcome::Failed);
    recorder.host("terminal.list").finish(Outcome::Ok);
    storage.close().unwrap();
    let reopened = open_storage(&path).unwrap();
    let fresh = Recorder::default();
    reopened.set_health_recorder(fresh.clone()).unwrap();
    let options = ReadCommandOptions {
        health: Some(fresh),
        ..Default::default()
    };
    for name in ["new-after-restart", "b000"] {
        let bin = dir.path().join(name);
        fs::write(&bin, "#!/bin/sh\nexit 0\n").unwrap();
        fs::set_permissions(&bin, fs::Permissions::from_mode(0o700)).unwrap();
        read_command(bin.to_str().unwrap(), &[], 5000, Some(&options))
            .await
            .unwrap();
    }
    let result = reopened
        .metrics(&iso_string(since), &iso_string(now_ms() + 1))
        .unwrap()
        .0;
    let command = &result["health"]["command"];
    assert_eq!(command.as_object().unwrap().len(), 33);
    assert_eq!(command["b000"]["calls"], 2);
    assert_eq!(command["other"]["calls"], 970);
    assert_eq!(command["other"]["failed"], 1);
    assert!(command["new-after-restart"].is_null());
    assert_eq!(result["health"]["host"]["other"]["failed"], 1);
    assert_eq!(result["health"]["host"]["terminal.list"]["ok"], 1);
    assert!(!result["health"].to_string().contains(marker));
    assert!(!lines.borrow().join(" ").contains(marker));
    assert!(
        lines
            .borrow()
            .iter()
            .any(|line| line.starts_with("health:")),
        "exercise slow health logging"
    );
    reopened.close().unwrap();
}

#[tokio::test(flavor = "current_thread")]
async fn cancelled_child_is_reaped_and_failed_sql_retries_once_without_session_changes() {
    let dir = common::temp_dir();
    let path = dir.path().join("health.sqlite");
    let storage = open_storage(&path).unwrap();
    let recorder = Recorder::default();
    storage.set_health_recorder(recorder.clone()).unwrap();
    let options = ReadCommandOptions {
        health: Some(recorder),
        ..Default::default()
    };
    let pid_file = dir.path().join("child.pid");
    let args = [
        "-c".into(),
        "echo $$ > \"$1\"; exec sleep 30".into(),
        "sh".into(),
        pid_file.to_str().unwrap().into(),
    ];
    let since = now_ms() - 1;
    let mut pending = Box::pin(read_command("/bin/sh", &args, 60_000, Some(&options)));
    tokio::time::timeout(Duration::from_secs(5), async {
        loop { tokio::select! { result = &mut pending => panic!("early completion: {result:?}"), () = tokio::time::sleep(Duration::from_millis(10)) => {if fs::read_to_string(&pid_file).is_ok_and(|text| text.ends_with('\n')) {break;}} } }
    }).await.unwrap();
    let pid: i32 = fs::read_to_string(pid_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert!(native::process_info(pid).is_some());
    drop(pending);
    platform::wait_for(|| native::process_info(pid).is_none(), 5000).await;
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute_batch("INSERT INTO daemon_runs(id,pid,started_at) VALUES (1,42,'2026-11-17T08:00:00.000Z'); INSERT INTO sessions(id,run_id,kind,harness,started_at) VALUES ('s-retained',1,'one-shot','claude','2026-11-17T08:00:00.000Z');").unwrap();
    let sessions = || {
        let mut statement = db.prepare("SELECT * FROM sessions ORDER BY id").unwrap();
        let columns = statement.column_count();
        statement
            .query_map([], |row| {
                (0..columns)
                    .map(|column| row.get_ref(column).map(|value| format!("{value:?}")))
                    .collect::<Result<Vec<_>, _>>()
            })
            .unwrap()
            .map(Result::unwrap)
            .collect::<Vec<_>>()
    };
    let before = sessions();
    assert_eq!(before.len(), 1);
    db.execute_batch("CREATE TRIGGER fail_health BEFORE INSERT ON health_buckets BEGIN SELECT RAISE(ABORT,'injected failure'); END;").unwrap();
    assert!(
        storage
            .metrics(&iso_string(since), &iso_string(now_ms() + 1))
            .is_err()
    );
    assert_eq!(
        db.query_row::<i64, _, _>("SELECT count(*) FROM health_buckets", [], |row| row.get(0))
            .unwrap(),
        0
    );
    db.execute_batch("DROP TRIGGER fail_health").unwrap();
    let first = storage
        .metrics(&iso_string(since), &iso_string(now_ms() + 1))
        .unwrap()
        .0["health"]["command"]
        .clone();
    let retry = storage
        .metrics(&iso_string(since), &iso_string(now_ms() + 1))
        .unwrap()
        .0["health"]["command"]
        .clone();
    assert_eq!(first["sh"]["calls"], 1);
    assert_eq!(first["sh"]["cancelled"], 1);
    assert_eq!(first, retry);
    assert_eq!(sessions(), before);
    storage.close().unwrap();
}
