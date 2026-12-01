//! The real daemon's startup policy, with limits changed only in its child shell.

mod common;

use common::support::{Setup, call, run, spawn_daemon_with};
use serde_json::json;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use tokio::time::{Duration, timeout};

fn startup(soft: u64, hard: u64, effective: u64) {
    run(async {
        let setup = Setup::new();
        let root = common::temp_dir();
        let wrapper = root.path().join("limited-daemon");
        fs::write(
            &wrapper,
            format!(
                "#!/bin/sh\nulimit -S -n {soft} || exit 91\nulimit -H -n {hard} || exit 92\nexec \"$FLEET_TEST_DAEMON\"\n"
            ),
        )
        .expect("write child-only limit wrapper");
        fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o755)).expect("chmod wrapper");
        let mut daemon = spawn_daemon_with(
            &wrapper,
            &setup.config_dir(),
            &setup.data_dir(),
            &[("FLEET_TEST_DAEMON", env!("CARGO_BIN_EXE_fleet-daemon"))],
        );
        timeout(Duration::from_secs(15), daemon.ready())
            .await
            .expect("daemon startup deadline")
            .expect("daemon starts with child-only limits; the runner hard limit must allow them");
        let status = call(&setup.socket(), json!({"method": "status"})).await;
        assert_eq!(status["ok"], json!(true));
        let log = daemon.stderr();
        let limit_line = format!("open files limit: soft={effective} hard={hard}");
        let limit_at = log.find(&limit_line).expect("effective limit startup log");
        assert!(limit_at < log.find("daemon ready").expect("ready log"));
        daemon.signal(libc::SIGTERM);
        assert_eq!(daemon.exit().await, Some(0));
    });
}

// it: raises a real daemon from soft 256 to 4096 before becoming ready
#[test]
fn raises_a_real_daemon_from_soft_256_to_4096_before_becoming_ready() {
    startup(256, 4096, 4096);
}

// it: starts a real daemon when the hard limit is below the target
#[test]
fn starts_a_real_daemon_when_the_hard_limit_is_below_the_target() {
    startup(256, 1024, 1024);
}

// it: preserves a real daemon's higher inherited soft limit
#[test]
fn preserves_a_real_daemons_higher_inherited_soft_limit() {
    startup(8192, 8192, 8192);
}

// it: leaves a real daemon's limit at the target
#[test]
fn leaves_a_real_daemons_limit_at_the_target() {
    startup(4096, 4096, 4096);
}
