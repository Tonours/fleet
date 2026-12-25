//! Socket error classification through the public client API.

#[path = "common/again.rs"]
mod again;

use fleet::client::{DEFAULT_TIMEOUT_MS, request};
use serde_json::json;
use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixListener;
use std::time::Duration;

#[test]
fn only_absent_or_refused_sockets_are_unreachable() {
    let dir = tempfile::tempdir().expect("tempdir");
    let absent = dir.path().join("absent.sock");
    assert!(
        request(&absent, &json!({}), DEFAULT_TIMEOUT_MS)
            .expect_err("absent")
            .is_unreachable()
    );
    let refused = dir.path().join("refused.sock");
    drop(UnixListener::bind(&refused).expect("bind"));
    assert!(
        request(&refused, &json!({}), DEFAULT_TIMEOUT_MS)
            .expect_err("refused")
            .is_unreachable()
    );

    let file = dir.path().join("file");
    std::fs::write(&file, "not a directory").expect("write");
    let error = request(&file, &json!({}), DEFAULT_TIMEOUT_MS).expect_err("not a socket");
    assert!(
        !error.is_unreachable(),
        "regular file is an error: {error:?}"
    );
    let error = request(&file.join("socket"), &json!({}), DEFAULT_TIMEOUT_MS).expect_err("ENOTDIR");
    assert!(!error.is_unreachable(), "wrong file is an error: {error:?}");
}

#[test]
fn permission_denied_does_not_mean_down() {
    let dir = tempfile::tempdir().expect("tempdir");
    let denied = dir.path().join("denied");
    std::fs::create_dir(&denied).expect("mkdir");
    let path = denied.join("daemon.sock");
    let _listener = UnixListener::bind(&path).expect("bind");
    std::fs::set_permissions(&denied, std::fs::Permissions::from_mode(0o000)).expect("deny");
    let result = request(&path, &json!({}), 10);
    std::fs::set_permissions(&denied, std::fs::Permissions::from_mode(0o700)).expect("restore");
    let error = result.expect_err("permission denied");
    assert!(
        error.to_string().contains("EACCES"),
        "requires an unprivileged runner: {error}"
    );
    assert!(!error.is_unreachable(), "permission failure: {error:?}");
}

#[test]
fn socket_timeout_is_typed_and_keeps_its_text() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("mute.sock");
    let listener = UnixListener::bind(&path).expect("bind");
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("accept");
        let mut chunk = [0; 64];
        assert!(stream.read(&mut chunk).expect("request") > 0);
        std::thread::sleep(Duration::from_millis(150));
    });
    let error = request(&path, &json!({}), 20).expect_err("timeout");
    server.join().expect("server");
    assert_eq!(error.to_string(), "no answer within 20 ms");
    assert!(!error.is_unreachable());
    assert!(format!("{error:?}").starts_with("Timeout("), "{error:?}");
}

#[test]
fn protocol_errors_and_valid_replies_remain_distinct() {
    for (response, valid) in [("{broken\n", false), ("{\"ok\":true}\n", true), ("", false)] {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("reply.sock");
        let listener = UnixListener::bind(&path).expect("bind");
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            let mut chunk = [0; 64];
            assert!(stream.read(&mut chunk).expect("request") > 0);
            stream.write_all(response.as_bytes()).expect("reply");
        });
        let result = request(&path, &json!({}), 1000);
        server.join().expect("server");
        if valid {
            assert_eq!(result.expect("reply"), json!({"ok":true}));
        } else {
            let error = result.expect_err("protocol error");
            assert!(!error.is_unreachable());
            assert!(format!("{error:?}").starts_with("Failed("), "{error:?}");
        }
    }
}

#[test]
fn resource_exhaustion_does_not_mean_down() {
    const CHILD: &str = "FLEET_CLIENT_TEST_FDS";
    if std::env::var_os(CHILD).is_none() {
        let output = std::process::Command::new("/bin/sh")
            .args([
                "-c",
                "ulimit -n 64; exec \"$@\" --nocapture",
                "fleet-client-test",
            ])
            .arg(std::env::current_exe().expect("test binary"))
            .args(again::only(
                module_path!(),
                "resource_exhaustion_does_not_mean_down",
            ))
            .env(CHILD, "1")
            .output()
            .expect("isolated low-fd test");
        assert!(
            output.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    }
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("daemon.sock");
    let _listener = UnixListener::bind(&path).expect("bind");
    let mut files = Vec::new();
    while let Ok(file) = std::fs::File::open("/dev/null") {
        files.push(file);
    }
    let result = request(&path, &json!({}), 50);
    drop(files);
    let error = result.expect_err("EMFILE");
    assert!(!error.is_unreachable(), "resource failure: {error:?}");
    assert!(format!("{error:?}").starts_with("Failed("), "{error:?}");
}

#[test]
fn multi_chunk_replies_parse_only_up_to_the_first_newline() {
    let payload = "x".repeat(64 * 1024);
    let reply = format!("{{\"ok\":true,\"data\":\"{payload}\"}}\n{{\"ignored\":true}}\n");
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("large.sock");
    let listener = UnixListener::bind(&path).expect("bind");
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("accept");
        let mut chunk = [0; 64];
        assert!(stream.read(&mut chunk).expect("request") > 0);
        // Send across multiple writes so the client loops past several 8 KiB reads.
        for part in reply.as_bytes().chunks(4096) {
            stream.write_all(part).expect("reply chunk");
        }
    });
    let result = request(&path, &json!({}), 2000).expect("multi-chunk reply");
    server.join().expect("server");
    assert_eq!(result["ok"], json!(true));
    assert_eq!(result["data"].as_str().map(str::len), Some(64 * 1024));
}
