//! The owner's `series` method: 24 hourly entries per metric, each dated by
//! the column its write makes final, `null` for an hour without a row.

mod common;
#[cfg(target_os = "macos")]
#[path = "common/platform.rs"]
mod platform;

use common::temp_dir;
use fleet::storage::db::{SERIES_QUERIES, Storage};
use fleet::time::{iso_string, parse_ms};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use tempfile::TempDir;

const HOUR: i64 = 3_600_000;

fn now() -> i64 {
    parse_ms("2026-11-25T10:30:00.000Z").expect("date")
}

/// The first hour of the window at `now()`.
fn from() -> i64 {
    parse_ms("2026-11-24T11:00:00.000Z").expect("date")
}

struct Rig {
    _dir: TempDir,
    storage: Storage,
    raw: Connection,
}

fn rig() -> Rig {
    let dir = temp_dir();
    let path = dir.path().join("fleet.sqlite");
    let storage = Storage::open(&path).expect("open");
    let raw = Connection::open(&path).expect("raw");
    raw.execute_batch("PRAGMA foreign_keys = OFF")
        .expect("pragma");
    Rig {
        _dir: dir,
        storage,
        raw,
    }
}

impl Rig {
    fn wake(&self, key: &str, created: i64, started: Option<i64>) {
        self.raw
            .execute(
                "INSERT INTO wakes (key, thread, rule, event, created_at, started_at)
                 VALUES (?1, 't1', 'checks-failed', 'e', ?2, ?3)",
                params![key, iso_string(created), started.map(iso_string)],
            )
            .expect("wake");
    }

    fn tick(&self, id: &str, admitted: i64, outcome: Option<&str>, ended: Option<i64>) {
        self.raw
            .execute(
                "INSERT INTO ticks (id, agent, trigger, slot, admitted_at, outcome, ended_at)
                 VALUES (?1, 'a', 'cron', ?1, ?2, ?3, ?4)",
                params![id, iso_string(admitted), outcome, ended.map(iso_string)],
            )
            .expect("tick");
    }

    fn session(
        &self,
        id: &str,
        kind: &str,
        started: i64,
        ended: Option<i64>,
        tokens: Option<(i64, i64)>,
    ) {
        self.raw
            .execute(
                "INSERT INTO sessions (id, run_id, kind, harness, started_at, ended_at, input_tokens, cached_input_tokens, output_tokens)
                 VALUES (?1, 1, ?2, 'claude', ?3, ?4, ?5, ?6, ?7)",
                params![
                    id,
                    kind,
                    iso_string(started),
                    ended.map(iso_string),
                    tokens.map(|pair| pair.0),
                    tokens.map(|_| 1_000),
                    tokens.map(|pair| pair.1),
                ],
            )
            .expect("session");
    }

    fn health(&self, hour: i64, key: &str, calls: i64, duration_us: i64) {
        self.raw
            .execute(
                "INSERT INTO health_buckets (hour, key, calls, ok, failed, timeouts, cancelled, duration_us, max_us)
                 VALUES (?1, ?2, ?3, ?3, 0, 0, 0, ?4, ?4)",
                params![hour, key, calls, duration_us],
            )
            .expect("health");
    }

    fn series(&self) -> Value {
        self.storage.series(now()).expect("series")
    }
}

fn line<'a>(series: &'a Value, metric: &str) -> &'a [Value] {
    series[metric].as_array().expect("array")
}

/// The entry of `metric` at hour `index` of the window.
fn at(series: &Value, metric: &str, index: usize) -> Value {
    line(series, metric)[index].clone()
}

fn only(series: &Value, metric: &str) -> Vec<(usize, Value)> {
    line(series, metric)
        .iter()
        .enumerate()
        .filter(|(_, value)| !value.is_null())
        .map(|(index, value)| (index, value.clone()))
        .collect()
}

