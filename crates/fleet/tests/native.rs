//! Port of `test/native.test.ts`.

mod common;
#[path = "common/platform.rs"]
mod platform;

use common::temp_dir;
use fleet::peer::native::{
    ProcessTable, access_x_ok, detach_session, is_unread, load_native, peer_pid, process_info,
    process_name, process_started_at_ms,
};
use platform::{TrackedChild, node_path, wait_for_sync};
use std::fs::File;
use std::os::fd::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

// it: reads the peer pid of a connecting child and its process info
#[test]
fn reads_the_peer_pid_of_a_connecting_child_and_its_process_info() {
    let dir = temp_dir();
    let socket_path = dir.path().join("n.sock");
    let listener = UnixListener::bind(&socket_path).expect("bind");
    let mut command = Command::new(node_path());
    command
        .args([
            "-e",
            r#"require("node:net").connect(process.argv[1]).on("close", () => setTimeout(() => {}, 5000)).on("error", () => {})"#,
        ])
        .arg(&socket_path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    detach_session(&mut command);
    let child = TrackedChild(command.spawn().expect("spawn"));
    let pid = child.0.id() as i32;
    let (stream, _) = listener.accept().expect("accept");
    assert_eq!(peer_pid(stream.as_raw_fd()), Ok(pid));
    let info = process_info(pid).expect("process info");
    assert_eq!(info.ppid, std::process::id() as i32);
    assert_eq!(info.pgid, pid);
    assert_eq!(info.sid, pid);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_millis() as f64;
    assert!(info.started_at_ms <= now);
    let pids = load_native().list_pids().expect("list pids");
    assert!(pids.contains(&(std::process::id() as i32)));
    assert!(pids.contains(&pid));
}

// it: returns null for a dead or invalid pid, reads root-owned launchd, and throws on bad input
// (the TypeError cases are Rust types; the rest is ported)
#[test]
fn returns_none_for_a_dead_or_invalid_pid_reads_launchd_and_errors_on_bad_descriptors() {
    let mut done = Command::new(node_path())
        .args(["-e", ""])
        .spawn()
        .expect("spawn");
    let pid = done.id() as i32;
    done.wait().expect("wait");
    assert!(pid > 1);
    assert_eq!(process_info(pid), None);
    assert_eq!(process_info(0), None);
    assert_eq!(process_info(-5), None);
    let launchd = process_info(1).expect("launchd");
    assert_eq!((launchd.ppid, launchd.pgid, launchd.sid), (0, 1, 1));
    let tmp = temp_dir();
    let file = File::create(tmp.path().join("plain")).expect("create");
    let error = peer_pid(file.as_raw_fd()).expect_err("not a socket");
    assert!(
        error.0.contains(if cfg!(target_os = "linux") {
            "SO_PEERCRED failed: Socket operation on non-socket"
        } else {
            "LOCAL_PEERPID failed: Socket operation on non-socket"
        }),
        "{error}"
    );
    let error = peer_pid(9999).expect_err("bad descriptor");
    assert!(error.0.contains("Bad file descriptor"), "{error}");
}

#[test]
fn an_owned_unreaped_child_retains_its_birth_without_becoming_a_live_survivor() {
    let mut command = Command::new("/bin/sh");
    command.args(["-c", "exit 1"]);
    detach_session(&mut command);
    let mut child = command.spawn().expect("child");
    let pid = child.id() as i32;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    let birth = loop {
        let birth = process_started_at_ms(pid).expect("unreaped identity");
        if process_info(pid).is_none() {
            break birth;
        }
        assert!(std::time::Instant::now() < deadline, "child did not exit");
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    assert!(birth > 0.0);
    assert_eq!(process_started_at_ms(pid), Some(birth));
    assert_eq!(child.wait().expect("reap").code(), Some(1));
    assert_eq!(process_started_at_ms(pid), None);
    assert_eq!(process_started_at_ms(0), None);
}

/// Linux lets the parent go on just before it names the child.
#[test]
fn a_process_has_the_name_of_the_file_it_runs() {
    let mut sleep = TrackedChild(Command::new("/bin/sleep").arg("30").spawn().expect("spawn"));
    let pid = sleep.0.id() as i32;
    wait_for_sync(|| process_name(pid).as_deref() == Some("sleep"), 5000);
    sleep.0.kill().expect("kill");
    sleep.0.wait().expect("wait");
    assert_eq!(process_name(pid), None);
}

/// Another test may start a program meanwhile, which holds the readers until its own exec.
#[test]
fn a_pipe_and_a_socket_are_unread_once_their_reader_left() {
    let (pipe_reader, pipe) = std::io::pipe().expect("pipe");
    let (socket_reader, socket) = UnixStream::pair().expect("socket");
    let are_unread = || [pipe.as_raw_fd(), socket.as_raw_fd()].map(is_unread);
    assert_eq!(are_unread(), [false; 2]);
    drop((pipe_reader, socket_reader));
    wait_for_sync(|| are_unread() == [true; 2], 5000);
}

// it: names the missing piece when the build cannot run
// not ported: the C addon build script is removed with the addon

// it: refuses to load a missing module with a message naming pnpm install
// not ported: there is no module to load; `load_native` cannot fail

// No TS counterpart: `access_x_ok` replaces the TS `accessSync(X_OK)` calls.
#[test]
fn access_x_ok_checks_the_effective_user_execute_bit() {
    let dir = temp_dir();
    let tool = common::fake_binary(dir.path(), "tool");
    assert!(access_x_ok(&tool));
    assert!(!access_x_ok(dir.path().join("missing")));
    let plain = dir.path().join("plain");
    std::fs::write(&plain, "x").expect("write");
    assert!(!access_x_ok(&plain));
}

// No TS counterpart: `rss_bytes` is `process.memoryUsage().rss`, the
// current resident size (it grows with a touched block).
#[test]
fn rss_bytes_is_the_current_resident_size() {
    let before = fleet::peer::native::rss_bytes();
    assert!(before > 1 << 20, "{before}");
    let block = vec![1u8; 256 << 20];
    assert!(block.iter().all(|byte| *byte == 1));
    let during = fleet::peer::native::rss_bytes();
    assert!(during > before + (128 << 20), "{before} {during}");
    drop(block);
}
