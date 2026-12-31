//! A double of herdr-core: terminals on real ptys, behind the JSON-lines
//! protocol of `hc connect`. Latencies come from production means and from
//! probes of hc 0.1.23; see docs/performance.md.

use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// hc types the text, waits, then presses enter.
const SEND_MS: u64 = 200;
/// hc holds a send until the terminal has printed nothing for this long.
const QUIET_MS: u64 = 1_000;
const QUIET_CAP_MS: u64 = 5_000;
const STATUS_MARK: &[u8] = b"\x1b]7501;state=";
const KEPT_OUTPUT: usize = 64 * 1024;

struct Terminal {
    address: String,
    name: String,
    cwd: String,
    labels: Map<String, Value>,
    pid: i32,
    created_ms: i64,
    status: Option<(String, i64)>,
    printed: Instant,
    output: Vec<u8>,
    live: bool,
    master: Arc<File>,
}

type Shared = Arc<Mutex<BTreeMap<String, Arc<Mutex<Terminal>>>>>;

fn wall_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as i64)
}

fn pause(ms: u64) {
    thread::sleep(Duration::from_millis(ms));
}

/// `hc --version`, `hc serve` and `hc connect`.
pub fn main(args: &[String]) -> i32 {
    let socket = std::env::var("HC_SOCKET").unwrap_or_default();
    match args.first().map(String::as_str) {
        Some("--version") => println!("hc 0.1.17"),
        Some("serve") => serve(&socket),
        Some("connect") => connect(&socket),
        _ => return 2,
    }
    0
}

fn connect(socket: &str) {
    let mut stream = UnixStream::connect(socket).expect("connect to the hc double");
    let replies = BufReader::new(stream.try_clone().expect("clone stream"));
    // Not `io::copy`: on Linux it splices, which locks the pipe while the
    // socket is idle and blocks the reader inside its non-blocking read.
    let reader = thread::spawn(move || {
        for line in replies.lines().map_while(Result::ok) {
            println!("{line}");
        }
    });
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        if writeln!(stream, "{line}").is_err() {
            break;
        }
    }
    let _ = stream.shutdown(std::net::Shutdown::Write);
    let _ = reader.join();
}

/// A killed bench cannot stop what it started, so each part watches the process
/// that started it. The terminals of the server hang up with it.
pub fn exit_with_parent() {
    let parent = std::env::var(crate::PARENT).expect("the process to follow");
    thread::spawn(move || {
        while std::os::unix::process::parent_id().to_string() == parent {
            pause(500);
        }
        std::process::exit(0);
    });
}

fn serve(socket: &str) {
    exit_with_parent();
    let shared = Shared::default();
    let listener = UnixListener::bind(socket).expect("bind the hc double");
    for stream in listener.incoming().flatten() {
        let shared = Arc::clone(&shared);
        thread::spawn(move || {
            let mut out = stream.try_clone().expect("clone stream");
            for line in BufReader::new(stream).lines() {
                let Ok(line) = line else { break };
                let request: Value = serde_json::from_str(&line).expect("a JSON request");
                let mut reply = json!({"jsonrpc": "2.0", "id": request["id"]});
                match answer(
                    &shared,
                    request["method"].as_str().unwrap_or(""),
                    &request["params"],
                ) {
                    Ok(result) => reply["result"] = result,
                    Err(kind) => {
                        reply["error"] =
                            json!({"code": -1, "message": kind, "data": {"kind": kind}});
                    }
                }
                if writeln!(out, "{reply}").is_err() {
                    break;
                }
            }
        });
    }
}

