//! Portable health recorder/storage tests; no native host or fixture processes.
#[path = "common/clock.rs"]
mod clock;
#[path = "common/database.rs"]
mod database;

use database::open_storage;
use fleet::harness::run::{ReadCommandOptions, read_command};
use fleet::health::{Outcome, Recorder};
use fleet::storage::db::Storage;
use fleet::time::iso_string;
use serde_json::Value;
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

const HOUR: i64 = 3_600_000;
const AT: i64 = 1_794_830_400_000;

fn storage() -> (tempfile::TempDir, Storage) {
    let dir = tempfile::tempdir().unwrap();
    let storage = open_storage(dir.path().join("health.sqlite")).unwrap();
    (dir, storage)
}

fn metrics(storage: &Storage, since: i64, until: i64) -> Value {
    storage
        .metrics(&iso_string(since), &iso_string(until))
        .unwrap()
        .0
}

#[tokio::test(flavor = "current_thread")]
async fn three_commands_one_timeout_and_non_hc_command_are_flushed_on_query() {
    let (_dir, storage) = storage();
    let recorder = Recorder::new(Rc::new(|_| {}), Rc::new(|| AT));
    storage.set_health_recorder(recorder.clone()).unwrap();
    let options = ReadCommandOptions {
        health: Some(recorder),
        ..Default::default()
    };
    for _ in 0..2 {
        read_command(
            "/bin/sh",
            &["-c".into(), "exit 0".into()],
            1000,
            Some(&options),
        )
        .await
        .unwrap();
    }
    assert!(
        read_command(
            "/bin/sh",
            &["-c".into(), "exec sleep 10".into()],
            25,
            Some(&options)
        )
        .await
        .is_err()
    );
    let result = metrics(&storage, AT, AT + 1);
    let counts = &result["health"]["command"]["sh"];
    assert_eq!(counts["calls"], 3);
    assert_eq!(counts["ok"], 2);
    assert_eq!(counts["timeouts"], 1);
    assert_eq!(counts["failed"], 0);
    let total = counts["totalDurationMs"].as_f64().unwrap();
    assert_eq!(counts["meanMs"].as_f64().unwrap(), total / 3.0);
    assert!(counts["maxMs"].as_f64().unwrap() >= 1.0);
    assert_eq!(result, metrics(&storage, AT, AT + 1));
}

#[tokio::test(flavor = "current_thread")]
async fn failure_and_dropped_future_are_distinct_and_recorders_are_isolated() {
    let (_da, a) = storage();
    let (_db, b) = storage();
    let ra = Recorder::new(Rc::new(|_| {}), Rc::new(|| AT));
    let rb = Recorder::new(Rc::new(|_| {}), Rc::new(|| AT));
    a.set_health_recorder(ra.clone()).unwrap();
    b.set_health_recorder(rb.clone()).unwrap();
    let oa = ReadCommandOptions {
        health: Some(ra),
        ..Default::default()
    };
    let ob = ReadCommandOptions {
        health: Some(rb),
        ..Default::default()
    };
    let fail_args = ["-c".into(), "exit 1".into()];
    let ok_args = ["-c".into(), "exit 0".into()];
    let (failed, ok) = tokio::join!(
        read_command("/bin/sh", &fail_args, 1000, Some(&oa)),
        read_command("/bin/sh", &ok_args, 1000, Some(&ob))
    );
    assert!(failed.is_err());
    assert!(ok.is_ok());
    assert!(
        tokio::time::timeout(
            Duration::from_millis(25),
            read_command(
                "/bin/sh",
                &["-c".into(), "exec sleep 10".into()],
                60_000,
                Some(&oa)
            )
        )
        .await
        .is_err()
    );
    let ma = metrics(&a, AT, AT + 1);
    let mb = metrics(&b, AT, AT + 1);
    assert_eq!(ma["health"]["command"]["sh"]["calls"], 2);
    assert_eq!(ma["health"]["command"]["sh"]["failed"], 1);
    assert_eq!(ma["health"]["command"]["sh"]["cancelled"], 1);
    assert_eq!(mb["health"]["command"]["sh"]["calls"], 1);
    assert_eq!(mb["health"]["command"]["sh"]["ok"], 1);
}

