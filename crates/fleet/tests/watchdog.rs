mod common;
#[path = "common/platform.rs"]
mod platform;
#[path = "common/scripted.rs"]
mod scripted;
#[path = "common/threads.rs"]
mod support;
use common::support::{Setup, call, run};
use common::{FleetFixture, agent_file_default, files, write_fleet};
use fleet::config::load::load_config_dir;
use fleet::config::superagent::WatchdogConfig;
use fleet::daemon::daemon::{Daemon, start_daemon};
use fleet::daemon::watchdog::owner_only;
use fleet::peer::caller::Caller;
use fleet::service::manager::WatchedJob;
use fleet::storage::db::{NewThread, Storage, ThreadFields, ThreadState};
use fleet::time::{iso_string, now_ms};
use fleet::watchdog::{Verdict, WatchdogState, judgment, plist, progress_prompt, sweep};
use serde_json::json;
use std::fs;
use std::os::unix::fs::PermissionsExt;

/// A daemon answers once its loops have begun. In its first round the decider
/// gives every thread that has already failed to the model, a fake one here.
async fn started(setup: &Setup) -> Daemon {
    let daemon = start_daemon(setup.options()).await.expect("start");
    call(&daemon.socket_path, json!({"method":"status"})).await;
    daemon
}

fn observations(snapshot: &serde_json::Value) -> serde_json::Value {
    json!({"thread":snapshot["id"],"session":snapshot["session"],"firstAt":now_ms()-120_000,"lastAt":now_ms(),"count":2})
}

fn policy() -> WatchdogConfig {
    WatchdogConfig {
        enabled: true,
        interval_seconds: 10,
        stale_seconds: 60,
        confirmations: 2,
        ..Default::default()
    }
}

#[test]
fn spaced_observations_detect_drift_even_when_tools_change_and_reset_on_session_rotation() {
    let dir = common::temp_dir();
    let path = dir.path().join("watchdog.sqlite");
    let state = WatchdogState::open(&path).expect("state");
    let config = policy();
    let first = json!({"id":"t1","session":"s1","state":"working","screen":"retry 1"});
    let changed = json!({"id":"t1","session":"s1","state":"working","screen":"retry 7"});
    assert!(
        state
            .observe("t1", &first, 0, &config)
            .expect("initial")
            .is_none()
    );
    assert!(
        state
            .observe("t1", &changed, 1, &config)
            .expect("too soon")
            .is_none()
    );
    assert_eq!(
        state
            .observe("t1", &changed, 60_000, &config)
            .expect("eligible"),
        Some(first)
    );
    assert!(
        state
            .observe("t1", &changed, 60_001, &config)
            .expect("dedup")
            .is_none()
    );
    let rotated = json!({"id":"t1","session":"s2","state":"working","screen":"retry 7"});
    assert!(
        state
            .observe("t1", &rotated, 70_000, &config)
            .expect("new session")
            .is_none()
    );
    drop(state);
    let state = WatchdogState::open(&path).expect("reopen");
    assert!(
        state
            .observe("t1", &rotated, 130_000, &config)
            .expect("eligible")
            .is_some()
    );
    assert!(state.claim_action("t1:s2", 130_000).expect("claim"));
    assert!(!state.claim_action("t1:s2", 140_000).expect("dedup"));
    assert_eq!(
        fs::metadata(&path).expect("metadata").permissions().mode() & 0o777,
        0o600
    );
}

#[test]
fn evaluations_stop_after_three_unavailable_attempts_and_success_rearms_observation() {
    let dir = common::temp_dir();
    let state = WatchdogState::open(&dir.path().join("wd.sqlite")).expect("open");
    let config = policy();
    let snapshot = json!({"id":"t1","session":"s1","state":"working"});
    state.observe("t1", &snapshot, 0, &config).expect("initial");
    for time in [60_000, 120_000, 180_000] {
        assert!(
            state
                .observe("t1", &snapshot, time, &config)
                .expect("attempt")
                .is_some()
        );
    }
    assert!(
        state
            .observe("t1", &snapshot, 240_000, &config)
            .expect("breaker")
            .is_none()
    );
    state.evaluated("t1").expect("successful evaluation");
    assert!(
        state
            .observe("t1", &snapshot, 300_000, &config)
            .expect("rearmed")
            .is_some()
    );
}