#[test]
fn an_empty_store_answers_24_nulls_per_metric_from_the_window_start() {
    let rig = rig();
    let series = rig.series();
    assert_eq!(series["from"], json!("2026-11-24T11:00:00.000Z"));
    for metric in ["wakes", "ticksOk", "ticksFailed", "tokens", "socketMs"] {
        assert_eq!(line(&series, metric), vec![Value::Null; 24], "{metric}");
    }
    assert_eq!(series.as_object().expect("object").len(), 6);
}

#[test]
fn the_window_ends_with_the_current_hour_and_its_edges_are_half_open() {
    let rig = rig();
    rig.wake("before", from() - 1, Some(from() - 1));
    rig.wake("first", from(), Some(from()));
    rig.wake("last", from() + 24 * HOUR - 1, Some(from() + 24 * HOUR - 1));
    rig.wake("after", from() + 24 * HOUR, Some(from() + 24 * HOUR));
    let series = rig.series();
    assert_eq!(only(&series, "wakes"), vec![(0, json!(1)), (23, json!(1))]);
    assert_eq!(
        from() + 24 * HOUR - 1,
        parse_ms("2026-11-25T10:59:59.999Z").expect("date")
    );
}

#[test]
fn wakes_count_by_started_at_and_a_pending_wake_counts_nowhere() {
    let rig = rig();
    rig.wake("late-start", from() + HOUR, Some(from() + 5 * HOUR + 7));
    rig.wake("same", from() + 5 * HOUR, Some(from() + 5 * HOUR + 9));
    rig.wake("pending", from() + 6 * HOUR, None);
    rig.wake(
        "started-after-window-created-inside",
        from() + 2 * HOUR,
        Some(from() + 30 * HOUR),
    );
    rig.wake(
        "created-before-window",
        from() - 3 * HOUR,
        Some(from() + 7 * HOUR),
    );
    let series = rig.series();
    assert_eq!(only(&series, "wakes"), vec![(5, json!(2)), (7, json!(1))]);
}

#[test]
fn ticks_count_by_ended_at_ok_apart_from_the_four_failures_and_an_open_tick_counts_nowhere() {
    let rig = rig();
    let hour = from() + 3 * HOUR;
    rig.tick("a", hour - 2 * HOUR, Some("ok"), Some(hour + 1));
    rig.tick("b", hour, Some("ok"), Some(hour + 2));
    rig.tick("c", hour, Some("error"), Some(hour + 3));
    rig.tick("d", hour, Some("timeout"), Some(hour + 4));
    rig.tick("e", hour, Some("spawn-failed"), Some(hour + 5));
    rig.tick("f", hour, Some("output-too-large"), Some(hour + 6));
    rig.tick("open", hour, None, None);
    rig.tick("outside", hour, Some("ok"), Some(from() - 1));
    let series = rig.series();
    assert_eq!(only(&series, "ticksOk"), vec![(3, json!(2))]);
    assert_eq!(only(&series, "ticksFailed"), vec![(3, json!(4))]);
}

#[test]
fn ticks_of_one_kind_leave_the_other_line_null() {
    let rig = rig();
    rig.tick("a", from(), Some("error"), Some(from() + HOUR + 1));
    rig.tick("b", from(), Some("ok"), Some(from() + 2 * HOUR + 1));
    let series = rig.series();
    assert_eq!(only(&series, "ticksOk"), vec![(2, json!(1))]);
    assert_eq!(only(&series, "ticksFailed"), vec![(1, json!(1))]);
}

