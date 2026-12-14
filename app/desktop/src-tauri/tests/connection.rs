use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::process::{Command, Stdio};
use std::time::Duration;

fn hello() -> Value {
    json!({"protocol":1,"methods":{"status":"public","board":"any"}})
}

fn board() -> Value {
    serde_json::from_str(include_str!("../../tests/board.json")).unwrap()
}

fn reply(method: &str, value: Value) -> String {
    format!("{}\n", json!({"id": method, "ok": true, "result": value}))
}

// Test the actual socket framing and the executable's method set. A client
// that issues even one unexpected request after a refusal fails this check.
fn probe(replies: &[String], override_socket: bool) -> (bool, String) {
    probe_with_scans(replies, override_socket, Duration::ZERO)
}

fn probe_with_scans(replies: &[String], override_socket: bool, scan: Duration) -> (bool, String) {
    let dir = tempfile::Builder::new().tempdir_in("/tmp").unwrap();
    let socket = dir.path().join("fleet.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_probe"));
    command
        .env_clear()
        .arg("local")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if override_socket {
        command
            .env("FLEET_SOCKET", &socket)
            .env("FLEET_DATA_DIR", dir.path().join("unused"));
    } else {
        command
            .env("FLEET_SOCKET", "")
            .env("FLEET_DATA_DIR", dir.path());
    }
    let child = command.spawn().unwrap();
    listener.set_nonblocking(true).unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    let stream = loop {
        if let Ok((stream, _)) = listener.accept() {
            break stream;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "probe never connected"
        );
        std::thread::sleep(Duration::from_millis(5));
    };
    stream.set_nonblocking(false).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut conn = BufReader::new(stream);
    let mut line = String::new();
    let last = if replies
        .first()
        .is_some_and(|line| line.contains("desktop-snapshot"))
    {
        "desktop-snapshot"
    } else {
        "board"
    };
    for (response, method) in replies.iter().zip(["hello", "status", last]) {
        line.clear();
        conn.read_line(&mut line).unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&line).unwrap(),
            if method == "desktop-snapshot" {
                json!({"id":method,"method":method,"params":{"cursor":null,"threads":[]}})
            } else {
                json!({"id":method,"method":method})
            }
        );
        if matches!(method, "hello" | "board") {
            std::thread::sleep(scan);
        }
        let _ = conn.get_mut().write_all(response.as_bytes());
    }
    // A final refusal may have closed the peer before this half-close on macOS.
    if let Err(error) = conn.get_mut().shutdown(std::net::Shutdown::Write) {
        assert_eq!(error.kind(), std::io::ErrorKind::NotConnected);
    }
    assert_eq!(conn.read_line(&mut String::new()).unwrap(), 0);
    let output = child.wait_with_output().unwrap();
    let text = if output.status.success() {
        output.stdout
    } else {
        output.stderr
    };
    (
        output.status.success(),
        String::from_utf8(text).unwrap().trim().to_owned(),
    )
}

fn valid() -> Vec<String> {
    vec![
        reply("hello", hello()),
        reply("status", json!({"pid":42,"paused":false})),
        reply("board", board()),
    ]
}

#[test]
fn reads_a_single_board_with_either_path_and_only_emits_counts() {
    for explicit in [false, true] {
        let (ok, text) = probe(&valid(), explicit);
        assert!(ok);
        assert!(
            text.contains(
                "threads=3 questions=1 sources=1 own_prs=Some(3) review_requests=Some(1)"
            )
        );
        assert!(!text.contains("Sans droit"));
    }
}

#[test]
fn refuses_legacy_or_incomplete_capabilities_before_reading_the_board() {
    for hello in [
        reply(
            "hello",
            json!({"protocol":2,"methods":{"status":"public","board":"any"}}),
        ),
        reply("hello", json!({"protocol":1,"methods":{"status":"public"}})),
        "{\"ok\":false,\"error\":\"unknown method: hello\"}\n".to_owned(),
    ] {
        assert_eq!(probe(&[hello], true), (false, "Incompatible".into()));
    }
}

#[test]
fn a_refusal_is_final_at_every_stage() {
    for index in 0..3 {
        let mut responses = valid();
        for code in ["refused", "forbidden"] {
            responses[index] = format!(
                "{}\n",
                json!({"ok":false,"code":code,"error":"private detail"})
            );
            assert_eq!(probe(&responses[..=index], true), (false, "Refused".into()));
        }
    }
}