#[test]
fn failed_batch_rolls_back_and_retry_does_not_double_count() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("health.sqlite");
    let storage = open_storage(&path).unwrap();
    let recorder = Recorder::new(Rc::new(|_| {}), Rc::new(|| AT));
    storage.set_health_recorder(recorder.clone()).unwrap();
    recorder.socket("a", true).finish(Outcome::Ok);
    recorder.socket("z", true).finish(Outcome::Timeout);
    let raw = rusqlite::Connection::open(&path).unwrap();
    raw.execute_batch("CREATE TRIGGER fail_health BEFORE INSERT ON health_buckets WHEN NEW.key='socket.z' BEGIN SELECT RAISE(ABORT,'injected health flush failure'); END;").unwrap();
    assert!(storage.flush_health().is_err());
    assert_eq!(
        raw.query_row::<i64, _, _>("SELECT count(*) FROM health_buckets", [], |r| r.get(0))
            .unwrap(),
        0
    );
    assert!(storage.close().is_err()); // The live connection and pending batch remain usable.
    raw.execute_batch("DROP TRIGGER fail_health").unwrap();
    recorder.socket("a", true).finish(Outcome::Failed);
    let result = metrics(&storage, AT, AT + 1);
    assert_eq!(result["health"]["socket"]["a"]["calls"], 2);
    assert_eq!(result["health"]["socket"]["z"]["calls"], 1);
    assert_eq!(result, metrics(&storage, AT, AT + 1));
    storage.close().unwrap();
    let reopened = open_storage(&path).unwrap();
    assert_eq!(result, metrics(&reopened, AT, AT + 1));
}

#[test]
fn hour_boundaries_are_explicit_and_existing_window_stays_exact() {
    let at = Rc::new(Cell::new(AT.div_euclid(HOUR) * HOUR - 1));
    let clock = at.clone();
    let recorder = Recorder::new(Rc::new(|_| {}), Rc::new(move || clock.get()));
    let (_dir, storage) = storage();
    storage.set_health_recorder(recorder.clone()).unwrap();
    recorder.host("terminal.get").finish(Outcome::Ok);
    at.set(at.get() + 1);
    recorder.host("terminal.get").finish(Outcome::Timeout);
    let boundary = at.get();
    let left = metrics(&storage, boundary - 1, boundary);
    assert_eq!(left["health"]["host"]["terminal.get"]["calls"], 1);
    assert_eq!(left["health"]["host"]["terminal.get"]["ok"], 1);
    assert_eq!(left["since"], iso_string(boundary - 1));
    assert_eq!(left["until"], iso_string(boundary));
    assert_eq!(left["health"]["since"], iso_string(boundary - HOUR));
    assert_eq!(left["health"]["until"], iso_string(boundary));
    let right = metrics(&storage, boundary, boundary + 1);
    assert_eq!(right["health"]["host"]["terminal.get"]["calls"], 1);
    assert_eq!(right["health"]["host"]["terminal.get"]["timeouts"], 1);
    assert_eq!(right["health"]["until"], iso_string(boundary + HOUR));
}

#[test]
fn retry_discards_expired_pending_buckets_and_keeps_the_intersecting_hour() {
    let hour = AT.div_euclid(HOUR) * HOUR;
    let at = Rc::new(Cell::new(hour + 1));
    let clock = at.clone();
    let recorder = Recorder::new(Rc::new(|_| {}), Rc::new(move || clock.get()));
    let (dir, storage) = storage();
    storage.set_health_recorder(recorder.clone()).unwrap();
    recorder.socket("expired", true).finish(Outcome::Ok);
    at.set(hour + HOUR + 1);
    recorder.socket("partial", true).finish(Outcome::Ok);
    let raw = rusqlite::Connection::open(dir.path().join("health.sqlite")).unwrap();
    raw.execute_batch("CREATE TRIGGER fail_health BEFORE INSERT ON health_buckets BEGIN SELECT RAISE(ABORT,'injected failure'); END;").unwrap();
    assert!(storage.flush_health().is_err());
    at.set(hour + 30 * 24 * HOUR + HOUR + 1);
    storage
        .prune(&iso_string(at.get() - 30 * 24 * HOUR))
        .unwrap();
    raw.execute_batch("DROP TRIGGER fail_health").unwrap();
    storage.flush_health().unwrap();
    let keys: Vec<String> = raw
        .prepare("SELECT key FROM health_buckets ORDER BY key")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(keys, ["socket.partial"]);
}