#[test]
fn tokens_sum_one_shot_sessions_by_end_hour_and_unrecorded_tokens_leave_null() {
    let rig = rig();
    rig.session(
        "a",
        "one-shot",
        from() + 2 * HOUR + 10,
        Some(from() + 3 * HOUR + 10),
        Some((100, 20)),
    );
    rig.session(
        "b",
        "one-shot",
        from() + 3 * HOUR,
        Some(from() + 3 * HOUR + 500),
        Some((5, 1)),
    );
    rig.session(
        "unrecorded",
        "one-shot",
        from() + 4 * HOUR,
        Some(from() + 4 * HOUR + 1),
        None,
    );
    rig.session(
        "zero",
        "one-shot",
        from() + 6 * HOUR,
        Some(from() + 6 * HOUR + 1),
        Some((0, 0)),
    );
    rig.session(
        "pane",
        "pane",
        from() + 3 * HOUR,
        Some(from() + 3 * HOUR + 2),
        Some((9000, 9000)),
    );
    rig.session("open", "one-shot", from() + 7 * HOUR, None, Some((7, 7)));
    rig.session(
        "mixed-hour-pane",
        "pane",
        from() + 8 * HOUR,
        Some(from() + 8 * HOUR + 1),
        Some((1, 1)),
    );
    rig.session(
        "mixed-hour-shot",
        "one-shot",
        from() + 8 * HOUR,
        Some(from() + 8 * HOUR + 2),
        Some((3, 4)),
    );
    let series = rig.series();
    assert_eq!(
        only(&series, "tokens"),
        vec![(3, json!(126)), (6, json!(0)), (8, json!(7))]
    );
}

#[test]
fn socket_latency_is_one_division_of_the_sums_over_the_socket_keys() {
    let rig = rig();
    let hour = from() + 4 * HOUR;
    rig.health(hour, "socket.status", 1, 10_000);
    rig.health(hour, "socket.item", 9, 9_000);
    rig.health(hour, "socket.other", 0, 0);
    rig.health(hour, "socket.ask-result", 10, 1_000);
    rig.health(hour, "board.render", 100, 99_000_000);
    rig.health(hour, "socket.ask", 1, 60_000_000);
    rig.health(hour, "socket.ask-thread", 2, 90_000_000);
    rig.health(hour + HOUR, "socket.ask", 1, 60_000_000);
    rig.health(from() - HOUR, "socket.status", 1, 1_000);
    rig.health(from() + 24 * HOUR, "socket.status", 1, 1_000);
    let series = rig.series();
    assert_eq!(only(&series, "socketMs"), vec![(4, json!(1.0))]);
}

#[test]
fn a_metric_without_rows_in_an_hour_stays_null_while_others_fill_it() {
    let rig = rig();
    rig.wake("w", from(), Some(from() + 11 * HOUR));
    let series = rig.series();
    assert_eq!(at(&series, "wakes", 11), json!(1));
    for metric in ["ticksOk", "ticksFailed", "tokens", "socketMs"] {
        assert_eq!(at(&series, metric, 11), Value::Null, "{metric}");
    }
}

#[test]
fn each_series_query_searches_an_index() {
    let rig = rig();
    let text = [iso_string(from()), iso_string(from() + 24 * HOUR)];
    for (number, sql) in SERIES_QUERIES.iter().enumerate() {
        let mut statement = rig
            .raw
            .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
            .expect("prepare");
        let details: Vec<String> = if number < 3 {
            statement
                .query_map(params![text[0], text[1]], |row| row.get(3))
                .expect("plan")
                .map(|detail| detail.expect("detail"))
                .collect()
        } else {
            statement
                .query_map(params![from(), from() + 24 * HOUR], |row| row.get(3))
                .expect("plan")
                .map(|detail| detail.expect("detail"))
                .collect()
        };
        assert!(
            details
                .iter()
                .any(|detail| detail.starts_with("SEARCH") && detail.contains("INDEX")),
            "query {number} does not search an index: {details:?}"
        );
        assert!(
            details
                .iter()
                .all(|detail| !detail.starts_with("SCAN") || detail.contains("INDEX")),
            "query {number} scans a table: {details:?}"
        );
    }
}

#[cfg(target_os = "macos")]
mod socket {
    use super::platform::{install_fake_harness, node_path};
    use crate::common::support::{Setup, call, run};
    use crate::common::{FleetFixture, agent_file, files, temp_dir, write_fleet};
    use fleet::config::schema::{HarnessKind, HarnessProfile};
    use fleet::daemon::daemon::{DaemonOneShotResult, OneShotRequest, start_daemon};
    use serde_json::{Value, json};
    use tempfile::TempDir;