fn answer(shared: &Shared, method: &str, params: &Value) -> Result<Value, &'static str> {
    crate::wakes::lag();
    pause(match method {
        "terminal.run" => 80,
        "terminal.label" => 40,
        "terminal.list" => 19,
        "terminal.keys" => 30,
        "terminal.kill" => 100,
        "terminal.get" | "terminal.read" => 3,
        _ => 0,
    });
    if method == "server.status" {
        return Ok(json!({"version": "0.1.17"}));
    }
    if method == "terminal.run" {
        let terminal = run(params);
        let shown = shown(&terminal.lock().expect("terminal"));
        let address = shown["address"].as_str().expect("address").to_string();
        shared.lock().expect("terminals").insert(address, terminal);
        return Ok(shown);
    }
    if method == "terminal.list" {
        let all: Vec<_> = shared
            .lock()
            .expect("terminals")
            .values()
            .cloned()
            .collect();
        let wanted = params["labels"].as_object();
        let found: Vec<Value> = all
            .iter()
            .map(|terminal| terminal.lock().expect("terminal"))
            .filter(|terminal| {
                wanted.is_none_or(|wanted| {
                    wanted
                        .iter()
                        .all(|(key, value)| terminal.labels.get(key) == Some(value))
                })
            })
            .map(|terminal| shown(&terminal))
            .collect();
        return Ok(json!({ "terminals": found }));
    }
    let target = params["terminal"].as_str().unwrap_or("");
    let found = {
        let all = shared.lock().expect("terminals");
        all.get(target)
            .cloned()
            .or_else(|| {
                all.values()
                    .find(|terminal| terminal.lock().expect("terminal").name == target)
                    .cloned()
            })
            .ok_or("not_found")?
    };
    match method {
        "terminal.get" => {}
        "terminal.label" => {
            let mut terminal = found.lock().expect("terminal");
            for (key, value) in params["labels"].as_object().into_iter().flatten() {
                terminal.labels.insert(key.clone(), value.clone());
            }
        }
        "terminal.read" => {
            let terminal = found.lock().expect("terminal");
            return Ok(json!({"text": String::from_utf8_lossy(&terminal.output)}));
        }
        "terminal.send" => {
            if params["wait"] == true {
                return Err("the double does not wait for a turn");
            }
            hold(&found);
            type_in(&found, params["text"].as_str().unwrap_or(""))?;
        }
        "terminal.wait" => {
            let started = Instant::now();
            let limit = Duration::from_secs_f64(params["timeout"].as_f64().unwrap_or(180.));
            loop {
                let terminal = found.lock().expect("terminal");
                let status = terminal.status.as_ref().map(|(state, _)| state.clone());
                let ended = !terminal.live || status.as_deref().is_some_and(|at| at != "working");
                drop(terminal);
                if ended || started.elapsed() >= limit {
                    return Ok(json!({"ended": ended, "status": status}));
                }
                pause(1);
            }
        }
        "terminal.keys" => type_in(&found, "")?,
        "terminal.kill" => {
            let mut terminal = found.lock().expect("terminal");
            if terminal.live {
                // SAFETY: a live terminal has not been reaped, so the pid still
                // leads the group this double created.
                unsafe { libc::kill(-terminal.pid, libc::SIGKILL) };
                terminal.live = false;
            }
        }
        "terminal.rm" => {
            let address = found.lock().expect("terminal").address.clone();
            shared.lock().expect("terminals").remove(&address);
        }
        _ => return Err("unknown_method"),
    }
    Ok(shown(&found.lock().expect("terminal")))
}

fn hold(terminal: &Mutex<Terminal>) {
    let started = Instant::now();
    loop {
        let quiet = terminal.lock().expect("terminal").printed.elapsed();
        let waited = started.elapsed();
        let settled = quiet >= Duration::from_millis(QUIET_MS)
            || waited >= Duration::from_millis(QUIET_CAP_MS);
        if settled && waited >= Duration::from_millis(SEND_MS) {
            return;
        }
        pause(1);
    }
}

fn type_in(terminal: &Mutex<Terminal>, text: &str) -> Result<(), &'static str> {
    let master = Arc::clone(&terminal.lock().expect("terminal").master);
    (&*master)
        .write_all(format!("{text}\r").as_bytes())
        .map_err(|_| "terminal_ended")
}