#[test]
fn keys_are_bounded_unknowns_collapse_and_prune_keeps_the_partial_hour() {
    let recorder = Recorder::new(Rc::new(|_| {}), Rc::new(|| AT));
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("health.sqlite");
    let storage = open_storage(&path).unwrap();
    storage.set_health_recorder(recorder.clone()).unwrap();
    for i in 0..1000 {
        recorder
            .command(&format!("/private/binary{i}"))
            .finish(Outcome::Ok);
        recorder
            .socket(&format!("unknown-secret-{i}"), false)
            .finish(Outcome::Failed);
        recorder
            .host(&format!("unknown-secret-{i}"))
            .finish(Outcome::Failed);
    }
    recorder
        .socket("secret / args", true)
        .finish(Outcome::Failed);
    let result = metrics(&storage, AT, AT + 1);
    assert_eq!(result["health"]["command"].as_object().unwrap().len(), 33);
    assert_eq!(result["health"]["socket"]["other"]["calls"], 1001);
    assert_eq!(result["health"]["host"]["other"]["calls"], 1000);
    assert!(!result.to_string().contains("secret"));
    let raw = rusqlite::Connection::open(&path).unwrap();
    let hour = AT.div_euclid(HOUR) * HOUR;
    raw.execute("INSERT INTO health_buckets SELECT ?1,key,calls,ok,failed,timeouts,cancelled,duration_us,max_us FROM health_buckets LIMIT 1", [hour-31*24*HOUR]).unwrap();
    raw.execute("INSERT INTO health_buckets SELECT ?1,key,calls,ok,failed,timeouts,cancelled,duration_us,max_us FROM health_buckets WHERE hour=?2 LIMIT 1", [hour-30*24*HOUR, hour]).unwrap();
    storage
        .prune(&iso_string(hour - 30 * 24 * HOUR + 1))
        .unwrap();
    assert_eq!(
        raw.query_row::<i64, _, _>("SELECT min(hour) FROM health_buckets", [], |r| r.get(0))
            .unwrap(),
        hour - 30 * 24 * HOUR
    );
}

#[tokio::test(flavor = "current_thread")]
async fn hc_calls_record_both_layers_including_cancelled_call() {
    use fleet::runtime::hc::{HcOptions, create_hc};
    use std::os::unix::fs::PermissionsExt;
    let (dir, storage) = storage();
    let since = fleet::time::now_ms();
    let recorder = Recorder::default();
    storage.set_health_recorder(recorder.clone()).unwrap();
    let reply = dir.path().join("hc-reply");
    std::fs::write(
        &reply,
        r#"#!/bin/sh
while IFS= read -r request; do
  id=$(printf '%s' "$request" | /usr/bin/sed -E 's/.*"id":([0-9]+).*/\1/')
  printf '{"jsonrpc":"2.0","id":%s,"result":{"terminals":[]}}\n' "$id"
done
"#,
    )
    .unwrap();
    std::fs::set_permissions(&reply, std::fs::Permissions::from_mode(0o755)).unwrap();
    let hc = create_hc(HcOptions {
        binary: reply.to_string_lossy().into_owned(),
        health: Some(recorder.clone()),
        ..Default::default()
    });
    for _ in 0..2 {
        assert!(hc.workspace_list().await.unwrap().is_empty());
    }
    hc.shutdown().await;
    let silent = dir.path().join("hc-silent");
    let ready = dir.path().join("silent-ready");
    std::fs::write(
        &silent,
        "#!/bin/sh\nread -r request\nprintf ready > \"$SILENT_READY\"\nexec sleep 30\n",
    )
    .unwrap();
    std::fs::set_permissions(&silent, std::fs::Permissions::from_mode(0o755)).unwrap();
    let hc = create_hc(HcOptions {
        binary: silent.to_string_lossy().into_owned(),
        env: vec![("SILENT_READY".into(), ready.to_string_lossy().into_owned())],
        health: Some(recorder),
        ..Default::default()
    });
    let mut pending = Box::pin(hc.workspace_list());
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            tokio::select! {
                result = &mut pending => panic!("read finished before cancellation: {result:?}"),
                () = tokio::time::sleep(Duration::from_millis(10)) => {
                    if ready.exists() { break; }
                }
            }
        }
    })
    .await
    .unwrap();
    drop(pending);
    hc.shutdown().await;
    let m = metrics(&storage, since, fleet::time::now_ms() + 1);
    assert_eq!(m["health"]["host"]["terminal.list"]["calls"], 3);
    assert_eq!(m["health"]["host"]["terminal.list"]["ok"], 2);
    assert_eq!(m["health"]["host"]["terminal.list"]["cancelled"], 1);
    assert_eq!(m["health"]["command"]["hc-reply.spawn"]["calls"], 1);
    assert_eq!(m["health"]["command"]["hc-silent.spawn"]["calls"], 1);
    assert_eq!(m["health"]["command"]["hc-silent.spawn"]["ok"], 1);
    assert!(m["health"]["command"]["hc-reply"].is_null());
    assert!(m["health"]["command"]["hc-silent"].is_null());
}

