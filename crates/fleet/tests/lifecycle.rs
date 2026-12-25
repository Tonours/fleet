//! Port of `test/lifecycle.test.ts`: the daemon as a process.

mod common;
#[path = "common/platform.rs"]
mod platform;

use common::support::{Setup, call, run, spawn_daemon, sqlite_read};
#[allow(unused_imports)]
use common::temp_dir;
use common::{FleetFixture, agent_file_default, files, write_fleet};
use regex::Regex;
use serde_json::json;
use std::fs;

fn clean_stop(signal: i32) {
    run(async move {
        let setup = Setup::first_start(write_fleet(FleetFixture::default()));
        let mut daemon = spawn_daemon(&setup.config_dir(), &setup.data_dir(), &[]);
        daemon.ready().await.expect("ready");
        daemon.signal(signal);
        assert_eq!(daemon.exit().await, Some(0));
        assert!(!setup.socket().exists());
        let (clean, reason): (i64, String) = sqlite_read(
            &setup.data_dir(),
            "SELECT clean, reason FROM daemon_runs",
            |row| Ok((row.get(0)?, row.get(1)?)),
        );
        assert_eq!((clean, reason.as_str()), (1, "clean"));
    });
}

// it: stops cleanly on SIGTERM
#[test]
fn stops_cleanly_on_sigterm() {
    clean_stop(libc::SIGTERM);
}

// it: stops cleanly on SIGINT
#[test]
fn stops_cleanly_on_sigint() {
    clean_stop(libc::SIGINT);
}

// it: ignores SIGHUP
#[test]
fn ignores_sighup() {
    run(async {
        let setup = Setup::new();
        let mut daemon = spawn_daemon(&setup.config_dir(), &setup.data_dir(), &[]);
        daemon.ready().await.expect("ready");
        daemon.signal(libc::SIGHUP);
        platform::wait_for(|| daemon.stderr().contains("SIGHUP ignored"), 5000).await;
        let status = call(&setup.socket(), json!({"method": "status"})).await;
        assert_eq!(status["ok"], json!(true));
        daemon.signal(libc::SIGTERM);
        assert_eq!(daemon.exit().await, Some(0));
    });
}

// it: restarts after kill -9, replacing the stale socket and reporting the crash
#[test]
fn restarts_after_kill_9_replacing_the_stale_socket_and_reporting_the_crash() {
    run(async {
        let setup = Setup::new();
        let mut first = spawn_daemon(&setup.config_dir(), &setup.data_dir(), &[]);
        first.ready().await.expect("ready");
        first.signal(libc::SIGKILL);
        first.exit().await;
        assert!(setup.socket().exists());

        let mut second = spawn_daemon(&setup.config_dir(), &setup.data_dir(), &[]);
        second.ready().await.expect("ready");
        assert!(second.stderr().contains("removing stale socket"));
        assert!(
            second
                .stderr()
                .contains("previous run 1 ended without a clean stop")
        );
        let status = call(&setup.socket(), json!({"method": "status"})).await;
        assert_eq!(status["ok"], json!(true));
        assert_eq!(status["result"]["pid"], json!(second.pid()));
        assert_eq!(status["result"]["run"]["id"], json!(2));
        assert_eq!(status["result"]["run"]["pid"], json!(second.pid()));
        let previous = &status["result"]["previousRun"];
        assert_eq!(previous["id"], json!(1));
        assert_eq!(previous["pid"], json!(first.pid()));
        assert_eq!(previous["clean"], json!(false));
        assert_eq!(previous["reason"], json!("crashed"));
        second.signal(libc::SIGTERM);
        assert_eq!(second.exit().await, Some(0));
    });
}

// it: exits non-zero on an invalid configuration, creating neither socket nor storage
#[test]
fn exits_non_zero_on_an_invalid_configuration_creating_neither_socket_nor_storage() {
    run(async {
        let fleet = write_fleet(FleetFixture {
            agents: files(&[("a.md", &agent_file_default("harness:\n  kind: emacs"))]),
            ..FleetFixture::default()
        });
        let setup = Setup::first_start(fleet);
        let mut daemon = spawn_daemon(&setup.config_dir(), &setup.data_dir(), &[]);
        assert_eq!(daemon.exit().await, Some(1));
        assert!(daemon.stderr().contains("agents/a.md: harness.kind"));
        assert!(!setup.data_dir().exists());
    });
}

// it: exits non-zero on a corrupt fleet.sqlite without listening
#[test]
fn exits_non_zero_on_a_corrupt_fleet_sqlite_without_listening() {
    run(async {
        let setup = Setup::new();
        let mut first = spawn_daemon(&setup.config_dir(), &setup.data_dir(), &[]);
        first.ready().await.expect("ready");
        first.signal(libc::SIGTERM);
        first.exit().await;
        fs::write(setup.data_dir().join("fleet.sqlite"), vec![7u8; 8192]).expect("corrupt");
        let mut daemon = spawn_daemon(&setup.config_dir(), &setup.data_dir(), &[]);
        assert_eq!(daemon.exit().await, Some(1));
        assert!(daemon.stderr().contains("storage: open"));
        assert!(!setup.socket().exists());
    });
}

// it: exits non-zero when another connection holds fleet.sqlite locked
#[test]
fn exits_non_zero_when_another_connection_holds_fleet_sqlite_locked() {
    run(async {
        let setup = Setup::new();
        let mut first = spawn_daemon(&setup.config_dir(), &setup.data_dir(), &[]);
        first.ready().await.expect("ready");
        first.signal(libc::SIGTERM);
        first.exit().await;
        let holder =
            rusqlite::Connection::open(setup.data_dir().join("fleet.sqlite")).expect("open");
        holder.execute_batch("BEGIN EXCLUSIVE").expect("lock");
        let mut daemon = spawn_daemon(&setup.config_dir(), &setup.data_dir(), &[]);
        assert_eq!(daemon.exit().await, Some(1));
        assert!(
            Regex::new("storage: .*locked")
                .expect("pattern")
                .is_match(&daemon.stderr())
        );
        assert!(!setup.socket().exists());
        holder.execute_batch("ROLLBACK").expect("unlock");
    });
}

// it: exits non-zero when a daemon already serves the socket, leaving it running
#[test]
fn exits_non_zero_when_a_daemon_already_serves_the_socket_leaving_it_running() {
    run(async {
        let setup = Setup::new();
        let mut first = spawn_daemon(&setup.config_dir(), &setup.data_dir(), &[]);
        first.ready().await.expect("ready");
        let mut second = spawn_daemon(&setup.config_dir(), &setup.data_dir(), &[]);
        assert_eq!(second.exit().await, Some(1));
        assert!(second.stderr().contains("already serving"));
        let status = call(&setup.socket(), json!({"method": "status"})).await;
        assert_eq!(status["result"]["pid"], json!(first.pid()));
        assert_eq!(status["result"]["run"]["id"], json!(1));
        first.signal(libc::SIGTERM);
        assert_eq!(first.exit().await, Some(0));
    });
}