fn run(params: &Value) -> Arc<Mutex<Terminal>> {
    let (mut master, mut slave) = (0, 0);
    // SAFETY: openpty only writes the two descriptors it is given.
    let opened = unsafe {
        libc::openpty(
            &mut master,
            &mut slave,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    assert_eq!(opened, 0, "openpty");
    // SAFETY: openpty just returned both descriptors and nothing else owns them.
    let (master, slave) = unsafe { (File::from_raw_fd(master), OwnedFd::from_raw_fd(slave)) };
    // SAFETY: plain flag change on an owned descriptor.
    unsafe { libc::fcntl(master.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) };
    let argv: Vec<String> = params["argv"].as_array().map_or_else(
        || vec![std::env::var("SHELL").expect("SHELL"), "-i".into()],
        |argv| {
            argv.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        },
    );
    let cwd = params["cwd"].as_str().unwrap_or("/").to_string();
    let mut command = Command::new(&argv[0]);
    command
        .args(&argv[1..])
        .current_dir(&cwd)
        .env("TERM", "xterm-256color")
        .envs(
            params["env"]
                .as_object()
                .into_iter()
                .flatten()
                .filter_map(|(key, value)| Some((key, value.as_str()?))),
        )
        .stdin(Stdio::from(slave.try_clone().expect("clone slave")))
        .stdout(Stdio::from(slave.try_clone().expect("clone slave")))
        .stderr(Stdio::from(slave));
    // SAFETY: setsid and ioctl are async-signal-safe.
    unsafe {
        command.pre_exec(|| {
            if libc::setsid() < 0 || libc::ioctl(0, libc::TIOCSCTTY as _, 0) < 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let mut child = command.spawn().expect("start the pane program");
    let pid = child.id() as i32;
    let master = Arc::new(master);
    let terminal = Arc::new(Mutex::new(Terminal {
        address: format!("{pid:08x}"),
        name: params["name"].as_str().unwrap_or("").to_string(),
        cwd,
        labels: params["labels"].as_object().cloned().unwrap_or_default(),
        pid,
        created_ms: wall_ms(),
        status: None,
        printed: Instant::now(),
        output: Vec::new(),
        live: true,
        master: Arc::clone(&master),
    }));
    let watched = Arc::clone(&terminal);
    thread::spawn(move || {
        let mut chunk = [0; 4096];
        while let Ok(read @ 1..) = (&*master).read(&mut chunk) {
            let mut terminal = watched.lock().expect("terminal");
            terminal.printed = Instant::now();
            terminal.output.extend_from_slice(&chunk[..read]);
            note_status(&mut terminal);
        }
        wait_without_reaping(pid);
        // Reaping frees the pid, so it shares the lock with `terminal.kill`.
        let mut terminal = watched.lock().expect("terminal");
        let _ = child.wait();
        terminal.live = false;
    });
    terminal
}

fn wait_without_reaping(pid: i32) {
    loop {
        // SAFETY: siginfo_t is plain data, and waitid only fills it.
        let ended = unsafe {
            let mut info: libc::siginfo_t = std::mem::zeroed();
            libc::waitid(
                libc::P_PID,
                pid as libc::id_t,
                &mut info,
                libc::WEXITED | libc::WNOWAIT,
            )
        };
        let interrupted = std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted;
        if ended == 0 || !interrupted {
            return;
        }
    }
}

/// The last complete `ESC ] 7501 ; state=<word> : ... ESC \` in the output.
fn note_status(terminal: &mut Terminal) {
    let found = terminal
        .output
        .windows(STATUS_MARK.len())
        .rposition(|window| window == STATUS_MARK);
    if let Some(at) = found {
        let rest = &terminal.output[at + STATUS_MARK.len()..];
        if let Some(end) = rest.iter().position(|byte| *byte == b'\x1b') {
            let word = rest[..end]
                .split(|byte| *byte == b':')
                .next()
                .unwrap_or(&[]);
            terminal.status = Some((String::from_utf8_lossy(word).into_owned(), wall_ms()));
            terminal.output.drain(..at + STATUS_MARK.len() + end);
        }
    }
    let extra = terminal.output.len().saturating_sub(KEPT_OUTPUT);
    terminal.output.drain(..extra);
}

#[cfg(target_os = "linux")]
fn process_name(pid: i32) -> String {
    let name = std::fs::read_to_string(format!("/proc/{pid}/comm")).unwrap_or_default();
    name.trim().to_string()
}

#[cfg(target_os = "macos")]
fn process_name(pid: i32) -> String {
    let mut name = [0_u8; 64];
    // SAFETY: proc_name writes at most the size it is given.
    let read = unsafe { libc::proc_name(pid, name.as_mut_ptr().cast(), name.len() as u32) };
    String::from_utf8_lossy(&name[..usize::try_from(read).unwrap_or(0)]).into_owned()
}

fn shown(terminal: &Terminal) -> Value {
    // SAFETY: reads the foreground group of an owned pty.
    let front = unsafe { libc::tcgetpgrp(terminal.master.as_raw_fd()) };
    let foreground =
        (terminal.live && front > 0).then(|| json!({"pid": front, "name": process_name(front)}));
    json!({
        "address": terminal.address,
        "name": terminal.name,
        "state": if terminal.live { "live" } else { "ended" },
        "pid": terminal.pid,
        "cwd": terminal.cwd,
        "labels": terminal.labels,
        "created_ms": terminal.created_ms,
        "foreground": foreground,
        "status": terminal.status.as_ref().map(|(state, _)| json!({"state": state})),
        "status_ms": terminal.status.as_ref().map(|(_, at)| at),
    })
}