#[test]
fn a_partial_or_wrong_reply_is_never_an_empty_success() {
    let mut different = board();
    different["daemon"]["pid"] = json!(77);
    for bad in [
        "not-json\n".into(),
        reply("board", board()).trim_end().to_owned(),
        reply("status", board()),
        reply("board", different),
        reply("board", json!({"daemon":{"pid":42}})),
    ] {
        let mut responses = valid();
        responses[2] = bad;
        assert_eq!(probe(&responses, true), (false, "Invalid".into()));
    }
}

#[test]
fn stopped_daemon_and_malformed_status() {
    assert_eq!(probe(&[String::new()], false), (false, "Offline".into()));
    assert_eq!(
        probe(
            &[reply("hello", hello()), reply("status", json!({"pid":42}))],
            false
        ),
        (false, "Invalid".into())
    );
}

#[test]
fn silent_daemon_cannot_keep_the_client_busy() {
    let dir = tempfile::Builder::new().tempdir_in("/tmp").unwrap();
    let socket = dir.path().join("fleet.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    // The kernel accepts the connection but the application never responds.
    let output = Command::new(env!("CARGO_BIN_EXE_probe"))
        .env_clear()
        .env("FLEET_SOCKET", &socket)
        .arg("local")
        .output()
        .unwrap();
    drop(listener);
    assert!(!output.status.success());
    assert_eq!(String::from_utf8_lossy(&output.stderr).trim(), "Timeout");
}

#[test]
fn board_replies_can_exceed_the_request_limit_but_are_bounded() {
    let mut snapshot = board();
    snapshot["decided"] = json!(vec!["x".repeat(64000); 17]);
    let mut responses = valid();
    responses[2] = reply("board", snapshot);
    assert!(responses[2].len() > 1024 * 1024);
    assert!(probe(&responses, true).0);

    responses[2] = " ".repeat(16 * 1024 * 1024 + 1);
    assert_eq!(probe(&responses, true), (false, "TooLarge".into()));
}

#[test]
fn a_daemon_that_cannot_provide_a_board_is_still_connected() {
    for code in ["unavailable", "error"] {
        let mut responses = valid();
        responses[2] = format!(
            "{}\n",
            json!({"ok":false,"id":"board","code":code,"error":"private detail"})
        );
        assert_eq!(probe(&responses, true), (false, "Unavailable".into()));
    }
}

#[test]
fn two_normal_caller_scans_can_take_more_than_ten_seconds_together() {
    assert!(probe_with_scans(&valid(), true, Duration::from_millis(5300)).0);
}

#[test]
fn negotiated_desktop_failures_never_fall_back_to_the_board() {
    let mut messages = valid();
    let mut manifest = hello();
    for method in ["desktop-snapshot", "desktop-feed", "desktop-reviews"] {
        manifest["methods"][method] = json!("any");
    }
    messages[0] = reply("hello", manifest);
    let mut raw = board();
    raw["desktop"] = json!({"version":3});
    messages[2] = reply("desktop-snapshot", raw);
    assert_eq!(probe(&messages, true), (false, "Incompatible".into()));
    messages[2] = format!(
        "{}\n",
        json!({"id":"desktop-snapshot","ok":false,"code":"refused"})
    );
    assert_eq!(probe(&messages, true), (false, "Refused".into()));
}

#[test]
fn legacy_pr_groups_do_not_require_desktop_fields() {
    let mut legacy = board();
    legacy["prs"]["groups"] = json!([{"key":"checks","items":[{"repo":"x","number":42}]}]);
    let mut replies = valid();
    replies[2] = reply("board", legacy);
    assert!(probe(&replies, true).0);
}

#[test]
fn personal_files_expose_only_the_requested_excerpt() {
    use fleet_desktop::personal::{Request, View};
    let read = json!({"epoch":"one","repo":"example/project","number":42,"head":"a".repeat(40),
        "base":"b".repeat(40),"files":2});
    let request: Request = serde_json::from_value(read.clone()).unwrap();
    assert_eq!(serde_json::to_value(request).unwrap()["files"], 2);
    let mut invalid = read;
    invalid["publish"] = json!(true);
    assert!(serde_json::from_value::<Request>(invalid).is_err());
    let raw = json!({"state":"ok","files":[{"path":"file","status":"removed","partial":true,"other":"hidden"}]});
    let result: View = serde_json::from_value(raw).unwrap();
    let output = serde_json::to_value(result).unwrap();
    assert!(output["files"][0].get("other").is_none());
    assert_eq!(output["files"][0]["partial"], true);
}