#[test]
fn restarting_preserves_binary_key_admission_cap() {
    // Reopening reads only the last 30 days of the real clock.
    let hour_ms = fleet::health::HOUR_MS;
    let at = fleet::time::now_ms().div_euclid(hour_ms) * hour_ms;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("health.sqlite");
    let storage = open_storage(&path).unwrap();
    let recorder = Recorder::new(Rc::new(|_| {}), Rc::new(move || at));
    storage.set_health_recorder(recorder.clone()).unwrap();
    for i in 0..32 {
        recorder
            .command(&format!("/bin/binary{i}"))
            .finish(Outcome::Ok);
    }
    storage.close().unwrap();
    let storage = open_storage(&path).unwrap();
    let recorder = Recorder::new(Rc::new(|_| {}), Rc::new(move || at));
    storage.set_health_recorder(recorder.clone()).unwrap();
    recorder
        .command("/bin/new-after-restart")
        .finish(Outcome::Ok);
    recorder.command("/bin/binary0").finish(Outcome::Ok);
    let m = metrics(&storage, at, at + 1);
    assert_eq!(m["health"]["command"].as_object().unwrap().len(), 33);
    assert_eq!(m["health"]["command"]["other"]["calls"], 1);
    assert_eq!(m["health"]["command"]["binary0"]["calls"], 2);
    assert!(m["health"]["command"]["new-after-restart"].is_null());
}