    #[test]
    fn the_owner_gets_24_entry_arrays_and_from_and_a_param_is_refused() {
        run(async {
            let setup = Setup::new();
            let daemon = start_daemon(setup.options()).await.expect("start");
            let reply = call(&daemon.socket_path, json!({"id": 1, "method": "series"})).await;
            assert_eq!(reply["ok"], json!(true), "{reply}");
            let result = &reply["result"];
            assert!(
                result["from"]
                    .as_str()
                    .is_some_and(|from| from.ends_with(":00:00.000Z"))
            );
            for metric in ["wakes", "ticksOk", "ticksFailed", "tokens", "socketMs"] {
                assert_eq!(
                    result[metric].as_array().map(Vec::len),
                    Some(24),
                    "{metric}"
                );
            }
            let refused = call(
                &daemon.socket_path,
                json!({"id": 2, "method": "series", "params": {"since": "1h"}}),
            )
            .await;
            assert_eq!(refused["ok"], json!(false), "{refused}");
            assert_eq!(refused["error"], json!("series takes no params"));
            let hello = call(&daemon.socket_path, json!({"id": 3, "method": "hello"})).await;
            assert_eq!(hello["result"]["methods"]["series"], json!("owner"));
            daemon.stop().await.expect("stop");
        });
    }

    #[test]
    fn a_fleet_session_is_refused() {
        run(async {
            let held = TempDir::new_in("/tmp").expect("dir");
            let harness = install_fake_harness(held.path());
            let setup = Setup::with_fleet(write_fleet(FleetFixture {
                toml: Some(format!(
                    "timezone = \"Europe/Paris\"\n[binaries]\nnode = \"{}\"\nherdr = \"{}\"\nclaude = \"{}\"\n",
                    node_path().display(),
                    harness.display(),
                    harness.display()
                )),
                agents: files(&[(
                    "alpha.md",
                    &agent_file("harness:\n  kind: claude", "reply done"),
                )]),
                projects: None,
            }));
            std::fs::create_dir_all(setup.data_dir()).expect("data dir");
            std::fs::set_permissions(
                setup.data_dir(),
                std::os::unix::fs::PermissionsExt::from_mode(0o700),
            )
            .expect("chmod");
            let daemon = start_daemon(setup.options()).await.expect("start");
            let script = r#"const s=require("node:net").connect(process.env.FLEET_SOCKET);s.end(JSON.stringify({method:"series"})+"\n");s.on("data",(d)=>process.stdout.write(d));"#;
            let cwd = temp_dir();
            let shot = daemon
                .run_one_shot(OneShotRequest {
                    label: Default::default(),
                    ask: None,
                    harness: HarnessProfile {
                        kind: HarnessKind::Claude,
                        model: None,
                        args: None,
                        context_limit: None,
                    },
                    prompt: format!(
                        "run {}",
                        json!([[node_path().to_string_lossy(), "-e", script]])
                    ),
                    cwd: cwd.path().to_string_lossy().into_owned(),
                    timeout_ms: 60_000,
                    agent: Some("alpha".into()),
                    chain: None,
                    stack: None,
                })
                .await
                .expect("one shot");
            let DaemonOneShotResult::Done { result, session_id } = shot else {
                panic!("paused");
            };
            let text = result.text.filter(|text| !text.is_empty()).expect("output");
            let ran: Vec<Value> = serde_json::from_str(&text).expect("json output");
            let reply: Value =
                serde_json::from_str(ran[0]["stdout"].as_str().expect("stdout")).expect("reply");
            assert_eq!(reply["ok"], json!(false), "{reply}");
            assert_eq!(reply["code"], json!("forbidden"));
            assert!(
                reply["error"]
                    .as_str()
                    .is_some_and(|error| error.contains(&format!(
                        "owner action refused: caller descends from fleet session {}",
                        session_id.expect("session id")
                    ))),
                "{reply}"
            );
            daemon.stop().await.expect("stop");
        });
    }
}
