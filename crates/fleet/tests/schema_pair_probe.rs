//! Opt-in subprocess helper, compiled unchanged at both schema versions.
//! FLEET_SCHEMA_PAIR_ROOT must name the caller's isolated rehearsal directory.
mod common;

use fleet::storage::db::{MIGRATIONS, SCHEMA_VERSION, Storage};
use rusqlite::{Connection, MAIN_DB};
use serde_json::{Value, json};
use std::fs;
use std::path::Path;

fn rows(db: &Connection, table: &str) -> Vec<Vec<String>> {
    let mut statement = db
        .prepare(&format!("SELECT * FROM {table} ORDER BY rowid"))
        .unwrap();
    let columns = statement.column_count();
    statement
        .query_map([], |row| {
            (0..columns)
                .map(|column| row.get_ref(column).map(|value| format!("{value:?}")))
                .collect()
        })
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

fn snapshot(path: &Path) -> Value {
    let db = Connection::open(path).unwrap();
    assert_eq!(
        db.query_row::<String, _, _>("PRAGMA integrity_check", [], |row| row.get(0))
            .unwrap(),
        "ok"
    );
    assert_eq!(
        db.prepare("PRAGMA foreign_key_check")
            .unwrap()
            .query_map([], |_| Ok(()))
            .unwrap()
            .count(),
        0
    );
    json!({"sessions":rows(&db,"sessions"),"wakes":rows(&db,"wakes"),"threads":rows(&db,"threads")})
}

#[test]
#[ignore = "subprocess helper: requires explicit isolated schema-pair root and mode"]
fn schema_pair_probe() {
    let root =
        std::path::PathBuf::from(std::env::var("FLEET_SCHEMA_PAIR_ROOT").expect("isolated root"));
    let mode = std::env::var("FLEET_SCHEMA_PAIR_MODE").expect("probe mode");
    let path = root.join("fleet.sqlite");
    match mode.as_str() {
        "backup59" => {
            assert_eq!(SCHEMA_VERSION, 59);
            fs::create_dir_all(&root).unwrap();
            assert!(!path.exists());
            let db = Connection::open(&path).unwrap();
            db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0;")
                .unwrap();
            for sql in &MIGRATIONS[..59] {
                db.execute_batch(sql).unwrap();
            }
            db.pragma_update(None, "user_version", 59).unwrap();
            db.execute_batch("BEGIN; INSERT INTO daemon_runs(id,pid,started_at) VALUES (1,42,'2026-11-17T08:00:00.000Z'); INSERT INTO sessions(id,run_id,kind,harness,started_at) VALUES ('s-health',1,'one-shot','claude','2026-11-17T08:00:00.000Z'); INSERT INTO threads(id,project,slug,dir,task,state,created_by,created_at,updated_at) VALUES ('t-health','p','health','/scratch','keep','sleeping','owner','2026-11-17T08:00:00.000Z','2026-11-17T08:00:00.000Z'); INSERT INTO wakes(key,thread,rule,event,created_at) VALUES ('health','t-health','resumed','e','2026-11-17T08:00:00.000Z'); UPDATE fleet_state SET paused=1 WHERE id=1; COMMIT;").unwrap();
            assert!(fs::metadata(root.join("fleet.sqlite-wal")).unwrap().len() > 0);
            let before = snapshot(&path);
            fs::write(root.join("expected.json"), before.to_string()).unwrap();
            db.backup(MAIN_DB, root.join("backup59.sqlite"), None)
                .unwrap();
            assert_eq!(snapshot(&root.join("backup59.sqlite")), before);
            println!("online-backup59 WAL committed rows preserved: {before}");
        }
        "migrate" => {
            assert_eq!(SCHEMA_VERSION, 60);
            let storage = Storage::open(&path).unwrap();
            assert_eq!(storage.settings().unwrap().schema_version, 60);
            storage.close().unwrap();
        }
        "writer-refuses60" => {
            assert_eq!(SCHEMA_VERSION, 59);
            let error = Storage::open(&path).unwrap_err().to_string();
            assert!(error.contains("newer than this daemon's 59"), "{error}");
            println!("writer refused: {error}");
        }
        "readers-refuse" | "readers-accept" => {
            let setup = common::support::Setup::new();
            let config = fleet::config::load::load_config_dir(&setup.config_dir()).unwrap();
            let state = fleet::watchdog::WatchdogState::open(
                &root.join(format!("watchdog-{SCHEMA_VERSION}.sqlite")),
            )
            .unwrap();
            let routing = Storage::open_read_only(&path);
            let watchdog = common::support::run(fleet::watchdog::sweep(
                &config,
                &root,
                &root.join("never.sock"),
                &state,
            ));
            if mode == "readers-refuse" {
                let routing = routing.unwrap_err().to_string();
                let watchdog = watchdog.unwrap_err();
                assert!(
                    routing.contains(&format!("expected {SCHEMA_VERSION}")),
                    "{routing}"
                );
                assert!(
                    watchdog.contains(&format!("expected {SCHEMA_VERSION}")),
                    "{watchdog}"
                );
                println!("routing refused: {routing}; watchdog refused: {watchdog}");
            } else {
                let routing = routing.unwrap();
                assert_eq!(routing.routing_threads().unwrap()[0].id, "t-health");
                assert_eq!(routing.open_sessions().unwrap()[0].id, "s-health");
                assert_eq!(watchdog.unwrap(), vec![json!({"status":"paused"})]);
                routing.close().unwrap();
                println!(
                    "routing and watchdog accepted schema {SCHEMA_VERSION}; paused early return exercises real watchdog DB entry without service control"
                );
            }
        }
        _ => panic!("unknown probe mode"),
    }
    if mode != "backup59" {
        let before: Value =
            serde_json::from_str(&fs::read_to_string(root.join("expected.json")).unwrap()).unwrap();
        assert_eq!(
            snapshot(&path),
            before,
            "all populated session/wake/thread columns preserved"
        );
    }
    println!("probe {mode} build schema {SCHEMA_VERSION}: passed");
}
