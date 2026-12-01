mod common;
#[path = "common/hc.rs"]
mod hc;
#[path = "common/platform.rs"]
mod platform;

use fleet::runtime::hc::{Hc, HcOptions, create_hc};
use serde_json::json;
use std::fs;
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

fn fds() -> usize {
    fs::read_dir("/dev/fd").unwrap().count()
}

fn pids(path: &Path) -> Vec<i32> {
    fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .map(|line| line.parse().unwrap())
        .collect()
}

fn alive(pid: i32) -> bool {
    unsafe { libc::kill(pid, 0) == 0 }
}

struct Soak {
    core: hc::IsolatedHc,
    host: Hc,
    spawns: PathBuf,
    version: String,
}

impl Soak {
    fn start(binary: PathBuf) -> Self {
        let version = Command::new(&binary).arg("--version").output().unwrap();
        assert!(version.status.success());
        let version = String::from_utf8(version.stdout).unwrap().trim().to_owned();
        let core = hc::IsolatedHc::start_binary(binary);
        let spawns = core.root.join("connect-pids");
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&spawns)
            .unwrap();
        let wrapper = core.bin().join("hc-observed");
        // exec preserves the observed PID and adds no long-lived helper process.
        fs::write(
            &wrapper,
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"$$\" >> '{}'\nexec '{}' \"$@\"\n",
                spawns.display(),
                core.binary.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o700)).unwrap();
        let host = create_hc(HcOptions {
            binary: wrapper.to_string_lossy().into_owned(),
            env: core.env(),
            ..Default::default()
        });
        Self {
            core,
            host,
            spawns,
            version,
        }
    }

    async fn reads(&self) {
        let (a, b, c) = tokio::join!(
            self.host.server_running(),
            self.host.pane_list("s6-soak"),
            self.host.pane_list("s6-other"),
        );
        assert!(a.unwrap());
        assert!(b.unwrap().is_empty());
        assert!(c.unwrap().is_empty());
    }

    fn sample(&self) -> serde_json::Value {
        let children = pids(&self.spawns);
        let child_fds: Vec<_> = children.iter().copied().filter(|pid| alive(*pid)).map(|pid| {
            let output = Command::new("/usr/sbin/lsof")
                .args(["-a", "-p", &pid.to_string(), "-Ff"])
                .output().unwrap();
            let listing = String::from_utf8_lossy(&output.stdout);
            let entries: Vec<_> = listing.lines().filter_map(|line| line.strip_prefix('f')).collect();
            json!({"pid": pid, "lsof_entries": entries.len(), "fds": entries.iter().filter(|fd| fd.starts_with(|c: char| c.is_ascii_digit())).count()})
        }).collect();
        json!({"version": self.version, "root": self.core.root, "socket": self.core.socket(), "core": self.core.core_pid(), "spawns": children, "children": child_fds, "generation": self.host.observation_generation()})
    }
}

#[tokio::test(flavor = "current_thread")]
#[ignore = "explicit two-hour native soak; requires two verified isolated hc binaries"]
async fn two_hour_real_hc_connections_survive_owned_core_restart() {
    let pinned = PathBuf::from(std::env::var_os("FLEET_SOAK_HC_PINNED").expect("pinned hc"));
    let installed =
        PathBuf::from(std::env::var_os("FLEET_SOAK_HC_INSTALLED").expect("installed hc"));
    let log_path = PathBuf::from(std::env::var_os("FLEET_SOAK_LOG").expect("raw log path"));
    let mut log = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&log_path)
        .unwrap();
    let mut pinned = Soak::start(pinned);
    let mut installed = Soak::start(installed);
    assert_eq!(pinned.version, "hc 0.1.17");
    let started = Instant::now();
    let at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();
    writeln!(log, "{}", json!({"event": "start", "unix": at, "pinned": pinned.sample(), "installed": installed.sample()})).unwrap();
    log.flush().unwrap();
    for _ in 0..20 {
        pinned.reads().await;
        installed.reads().await;
    }
    assert_eq!(pids(&pinned.spawns).len(), 1, "20 batches use one child");
    assert_eq!(pids(&installed.spawns).len(), 1);
    assert_eq!(
        pinned.host.observation_generation(),
        0,
        "first batch stays valid"
    );
    let connected_fds = fds();
    let mut restarted = false;
    let mut samples = 0usize;
    while started.elapsed() < Duration::from_secs(7200) {
        if !restarted && started.elapsed() >= Duration::from_secs(120) {
            for rig in [&mut pinned, &mut installed] {
                let old_core = rig.core.core_pid().unwrap();
                rig.core.restart_owned();
                assert!(!alive(old_core as i32));
                tokio::time::sleep(Duration::from_millis(200)).await;
                // EOF may already have been observed; no request is replayed.
                let _ = rig.host.server_running().await;
                rig.reads().await;
                assert_eq!(pids(&rig.spawns).len(), 2);
                assert!(!alive(pids(&rig.spawns)[0]));
                assert!(rig.host.observation_generation() > 0);
            }
            restarted = true;
            writeln!(log, "{}", json!({"event": "restarted", "elapsed_s": started.elapsed().as_secs_f64(), "pinned": pinned.sample(), "installed": installed.sample()})).unwrap();
            log.flush().unwrap();
        }
        pinned.reads().await;
        installed.reads().await;
        assert_eq!(pids(&pinned.spawns).len(), if restarted { 2 } else { 1 });
        assert_eq!(pids(&installed.spawns).len(), if restarted { 2 } else { 1 });
        assert!(fds() <= connected_fds, "descriptor growth during soak");
        if samples.is_multiple_of(15) {
            writeln!(log, "{}", json!({"event": "sample", "elapsed_s": started.elapsed().as_secs_f64(), "parent_fds": fds(), "pinned": pinned.sample(), "installed": installed.sample()})).unwrap();
            log.flush().unwrap();
        }
        samples += 1;
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
    assert!(restarted);
    pinned.host.shutdown().await;
    installed.host.shutdown().await;
    assert!(fds() + 6 <= connected_fds);
    for rig in [&mut pinned, &mut installed] {
        for pid in pids(&rig.spawns) {
            assert!(!alive(pid), "unreaped connect child {pid}");
        }
        let core = rig.core.core_pid().unwrap();
        rig.core.stop();
        assert!(!alive(core as i32));
    }
    writeln!(log, "{}", json!({"event": "complete", "unix": SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs(), "elapsed_s": started.elapsed().as_secs_f64(), "samples": samples, "parent_fds": fds(), "connected_fds": connected_fds, "pinned": pinned.sample(), "installed": installed.sample()})).unwrap();
    log.flush().unwrap();
}
