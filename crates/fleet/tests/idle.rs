//! Port of `test/idle.test.ts`.

mod common;
#[path = "common/platform.rs"]
mod platform;

use common::temp_dir;
use fleet::host::idle::{IdleCommand, create_idle_reader, local_idle, parse_hid_idle};
use std::cell::RefCell;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::rc::Rc;
use std::time::Instant;

fn cmd(parts: &[&str]) -> IdleCommand {
    parts.iter().map(|part| (*part).to_string()).collect()
}

fn idle_of(ms: u64) -> IdleCommand {
    cmd(&[
        "/bin/echo",
        &format!("\"HIDIdleTime\" = {}", ms * 1_000_000),
    ])
}

const FAIL_TEXT: &str = "/usr/bin/false failed: Command failed: /usr/bin/false\n";

type Lines = Rc<RefCell<Vec<String>>>;

type Logger = (Lines, Rc<dyn Fn(&str)>);

fn logger() -> Logger {
    let lines: Lines = Rc::default();
    let sink = Rc::clone(&lines);
    (
        lines,
        Rc::new(move |line: &str| sink.borrow_mut().push(line.to_string())),
    )
}

fn block_on<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime")
        .block_on(future)
}

// it: reads the first HIDIdleTime in milliseconds
#[test]
fn reads_the_first_hid_idle_time_in_milliseconds() {
    assert_eq!(
        parse_hid_idle("  | |   \"HIDIdleTime\" = 87449287574625\n  | |   \"HIDIdleTime\" = 1\n"),
        Ok(87_449_287)
    );
}

// it: throws without a HIDIdleTime
#[test]
fn throws_without_a_hid_idle_time() {
    assert_eq!(
        parse_hid_idle("\"HIDIdleTimeX\" = 3\n\"Other\" = 4"),
        Err("no HIDIdleTime in the ioreg output".to_string())
    );
}

// it: reads the idle time of this Mac with the default ioreg command
#[test]
fn reads_the_idle_time_of_this_mac_with_the_default_ioreg_command() {
    assert_eq!(
        local_idle(),
        cmd(&["/usr/sbin/ioreg", "-c", "IOHIDSystem", "-d", "4"])
    );
    let (_, log) = logger();
    let idle = block_on(create_idle_reader(vec![local_idle()], log, 5000).read()).expect("idle");
    assert!(idle >= 0);
}

// it: keeps the smallest idle time of the readable sources
#[test]
fn keeps_the_smallest_idle_time_of_the_readable_sources() {
    let (lines, log) = logger();
    let read = create_idle_reader(
        vec![idle_of(90_000), idle_of(2_000), idle_of(40_000)],
        log,
        5000,
    );
    assert_eq!(block_on(read.read()), Ok(2_000));
    assert!(lines.borrow().is_empty());
}

// it: rejects with a single source's error unchanged
#[test]
fn rejects_with_a_single_sources_error_unchanged() {
    let (_, log) = logger();
    assert_eq!(
        block_on(create_idle_reader(vec![cmd(&["/usr/bin/false"])], Rc::clone(&log), 5000).read()),
        Err(FAIL_TEXT.to_string())
    );
    assert_eq!(
        block_on(create_idle_reader(vec![cmd(&["/bin/echo", "nothing"])], log, 5000).read()),
        Err("no HIDIdleTime in the ioreg output".to_string())
    );
}

// it: rejects with every error in command order when no source is readable, and logs none
#[test]
fn rejects_with_every_error_in_command_order_and_logs_none() {
    let (lines, log) = logger();
    let read = create_idle_reader(
        vec![cmd(&["/usr/bin/false"]), cmd(&["/bin/echo", "nothing"])],
        log,
        5000,
    );
    assert_eq!(
        block_on(read.read()),
        Err(format!("{FAIL_TEXT}; no HIDIdleTime in the ioreg output"))
    );
    assert!(lines.borrow().is_empty());
}

// it: logs a source that fails beside a readable one once in a row, again after a read or another error
#[test]
fn logs_a_failing_source_once_in_a_row_again_after_a_read_or_another_error() {
    let dir = temp_dir();
    let mode = dir.path().join("mode");
    let source = dir.path().join("source");
    fs::write(
        &source,
        format!(
            "#!/bin/sh\ncase \"$(cat '{}')\" in\n  read) echo '\"HIDIdleTime\" = 9000000000' ;;\n  none) echo nothing ;;\n  *) exit 1 ;;\nesac\n",
            mode.display()
        ),
    )
    .expect("write source");
    fs::set_permissions(&source, fs::Permissions::from_mode(0o755)).expect("chmod");
    let source_text = source.display().to_string();
    let failed = format!("{source_text} failed: Command failed: {source_text}\n");
    let (lines, log) = logger();
    let read = create_idle_reader(vec![idle_of(7_000), cmd(&[&source_text])], log, 5000);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime");
    runtime.block_on(async {
        fs::write(&mode, "fail").expect("mode");
        assert_eq!(read.read().await, Ok(7_000));
        assert_eq!(read.read().await, Ok(7_000));
        assert_eq!(
            *lines.borrow(),
            vec![format!("host idle: host.idle.1 unreadable: {failed}")]
        );

        fs::write(&mode, "none").expect("mode");
        assert_eq!(read.read().await, Ok(7_000));
        assert_eq!(
            lines.borrow()[1],
            "host idle: host.idle.1 unreadable: no HIDIdleTime in the ioreg output"
        );

        fs::write(&mode, "read").expect("mode");
        assert_eq!(read.read().await, Ok(7_000));
        fs::write(&mode, "fail").expect("mode");
        assert_eq!(read.read().await, Ok(7_000));
        assert_eq!(lines.borrow().len(), 3);
        assert_eq!(
            lines.borrow()[2],
            format!("host idle: host.idle.1 unreadable: {failed}")
        );
    });
}

// it: cuts a source that hangs at its timeout and keeps the others
#[test]
fn cuts_a_source_that_hangs_at_its_timeout_and_keeps_the_others() {
    let (lines, log) = logger();
    let read = create_idle_reader(vec![cmd(&["/bin/sleep", "10"]), idle_of(3_000)], log, 1000);
    let started = Instant::now();
    assert_eq!(block_on(read.read()), Ok(3_000));
    assert!(started.elapsed().as_millis() < 5_000);
    assert_eq!(
        *lines.borrow(),
        vec!["host idle: host.idle.0 unreadable: /bin/sleep timed out after 1000 ms".to_string()]
    );
}