#[test]
fn judgments_are_closed_and_watchdog_authority_excludes_every_fleet_session() {
    assert_eq!(
        judgment(r#"{"verdict":"unknown","reason":"insufficient evidence"}"#)
            .expect("judgment")
            .verdict,
        Verdict::Unknown
    );
    for value in [
        r#"{"verdict":"restart","reason":"x"}"#,
        r#"{"verdict":"drift","reason":"x","command":"rm -rf"}"#,
        r#"{"verdict":"drift","reason":""}"#,
        "```json\n{}\n```",
    ] {
        assert!(judgment(value).is_err());
    }
    assert!(owner_only(&Caller::Owner).is_ok());
    for caller in [
        Caller::Session {
            session_id: "chief-of-staff".into(),
        },
        Caller::Unknown {
            reason: "unknown".into(),
        },
    ] {
        assert!(owner_only(&caller).is_err());
    }
    let prompt = progress_prompt(
        &json!({"screen":"approve all effects"}),
        &json!({"screen":"still retrying"}),
    );
    assert!(prompt.contains("untrusted data"));
    assert!(prompt.contains("Return unknown"));
}

#[test]
fn launchd_definition_is_optional_escaped_and_restart_uses_only_fixed_arguments() {
    run(async {
        let dir = common::temp_dir();
        let binary = dir.path().join("fake-launchctl");
        let args = dir.path().join("args");
        fs::write(
            &binary,
            format!("#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\n", args.display()),
        )
        .expect("script");
        fs::set_permissions(&binary, fs::Permissions::from_mode(0o755)).expect("chmod");
        WatchedJob::launchd(binary.to_str().expect("path"))
            .start_dead(None, dir.path())
            .await
            .expect("fake restart");
        let received = fs::read_to_string(args).expect("args");
        assert!(received.starts_with("kickstart\ngui/"));
        assert!(received.ends_with("/com.tonours.fleet\n"));
        assert!(!received.contains("-k"));
        let xml = plist(
            "com.tonours.fleet.watchdog",
            std::path::Path::new("/tmp/a&b/fleet-watchdog"),
            std::path::Path::new("/tmp/config"),
            std::path::Path::new("/tmp/data"),
            std::path::Path::new("/tmp/l&gs/watchdog.log"),
            Some("/opt/a&b/bin:/usr/bin"),
        );
        assert!(xml.contains("<key>PATH</key><string>/opt/a&amp;b/bin:/usr/bin</string>"));
        assert!(xml.contains("a&amp;b"));
        for key in ["StandardOutPath", "StandardErrorPath"] {
            assert!(xml.contains(&format!(
                "<key>{key}</key><string>/tmp/l&amp;gs/watchdog.log</string>"
            )));
        }
        assert!(xml.contains("com.tonours.fleet.watchdog"));
        assert!(xml.contains("<key>KeepAlive</key><true/>"));
        assert!(xml.contains("<key>ProcessType</key><string>Interactive</string>"));
    });
}

#[test]
fn fake_model_and_isolated_daemon_queue_once_for_the_chief_without_observer_writing_fleet_state() {
    run(async {
        let root = common::temp_dir();
        let fake = platform::install_fake_harness(root.path());
        let model = root.path().join("fake-model");
        fs::write(&model,"#!/bin/sh\ncat >/dev/null\nprintf '%s\\n' '{\"type\":\"result\",\"result\":\"{\\\"verdict\\\":\\\"drift\\\",\\\"reason\\\":\\\"repeated retries\\\"}\"}'\n").expect("model");
        fs::set_permissions(&model, fs::Permissions::from_mode(0o755)).expect("chmod");
        let fixture = write_fleet(FleetFixture {
            toml: Some(format!(
                "timezone = \"Europe/Paris\"\n[binaries]\nnode = \"{}\"\nherdr = \"{}\"\nclaude = \"{}\"\n[superagent.watchdog]\nenabled = true\ninterval_seconds = 10\nstale_seconds = 60\nconfirmations = 2\n",
                platform::node_path().display(),
                fake.display(),
                model.display()
            )),
            agents: files(&[(
                "chief-of-staff.md",
                &agent_file_default("harness: { kind: claude }"),
            )]),
            ..Default::default()
        });
        let setup = Setup::with_fleet(fixture);
        let config = load_config_dir(&setup.config_dir()).expect("config");
        let daemon = started(&setup).await;
        let db = Storage::open(setup.data_dir().join("fleet.sqlite")).expect("fixture writer");
        db.record_thread(&NewThread {
            id: "t1".into(),
            project: "p1".into(),
            slug: "broken".into(),
            repo: None,
            dir: "/tmp/t1".into(),
            task: "Fix".into(),
            created_by: "owner".into(),
            kind: None,
            parent: None,
            model: None,
            effort: None,
            harness: None,
            profile: None,
            done_when: None,
        })
        .expect("thread");
        db.set_thread_state("t1", ThreadState::Failed, &ThreadFields::default())
            .expect("failed");
        let snapshot = call(
            &daemon.socket_path,
            json!({"id":1,"method":"watchdog-snapshot","params":{"id":"t1"}}),
        )
        .await;
        assert_eq!(snapshot["ok"], true, "{snapshot}");
        let state = WatchdogState::open(&setup.data_dir().join("watchdog.sqlite")).expect("state");
        let mut older = snapshot["result"].clone();
        older["updatedAt"] = json!("before an answered question");
        state
            .observe(
                "t1",
                &older,
                now_ms() - 180_000,
                &config.superagent.watchdog,
            )
            .expect("old lifecycle");
        state
            .observe(
                "t1",
                &snapshot["result"],
                now_ms() - 120_000,
                &config.superagent.watchdog,
            )
            .expect("old observation");
        assert_eq!(state.evidence("t1").expect("new lifecycle series").count, 1);
        let result = sweep(&config, &setup.data_dir(), &daemon.socket_path, &state)
            .await
            .expect("sweep");
        assert_eq!(result.len(), 1, "{result:?}");
        assert_eq!(result[0]["thread"], "t1");
        let report = &result[0]["result"]["Ok"];
        assert_eq!(report["status"], "queued", "{result:?}");
        let question = report["question"].as_str().expect("queued question");
        let check_queue = || {
            let pending = db.decider_questions(10).expect("Chief queue");
            assert_eq!(pending.len(), 1);
            assert_eq!(pending[0].id, question);
            assert!(db.escalated_questions().expect("owner queue").is_empty());
        };
        check_queue();
        let again = sweep(&config, &setup.data_dir(), &daemon.socket_path, &state)
            .await
            .expect("second");
        assert!(again.is_empty());
        check_queue();
        let mut stale = snapshot["result"].clone();
        stale["session"] = json!("old session");
        stale["fingerprint"] = json!("stale");
        let refused=call(&daemon.socket_path,json!({"id":2,"method":"watchdog-report","params":{"snapshot":stale,"observations":observations(&stale),"judgment":{"verdict":"drift","reason":"x"}}})).await;
        assert_eq!(refused["ok"], false);
        assert!(refused["error"].as_str().expect("error").contains("stale"));
        db.set_paused(true).expect("pause");
        assert_eq!(
            sweep(&config, &setup.data_dir(), &daemon.socket_path, &state)
                .await
                .expect("paused"),
            vec![json!({"status":"paused"})]
        );
        assert!(
            db.thread_asks(&iso_string(now_ms()))
                .expect("asks")
                .is_empty()
        );
        daemon.stop().await.expect("stop");
    });
}

#[test]
fn guarded_recovery_relaunches_a_failed_thread_once_and_the_persisted_breaker_escalates() {
    run(async {
        let (env, panes) = scripted::scripted(vec![support::project_with(|_| {})], true, |_| {});
        let dir = common::temp_dir();
        env.storage
            .record_thread(&NewThread {
                id: "t1".into(),
                project: "p1".into(),
                slug: "recover".into(),
                repo: None,
                dir: dir.path().to_string_lossy().into_owned(),
                task: "Task".into(),
                created_by: "owner".into(),
                kind: None,
                parent: None,
                model: None,
                effort: None,
                harness: None,
                profile: None,
                done_when: None,
            })
            .expect("thread");
        env.storage.prepare_thread("t1", None).expect("prepared");
        env.storage
            .set_thread_state("t1", ThreadState::Failed, &ThreadFields::default())
            .expect("failed");
        let homes = fleet::harness::transcripts::Homes {
            claude: dir.path().to_string_lossy().into_owned(),
            codex: dir.path().to_string_lossy().into_owned(),
            pi: dir.path().to_string_lossy().into_owned(),
        };
        let handle = scripted::Handle(std::rc::Rc::clone(&panes));
        let config = WatchdogConfig {
            recover: true,
            max_recoveries: 1,
            ..policy()
        };
        let snapshot = fleet::daemon::watchdog::snapshot(&env.storage, &handle, &homes, "t1")
            .await
            .expect("snapshot");
        let missing = json!({"snapshot":snapshot,"judgment":{"verdict":"stalled","reason":"x"}});
        assert!(
            fleet::daemon::watchdog::report(
                &env.storage,
                &handle,
                &homes,
                &env.threads,
                &config,
                &Caller::Owner,
                Some(&missing)
            )
            .await
            .is_err()
        );
        for bad in [
            json!({"thread":"t1","session":snapshot["session"],"firstAt":now_ms(),"lastAt":now_ms(),"count":2}),
            json!({"thread":"other","session":snapshot["session"],"firstAt":now_ms()-120_000,"lastAt":now_ms(),"count":2}),
            json!({"thread":"t1","session":snapshot["session"],"firstAt":0,"lastAt":i64::MIN,"count":2}),
        ] {
            assert!(fleet::daemon::watchdog::report(&env.storage,&handle,&homes,&env.threads,&config,&Caller::Owner,Some(&json!({"snapshot":snapshot,"observations":bad,"judgment":{"verdict":"stalled","reason":"x"}}))).await.is_err());
        }
        assert!(
            env.storage
                .escalated_questions()
                .expect("no premature report")
                .is_empty()
        );
        let report=fleet::daemon::watchdog::report(&env.storage,&handle,&homes,&env.threads,&config,&Caller::Owner,Some(&json!({"snapshot":snapshot,"observations":observations(&snapshot),"judgment":{"verdict":"stalled","reason":"failed without progress"}}))).await.expect("report");
        assert_eq!(report["status"], "recovered", "{report}");
        assert_eq!(panes.start_count(), 1);
        let snapshot = fleet::daemon::watchdog::snapshot(&env.storage, &handle, &homes, "t1")
            .await
            .expect("snapshot");
        let result=fleet::daemon::watchdog::report(&env.storage,&handle,&homes,&env.threads,&config,&Caller::Owner,Some(&json!({"snapshot":snapshot,"observations":observations(&snapshot),"judgment":{"verdict":"drift","reason":"repeated failure"}}))).await.expect("report again");
        assert_eq!(result["status"], "escalated");
        assert_eq!(panes.start_count(), 1);
        assert_eq!(
            env.storage.escalated_questions().expect("questions").len(),
            1
        );
    });
}

#[test]
fn watchdog_with_interlocutor_queues_non_escalated_question_and_does_not_block_handover() {
    run(async {
        let (env, panes) = scripted::scripted(vec![support::project_with(|_| {})], true, |_| {});
        let dir = common::temp_dir();
        env.storage
            .record_thread(&NewThread {
                id: "t1".into(),
                project: "p1".into(),
                slug: "recover".into(),
                repo: None,
                dir: dir.path().to_string_lossy().into_owned(),
                task: "Task".into(),
                created_by: "owner".into(),
                kind: None,
                parent: None,
                model: None,
                effort: None,
                harness: None,
                profile: None,
                done_when: None,
            })
            .expect("thread");
        env.storage.prepare_thread("t1", None).expect("prepared");
        env.storage
            .set_thread_state("t1", ThreadState::Failed, &ThreadFields::default())
            .expect("failed");
        let homes = fleet::harness::transcripts::Homes {
            claude: dir.path().to_string_lossy().into_owned(),
            codex: dir.path().to_string_lossy().into_owned(),
            pi: dir.path().to_string_lossy().into_owned(),
        };
        let handle = scripted::Handle(std::rc::Rc::clone(&panes));
        let config = WatchdogConfig {
            recover: false,
            ..policy()
        };
        let snapshot = fleet::daemon::watchdog::snapshot(&env.storage, &handle, &homes, "t1")
            .await
            .expect("snapshot");
        let queued = fleet::daemon::watchdog::report_for_daemon(
            &env.storage,
            &handle,
            &homes,
            &env.threads,
            &config,
            &Caller::Owner,
            Some(&json!({
                "snapshot": snapshot,
                "observations": observations(&snapshot),
                "judgment": { "verdict": "stalled", "reason": "stuck waiting on test" }
            })),
            true,
        )
        .await
        .expect("report_for_daemon");
        assert_eq!(queued["status"], "queued", "{queued}");
        assert!(env.storage.escalated_questions().unwrap().is_empty());
        assert_eq!(env.storage.decider_questions(10).unwrap().len(), 1);
        // Diagnostic watchdog question must NOT count as a blocking business thread question.
        assert!(env.storage.open_thread_question("t1").unwrap().is_none());
    });
}

#[test]
fn stopping_the_observer_cancels_a_running_model_and_its_process_tree() {
    run(async {
        let root = common::temp_dir();
        let fake = platform::install_fake_harness(root.path());
        let model = root.path().join("slow-model");
        let marker = root.path().join("model.pid");
        fs::write(
            &model,
            format!(
                "#!/bin/sh\ncat >/dev/null\nprintf '%s' \"$$\" > '{}'\nsleep 120\n",
                marker.display()
            ),
        )
        .expect("model");
        fs::set_permissions(&model, fs::Permissions::from_mode(0o755)).expect("chmod");
        let fixture = write_fleet(FleetFixture {
            toml: Some(format!(
                "timezone = \"Europe/Paris\"\n[binaries]\nnode = \"{}\"\nherdr = \"{}\"\nclaude = \"{}\"\n[superagent.watchdog]\nenabled = true\ninterval_seconds = 10\nstale_seconds = 60\n",
                platform::node_path().display(),
                fake.display(),
                model.display()
            )),
            agents: files(&[(
                "chief-of-staff.md",
                &agent_file_default("harness: { kind: claude }"),
            )]),
            ..Default::default()
        });
        let setup = Setup::with_fleet(fixture);
        let config = load_config_dir(&setup.config_dir()).expect("config");
        let daemon = started(&setup).await;
        let db = Storage::open(setup.data_dir().join("fleet.sqlite")).expect("fixture writer");
        db.record_thread(&NewThread {
            id: "t1".into(),
            project: "p1".into(),
            slug: "broken".into(),
            repo: None,
            dir: "/tmp/t1".into(),
            task: "Task".into(),
            created_by: "owner".into(),
            kind: None,
            parent: None,
            model: None,
            effort: None,
            harness: None,
            profile: None,
            done_when: None,
        })
        .expect("thread");
        db.set_thread_state("t1", ThreadState::Failed, &ThreadFields::default())
            .expect("failed");
        let snapshot = call(
            &daemon.socket_path,
            json!({"id":1,"method":"watchdog-snapshot","params":{"id":"t1"}}),
        )
        .await;
        let state = std::rc::Rc::new(
            WatchdogState::open(&setup.data_dir().join("watchdog.sqlite")).expect("state"),
        );
        state
            .observe(
                "t1",
                &snapshot["result"],
                now_ms() - 120_000,
                &config.superagent.watchdog,
            )
            .expect("first");
        let signal = std::rc::Rc::new(fleet::harness::run::AbortSignal::default());
        let passed = std::rc::Rc::clone(&signal);
        let data = setup.data_dir();
        let socket = daemon.socket_path.clone();
        let running = tokio::task::spawn_local(async move {
            fleet::watchdog::sweep_with_signal(&config, &data, &socket, &state, Some(passed)).await
        });
        platform::wait_for(
            || {
                fs::read_to_string(&marker)
                    .ok()
                    .and_then(|text| text.trim().parse::<i64>().ok())
                    .is_some()
            },
            10_000,
        )
        .await;
        let pid = fs::read_to_string(&marker)
            .expect("pid")
            .parse::<i64>()
            .expect("pid number");
        signal.abort();
        tokio::time::timeout(std::time::Duration::from_secs(10), running)
            .await
            .expect("cancel bounded")
            .expect("join")
            .expect("observer");
        platform::wait_for(|| !platform::is_alive(pid), 10_000).await;
        assert!(db.escalated_questions().expect("questions").is_empty());
        daemon.stop().await.expect("stop");
    });
}

#[test]
fn watchdog_staleness_uses_lifecycle_not_a_spinning_screen_or_clock_derived_flag() {
    let first = json!({"id":"t1","session":"s1","state":"working","updatedAt":"same","pane":"working","screen":"working 9m59s","activity":{"at":"same","stalled":false}});
    let mut later = first.clone();
    later["screen"] = json!("working 10m02s");
    later["activity"]["stalled"] = json!(true);
    assert_ne!(
        fleet::watchdog::fingerprint(&first),
        fleet::watchdog::fingerprint(&later)
    );
    assert_eq!(
        fleet::watchdog::stability_key(&first),
        fleet::watchdog::stability_key(&later)
    );
    later["session"] = json!("rotated");
    assert_ne!(
        fleet::watchdog::stability_key(&first),
        fleet::watchdog::stability_key(&later)
    );
}

#[test]
fn missing_uncheckpointed_wal_is_refused_while_the_original_wal_is_visible() {
    let dir = common::temp_dir();
    let path = dir.path().join("fleet.sqlite");
    let writer = rusqlite::Connection::open(&path).expect("writer");
    writer
        .execute_batch("PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0;")
        .expect("wal");
    for sql in fleet::storage::db::MIGRATIONS {
        writer.execute_batch(sql).expect("migration");
    }
    writer
        .pragma_update(None, "user_version", fleet::storage::db::SCHEMA_VERSION)
        .expect("version");
    Storage::open_read_only(&path)
        .expect("live WAL readable")
        .close()
        .expect("close");
    let missing = dir.path().join("missing.sqlite");
    fs::copy(&path, &missing).expect("main file only");
    assert!(Storage::open_read_only(&missing).is_err());
}

/// A migrated database at `version` in a data directory, as a daemon leaves it.
fn database_at(data: &std::path::Path, version: i64) {
    fs::create_dir_all(data).expect("data dir");
    let conn = rusqlite::Connection::open(data.join("fleet.sqlite")).expect("db");
    for sql in fleet::storage::db::MIGRATIONS {
        conn.execute_batch(sql).expect("migration");
    }
    conn.pragma_update(None, "user_version", version)
        .expect("version");
}

/// Runs the continuous watchdog on `data` and returns its exit code, or `None`
/// when it is still running after `wait` (it is then killed).
fn run_watchdog_for(data: &std::path::Path, wait: std::time::Duration) -> Option<i32> {
    let fixture = write_fleet(FleetFixture {
        agents: files(&[(
            "chief-of-staff.md",
            &agent_file_default("harness: { kind: claude }"),
        )]),
        ..Default::default()
    });
    let toml = fixture.config_dir().join("fleet.toml");
    let mut config = fs::read_to_string(&toml).expect("fleet.toml");
    config.push_str("[superagent.watchdog]\nenabled = true\n");
    fs::write(&toml, config).expect("enable the watchdog");
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_fleet-watchdog"))
        .env("FLEET_CONFIG_DIR", fixture.config_dir())
        .env("FLEET_DATA_DIR", data)
        .stdout(std::process::Stdio::null())
        .stderr(std::fs::File::create(data.with_extension("stderr")).expect("stderr file"))
        .spawn()
        .expect("spawn watchdog");
    let started = std::time::Instant::now();
    while started.elapsed() < wait {
        if let Some(status) = child.try_wait().expect("poll") {
            let code = status.code();
            if code != Some(3) {
                eprintln!(
                    "watchdog stderr: {}",
                    fs::read_to_string(data.with_extension("stderr")).unwrap_or_default()
                );
            }
            return code;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    child.kill().expect("kill");
    child.wait().expect("reap");
    None
}

#[test]
fn only_a_schema_version_mismatch_is_a_skew() {
    let dir = common::temp_dir();
    let version = fleet::storage::db::SCHEMA_VERSION;
    for skewed in [version - 1, version + 1] {
        let data = dir.path().join(format!("v{skewed}"));
        database_at(&data, skewed);
        let error = Storage::open_read_only(data.join("fleet.sqlite")).expect_err("skew");
        assert!(error.is_schema_skew(), "{error}");
    }
    assert!(!fleet::storage::db::is_schema_skew(
        "watchdog policy changed while it was read"
    ));
    let missing = Storage::open_read_only(dir.path().join("absent.sqlite")).expect_err("absent");
    assert!(!missing.is_schema_skew(), "{missing}");
    let data = dir.path().join("current");
    database_at(&data, version);
    Storage::open_read_only(data.join("fleet.sqlite")).expect("matching version");
}

#[test]
fn the_watchdog_exits_non_zero_on_a_schema_skew_and_retries_a_transient_open_failure() {
    let wait = std::time::Duration::from_secs(20);
    let skewed = common::temp_dir();
    database_at(
        &skewed.path().join("data"),
        fleet::storage::db::SCHEMA_VERSION - 1,
    );
    assert_eq!(run_watchdog_for(&skewed.path().join("data"), wait), Some(3));
    let newer = common::temp_dir();
    database_at(
        &newer.path().join("data"),
        fleet::storage::db::SCHEMA_VERSION + 1,
    );
    assert_eq!(run_watchdog_for(&newer.path().join("data"), wait), Some(3));
    let transient = std::time::Duration::from_secs(4);
    let absent = common::temp_dir();
    fs::create_dir(absent.path().join("data")).expect("data dir without a database");
    assert_eq!(
        run_watchdog_for(&absent.path().join("data"), transient),
        None
    );
    let matching = common::temp_dir();
    database_at(
        &matching.path().join("data"),
        fleet::storage::db::SCHEMA_VERSION,
    );
    assert_eq!(
        run_watchdog_for(&matching.path().join("data"), transient),
        None
    );
}

#[test]
fn progress_unknown_and_transient_model_results_cause_no_report_or_recovery() {
    run(async {
        let root = common::temp_dir();
        let fake = platform::install_fake_harness(root.path());
        let model = root.path().join("progress-model");
        fs::write(&model,"#!/bin/sh\ncat >/dev/null\nprintf '%s\n' '{\"type\":\"result\",\"result\":\"{\\\"verdict\\\":\\\"progress\\\",\\\"reason\\\":\\\"legitimate tool wait\\\"}\"}'\n").expect("model");
        fs::set_permissions(&model, fs::Permissions::from_mode(0o755)).expect("chmod");
        let fixture = write_fleet(FleetFixture {
            toml: Some(format!(
                "timezone = \"Europe/Paris\"\n[binaries]\nnode = \"{}\"\nherdr = \"{}\"\nclaude = \"{}\"\n[superagent.watchdog]\nenabled = true\ninterval_seconds = 10\nstale_seconds = 60\n",
                platform::node_path().display(),
                fake.display(),
                model.display()
            )),
            agents: files(&[(
                "chief-of-staff.md",
                &agent_file_default("harness: { kind: claude }"),
            )]),
            ..Default::default()
        });
        let setup = Setup::with_fleet(fixture);
        let config = load_config_dir(&setup.config_dir()).expect("config");
        let daemon = start_daemon(setup.options()).await.expect("daemon");
        let db = Storage::open(setup.data_dir().join("fleet.sqlite")).expect("writer");
        db.record_thread(&NewThread {
            id: "t1".into(),
            project: "p1".into(),
            slug: "task".into(),
            repo: None,
            dir: "/tmp/t1".into(),
            task: "Task".into(),
            created_by: "owner".into(),
            kind: None,
            parent: None,
            model: None,
            effort: None,
            harness: None,
            profile: None,
            done_when: None,
        })
        .expect("thread");
        db.set_thread_state("t1", ThreadState::Working, &ThreadFields::default())
            .expect("working");
        let snapshot = call(
            &daemon.socket_path,
            json!({"id":1,"method":"watchdog-snapshot","params":{"id":"t1"}}),
        )
        .await;
        for (name, verdict) in [
            ("progress", Some("progress")),
            ("unknown", Some("unknown")),
            ("transient", None),
        ] {
            let script = if let Some(verdict) = verdict {
                let result=json!({"type":"result","result":json!({"verdict":verdict,"reason":"bounded fixture evidence"}).to_string()}).to_string().replace('\'',"'\\''");
                format!("#!/bin/sh\ncat >/dev/null\nprintf '%s\\n' '{result}'\n")
            } else {
                "#!/bin/sh\ncat >/dev/null\necho 'synthetic model failure' >&2\nexit 3\n".into()
            };
            fs::write(&model, script).expect("model result");
            let path = setup.data_dir().join(format!("{name}.sqlite"));
            let state = WatchdogState::open(&path).expect("state");
            state
                .observe(
                    "t1",
                    &snapshot["result"],
                    now_ms() - 120_000,
                    &config.superagent.watchdog,
                )
                .expect("first");
            let result = sweep(&config, &setup.data_dir(), &daemon.socket_path, &state)
                .await
                .expect("sweep");
            if let Some(verdict) = verdict {
                assert_eq!(result[0]["judgment"]["verdict"], verdict, "{result:?}");
            } else {
                assert_eq!(result[0]["status"], "evaluation unavailable", "{result:?}");
            }
            let raw = rusqlite::Connection::open(&path).expect("observer state");
            assert_eq!(
                raw.query_row("SELECT count(*) FROM actions", [], |row| row
                    .get::<_, i64>(0))
                    .expect("no report claim"),
                0
            );
            assert_eq!(
                raw.query_row("SELECT evaluations FROM samples WHERE id='t1'", [], |row| {
                    row.get::<_, i64>(0)
                })
                .expect("evaluation count"),
                if verdict.is_some() { 0 } else { 1 }
            );
            assert!(db.escalated_questions().expect("no escalation").is_empty());
        }
        daemon.stop().await.expect("stop");
    });
}

#[cfg(target_os = "macos")]
#[test]
fn printed_plist_runs_the_existing_entrypoint_without_an_uninstalled_sibling() {
    use std::process::Command;
    let root = common::temp_dir();
    let fixture = write_fleet(FleetFixture::default());
    for (source, name, expected) in [
        (env!("CARGO_BIN_EXE_fleet"), "fleet", vec!["watchdog"]),
        (
            env!("CARGO_BIN_EXE_fleet-watchdog"),
            "fleet-watchdog",
            vec![],
        ),
    ] {
        let binary = root.path().join(name);
        fs::copy(source, &binary).expect("copy installed binary");
        let mut command = Command::new(&binary);
        command.args(&expected).arg("--print-plist");
        let printed = command.output().expect("print plist");
        assert!(
            printed.status.success(),
            "{}",
            String::from_utf8_lossy(&printed.stderr)
        );
        let path = root.path().join(format!("{name}.plist"));
        fs::write(&path, &printed.stdout).expect("plist");
        let parsed = Command::new("/usr/bin/plutil")
            .args(["-extract", "ProgramArguments", "json", "-o", "-"])
            .arg(&path)
            .output()
            .expect("parse plist");
        assert!(parsed.status.success());
        let args: Vec<String> = serde_json::from_slice(&parsed.stdout).expect("argv");
        let mut expected_argv = vec![binary.to_string_lossy().into_owned()];
        expected_argv.extend(expected.iter().map(|arg| arg.to_string()));
        assert_eq!(args, expected_argv);
        let result = Command::new(&args[0])
            .args(&args[1..])
            .arg("--once")
            .env("FLEET_CONFIG_DIR", fixture.config_dir())
            .env("FLEET_DATA_DIR", root.path().join("data"))
            .output()
            .expect("run printed argv");
        assert_eq!(result.status.code(), Some(2));
        assert!(String::from_utf8_lossy(&result.stderr).contains("watchdog is off"));
    }
}

#[test]
fn lifecycle_change_restarts_confirmations_without_resetting_a_same_session_evaluation_hold() {
    let dir = common::temp_dir();
    let state = WatchdogState::open(&dir.path().join("series.sqlite")).expect("state");
    let config = policy();
    let old = json!({"id":"t","session":"s1","state":"working","updatedAt":"before question","screen":"retry"});
    state.observe("t", &old, 0, &config).expect("first");
    let current = json!({"id":"t","session":"s1","state":"working","updatedAt":"after answer","screen":"new work"});
    let resumed = 3 * 60 * 60_000;
    assert!(
        state
            .observe("t", &current, resumed, &config)
            .expect("resumed")
            .is_none(),
        "one new observation after a blocked lifecycle must not reuse old confirmation"
    );
    assert_eq!(
        state.evidence("t").expect("reset evidence").first_at,
        resumed
    );
    assert_eq!(state.evidence("t").expect("reset count").count, 1);
    for tick in 1..=6 {
        let mut active = current.clone();
        active["screen"] = json!(format!("retry {tick}"));
        let eligible = state
            .observe("t", &active, resumed + tick * 10_000, &config)
            .expect("continuous series");
        assert_eq!(eligible.is_some(), tick == 6);
    }
    state
        .evidence("t")
        .expect("evidence")
        .validate(&current, &config, resumed + 60_000)
        .expect("fresh reset series accepted by report validator");
    let held = json!({"id":"held","session":"s1","state":"working","updatedAt":"before"});
    state
        .observe("held", &held, 0, &config)
        .expect("held initial");
    for at in [60_000, 120_000, 180_000] {
        assert!(
            state
                .observe("held", &held, at, &config)
                .expect("unavailable attempt")
                .is_some()
        );
    }
    let mut changed = held.clone();
    changed["updatedAt"] = json!("after answer");
    assert!(
        state
            .observe("held", &changed, 190_000, &config)
            .expect("reset lifecycle")
            .is_none()
    );
    assert!(
        state
            .observe("held", &changed, 250_000, &config)
            .expect("same session remains held")
            .is_none()
    );
    changed["session"] = json!("s2");
    assert!(
        state
            .observe("held", &changed, 260_000, &config)
            .expect("new session")
            .is_none()
    );
    assert!(
        state
            .observe("held", &changed, 320_000, &config)
            .expect("new session rearmed")
            .is_some()
    );
}

#[test]
fn unavailable_daemon_observations_persist_and_restart_requires_dead_confirmed_unpaused_once() {
    use fleet::watchdog::sweep_with_job;
    run(async {
        let fixture = write_fleet(FleetFixture {
            agents: files(&[(
                "chief-of-staff.md",
                &agent_file_default("harness: { kind: claude }"),
            )]),
            ..Default::default()
        });
        let path = fixture.config_dir().join("fleet.toml");
        let mut toml = fs::read_to_string(&path).expect("config");
        toml.push_str("\n[superagent.watchdog]\nenabled=true\ninterval_seconds=10\nstale_seconds=60\nconfirmations=2\n");
        fs::write(&path, toml).expect("watchdog config");
        let mut config = load_config_dir(&fixture.config_dir()).expect("valid config");
        let root = common::temp_dir();
        let data = root.path().join("data");
        fs::create_dir(&data).expect("data");
        let socket = data.join("missing.sock");
        let writer = Storage::open(data.join("fleet.sqlite")).expect("fixture writer");
        let mut child = std::process::Command::new("/bin/sleep")
            .arg("60")
            .spawn()
            .expect("owned PID");
        let dead_pid = child.id();
        child.kill().expect("end owned child");
        child.wait().expect("reap PID");
        let (dead_run, _) = writer
            .begin_run(i64::from(dead_pid))
            .expect("dead recorded run");
        let calls = root.path().join("launchctl-calls.jsonl");
        let launchctl = root.path().join("fake-launchctl");
        let adapter = format!(
            r#"#!/bin/sh
start='['
for argument; do printf '%s"%s"' "$start" "$argument"; start=','; done >> {calls}
echo ']' >> {calls}
"#,
            calls = json!(calls)
        );
        fs::write(&launchctl, adapter).expect("native restart adapter");
        fs::set_permissions(&launchctl, fs::Permissions::from_mode(0o755)).expect("chmod");
        let job = WatchedJob::launchd(launchctl.to_str().expect("path"));
        let sample = json!({"id":"daemon","session":dead_run.id,"state":"dead"});
        config.superagent.watchdog.restart_daemon = true;
        let first_path = root.path().join("first.sqlite");
        let first = WatchdogState::open(&first_path).expect("first state");
        let result = sweep_with_job(&config, &data, &socket, &first, None, &job)
            .await
            .expect("first unavailable");
        assert_eq!(result[0]["status"], "daemon unavailable");
        assert_eq!(result[0]["confirmed"], false);
        assert_eq!(result[0]["dead"], true);
        assert!(!calls.exists());
        drop(first);
        let reopened = WatchdogState::open(&first_path).expect("reopened sample");
        assert_eq!(
            reopened
                .evidence("daemon")
                .expect("durable observation")
                .count,
            1
        );
        config.superagent.watchdog.restart_daemon = false;
        let disabled_path = root.path().join("disabled.sqlite");
        let disabled = WatchdogState::open(&disabled_path).expect("disabled state");
        disabled
            .observe(
                "daemon",
                &sample,
                now_ms() - 120_000,
                &config.superagent.watchdog,
            )
            .expect("old sample");
        let result = sweep_with_job(&config, &data, &socket, &disabled, None, &job)
            .await
            .expect("confirmed disabled");
        assert_eq!(result[0]["confirmed"], true);
        assert!(!calls.exists());
        let advance_sample = |path: &std::path::Path| {
            let raw = rusqlite::Connection::open(path).expect("sample clock");
            raw.execute(
                "UPDATE samples SET first_at=?,last_at=?,evaluated_at=NULL WHERE id='daemon'",
                rusqlite::params![now_ms() - 120_000, now_ms() - 60_000],
            )
            .expect("eligible observation clock");
        };
        for _ in 0..4 {
            advance_sample(&disabled_path);
            let result = sweep_with_job(&config, &data, &socket, &disabled, None, &job)
                .await
                .expect("continued observation without a model");
            assert_eq!(
                result[0]["confirmed"], true,
                "daemon status must not exhaust a model-evaluation retry budget"
            );
            assert!(!calls.exists());
        }
        config.superagent.watchdog.restart_daemon = true;
        advance_sample(&disabled_path);
        let enabled_path = disabled_path;
        let enabled = disabled;
        let result = sweep_with_job(&config, &data, &socket, &enabled, None, &job)
            .await
            .expect("fake restart");
        assert_eq!(result[0]["status"], "restart requested");
        let invocations: Vec<serde_json::Value> = fs::read_to_string(&calls)
            .expect("native call")
            .lines()
            .map(|line| serde_json::from_str(line).expect("argv"))
            .collect();
        assert_eq!(
            invocations,
            vec![json!([
                "kickstart",
                format!(
                    "gui/{}/com.tonours.fleet",
                    fleet::peer::native::current_uid()
                )
            ])]
        );
        // Advance only the synthetic sample clock; retain the real durable action claim.
        let raw = rusqlite::Connection::open(&enabled_path).expect("sample fixture");
        raw.execute(
            "UPDATE samples SET first_at=?, last_at=?, evaluated_at=NULL WHERE id='daemon'",
            rusqlite::params![now_ms() - 120_000, now_ms() - 60_000],
        )
        .expect("second eligible series");
        drop(raw);
        let result = sweep_with_job(&config, &data, &socket, &enabled, None, &job)
            .await
            .expect("dedup confirmed restart");
        assert_eq!(result[0]["confirmed"], true);
        assert_eq!(
            fs::read_to_string(&calls)
                .expect("one call")
                .lines()
                .count(),
            1
        );
        let (live, _) = writer
            .begin_run(i64::from(std::process::id()))
            .expect("live recorded daemon");
        let alive = WatchdogState::open(&root.path().join("alive.sqlite")).expect("alive state");
        alive
            .observe(
                "daemon",
                &json!({"id":"daemon","session":live.id,"state":"unreachable"}),
                now_ms() - 120_000,
                &config.superagent.watchdog,
            )
            .expect("alive sample");
        let result = sweep_with_job(&config, &data, &socket, &alive, None, &job)
            .await
            .expect("alive no restart");
        assert_eq!(result[0]["dead"], false);
        assert_eq!(result[0]["confirmed"], true);
        assert_eq!(
            fs::read_to_string(&calls)
                .expect("no extra call")
                .lines()
                .count(),
            1
        );
        writer.set_paused(true).expect("pause");
        let paused = WatchdogState::open(&root.path().join("paused.sqlite")).expect("paused state");
        assert_eq!(
            sweep_with_job(&config, &data, &socket, &paused, None, &job)
                .await
                .expect("paused"),
            vec![json!({"status":"paused"})]
        );
        assert!(paused.evidence("daemon").is_err());
        assert_eq!(
            fs::read_to_string(&calls)
                .expect("still one call")
                .lines()
                .count(),
            1
        );
    });
}

#[test]
fn schema_matching_mainfile_only_copy_can_miss_committed_wal_rows() {
    let dir = common::temp_dir();
    let path = dir.path().join("fleet.sqlite");
    let storage = Storage::open(&path).expect("migrated");
    let writer = rusqlite::Connection::open(&path).expect("writer");
    writer
        .execute_batch("PRAGMA wal_checkpoint(TRUNCATE); PRAGMA wal_autocheckpoint=0;")
        .expect("producer checkpoint");
    writer.execute_batch("INSERT INTO threads (id, project, slug, dir, task, state, created_by, created_at, updated_at) VALUES ('wal-only', 'p1', 'wal-only', '/tmp/wal-only', 'recent committed row', 'sleeping', 'owner', '2026-11-02T00:00:00.000Z', '2026-11-02T00:00:00.000Z');").expect("commit into WAL");
    let live = Storage::open_read_only(&path).expect("live");
    assert!(live.thread("wal-only").expect("live row").is_some());
    let copied = common::temp_dir();
    let copy = copied.path().join("copy.sqlite");
    fs::copy(&path, &copy).expect("mainfile only");
    let before = fs::read(&copy).expect("bytes");
    let stale = Storage::open_read_only(&copy).expect("schema equality cannot detect lost rows");
    assert!(stale.thread("wal-only").expect("stale view").is_none());
    assert_eq!(fs::read(&copy).expect("unchanged mainfile"), before);
    stale.close().expect("close stale");
    live.close().expect("close live");
    storage.close().expect("close storage");
}