#[tokio::test(flavor = "current_thread")]
async fn app_focus_records_success_failure_timeout_and_cancellation() {
    use fleet::runtime::hc::{HcOptions, create_hc};
    use std::os::unix::fs::PermissionsExt;
    let (dir, storage) = storage();
    let recorder = Recorder::new(Rc::new(|_| {}), Rc::new(|| AT));
    storage.set_health_recorder(recorder.clone()).unwrap();
    let reply = dir.path().join("hc-focus");
    std::fs::write(&reply, r#"#!/bin/sh
while IFS= read -r request; do
  id=$(printf '%s' "$request" | /usr/bin/sed -E 's/.*"id":([0-9]+).*/\1/')
  printf '{"jsonrpc":"2.0","id":%s,"result":{"terminals":[{"state":"live","address":"pane","labels":{"fleet.agent":"worker"}}]}}\n' "$id"
done
"#).unwrap();
    let app = dir.path().join("focus-app");
    std::fs::write(&app, "#!/bin/sh\nprintf ready > \"$FOCUS_READY\"\ncase \"$FOCUS_MODE\" in ok) exit 0;; fail) exit 7;; *) exec sleep 30;; esac\n").unwrap();
    for path in [&reply, &app] {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    for mode in ["ok", "fail", "timeout", "cancel"] {
        let ready = dir.path().join(format!("ready-{mode}"));
        let hc = create_hc(HcOptions {
            binary: reply.to_string_lossy().into_owned(),
            app: Some(app.to_string_lossy().into_owned()),
            env: vec![
                ("FOCUS_MODE".into(), mode.into()),
                ("FOCUS_READY".into(), ready.to_string_lossy().into_owned()),
            ],
            health: Some(recorder.clone()),
            ..Default::default()
        });
        if mode == "cancel" {
            let mut pending = Box::pin(hc.agent_focus("worker"));
            tokio::time::timeout(Duration::from_secs(5), async {
                loop {
                    tokio::select! {
                        result = &mut pending => panic!("focus finished before cancellation: {result:?}"),
                        () = tokio::time::sleep(Duration::from_millis(10)) => {
                            if ready.exists() { break; }
                        }
                    }
                }
            }).await.unwrap();
            drop(pending);
        } else if mode == "timeout" {
            let focus = clock::skip_to_deadline(hc.agent_focus("worker"), || ready.exists());
            assert_eq!(focus.await.unwrap_err().code, "timeout");
        } else {
            let result = hc.agent_focus("worker").await;
            match mode {
                "ok" => result.unwrap(),
                "fail" => assert_eq!(result.unwrap_err().code, "hc_failed"),
                _ => unreachable!(),
            }
        }
        assert!(ready.exists(), "the real app invocation must start");
        hc.shutdown().await;
    }
    let m = metrics(&storage, AT, AT + 1);
    let focus = &m["health"]["host"]["agent.focus"];
    assert_eq!(focus["calls"], 4);
    assert_eq!(focus["ok"], 1);
    assert_eq!(focus["failed"], 1);
    assert_eq!(focus["timeouts"], 1);
    assert_eq!(focus["cancelled"], 1);
}

#[tokio::test(flavor = "current_thread")]
async fn send_spawn_sink_survives_last_caller_cancellation_and_counts_two_real_spawns() {
    fn assert_send<T: Send + Clone>() {}
    assert_send::<fleet::health::CommandSpawnSink>();
    let (_da, a) = storage();
    let (_db, b) = storage();
    let ra = Recorder::default();
    let rb = Recorder::default();
    a.set_health_recorder(ra.clone()).unwrap();
    b.set_health_recorder(rb.clone()).unwrap();
    let sink = ra.command_spawn_sink("/private/hc");
    let other = rb.command_spawn_sink("/private/hc");
    let (release, wait) = std::sync::mpsc::channel::<()>();
    let worker = std::thread::spawn(move || {
        wait.recv().unwrap();
        for _ in 0..2 {
            let started = std::time::Instant::now();
            let spawned = std::process::Command::new("/usr/bin/true").spawn();
            sink.record(
                if spawned.is_ok() {
                    Outcome::Ok
                } else {
                    Outcome::Failed
                },
                started.elapsed(),
            );
            assert!(spawned.unwrap().wait().unwrap().success());
        }
    });
    let since = fleet::time::now_ms();
    assert!(
        tokio::time::timeout(Duration::from_millis(10), async {
            let _span = ra.host("terminal.list");
            std::future::pending::<()>().await;
        })
        .await
        .is_err()
    );
    release.send(()).unwrap();
    worker.join().unwrap();
    // No later host call: query alone must merge the supervisor's observations.
    let m = metrics(&a, since - 1, fleet::time::now_ms() + 1);
    assert_eq!(m["health"]["host"]["terminal.list"]["cancelled"], 1);
    assert_eq!(m["health"]["command"]["hc.spawn"]["calls"], 2);
    assert_eq!(m["health"]["command"]["hc.spawn"]["ok"], 2);
    assert!(
        metrics(&b, since - 1, fleet::time::now_ms() + 1)["health"]["command"]["hc.spawn"]
            .is_null()
    );
    other.record(Outcome::Failed, Duration::from_millis(1));
    let mb = metrics(&b, since - 1, fleet::time::now_ms() + 1);
    assert_eq!(mb["health"]["command"]["hc.spawn"]["calls"], 1);
    assert_eq!(mb["health"]["command"]["hc.spawn"]["failed"], 1);
    assert_eq!(
        metrics(&a, since - 1, fleet::time::now_ms() + 1)["health"]["command"]["hc.spawn"]["calls"],
        2
    );
}
