//! P8: the dialogue of an agent, which the desktop app reads every 2 s while it is open.

use crate::board::seeded;
use crate::common::support::run;
use crate::doubles::GitHub;
use crate::starts::{options, request};
use crate::threads::repos;
use crate::{Bench, elapsed_ms, report};
use fleet::daemon::daemon::start_daemon;
use fleet::time::{iso_string, now_ms};
use serde_json::{Value, json};
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::Barrier;
use std::time::{Duration, Instant};

const READS: usize = 30;
const MOST: usize = 5;
const CALL_MS: u64 = 60_000;
const MB: usize = 1_000_000;

/// CPU time spent by this whole process, or by this thread alone.
fn cpu_ms(clock: libc::clockid_t) -> f64 {
    let mut at = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `at` is a valid timespec for the length of the call.
    unsafe { libc::clock_gettime(clock, &raw mut at) };
    at.tv_sec as f64 * 1e3 + at.tv_nsec as f64 / 1e6
}

fn place(index: usize) -> String {
    format!("/srv/threads/p1/t{}", 110 + index)
}

fn line(index: usize, role: &str, content: Value) -> String {
    let row = json!({"type": role, "cwd": place(index), "timestamp": iso_string(now_ms()),
        "message": {"role": role, "content": content}});
    format!("{row}\n")
}

fn said(index: usize, text: &str) -> String {
    let text = format!("{text}. {}", "word ".repeat(70));
    line(index, "assistant", json!([{"type": "text", "text": text}]))
}

/// Writes at least `bytes` of work: a tenth is said, the rest is what tools printed.
fn work(out: &mut impl Write, index: usize, bytes: usize) {
    let mut written = 0;
    while written < bytes {
        let printed = json!([{"type": "tool_result", "content": "line of output\n".repeat(250)}]);
        let turn = said(index, "Step") + &line(index, "user", printed);
        out.write_all(turn.as_bytes()).expect("write the work");
        written += turn.len();
    }
}

fn transcript(index: usize, size: usize) -> PathBuf {
    let folder = PathBuf::from(std::env::var("HOME").expect("a home"))
        .join(".claude/projects")
        .join(place(index).replace('/', "-"));
    std::fs::create_dir_all(&folder).expect("make the folder");
    let file = folder.join("session.jsonl");
    let mut out = BufWriter::new(File::create(&file).expect("create the transcript"));
    let id = 110 + index;
    let opening = format!(
        "You are thread t{id} of project p1 (topic-{id}), working in {}.",
        place(index)
    );
    out.write_all(line(index, "user", json!(opening)).as_bytes())
        .expect("write the opening");
    work(&mut out, index, size);
    file
}

fn body(snapshot: &Value, index: usize) -> Value {
    let id = format!("t{}", 110 + index);
    let missions = snapshot["desktop"]["missions"]
        .as_array()
        .expect("missions");
    let member = missions
        .iter()
        .flat_map(|mission| mission["members"].as_array().into_iter().flatten())
        .find(|member| member["id"] == id.as_str())
        .expect("the thread");
    json!({"method": "desktop-agent-stream", "params": {
        "epoch": snapshot["desktop"]["feed"]["cursor"]["epoch"],
        "target": {"thread": id, "generation": member["generation"], "root": member["privateRoot"]},
    }})
}

/// Reads every dialogue at the same moment, `READS` times. With `grow`, each
/// gains that many bytes of work and one last line before a read, and that line
/// must be in the answer.
fn measure_reads(
    socket: &Path,
    name: &str,
    bodies: &[Value],
    files: &[PathBuf],
    grow: Option<usize>,
) {
    let gate = Barrier::new(bodies.len() + 1);
    let (mut times, mut used) = (Vec::new(), Vec::new());
    std::thread::scope(|scope| {
        let clients: Vec<_> = bodies
            .iter()
            .zip(files)
            .enumerate()
            .map(|(index, (body, file))| {
                let gate = &gate;
                scope.spawn(move || {
                    let mut out = File::options().append(true).open(file).expect("append");
                    let (mut times, mut spent, mut fresh) = (Vec::new(), Vec::new(), true);
                    for read in 0..=READS {
                        let last = format!("Read {read}");
                        if let Some(bytes) = grow {
                            work(&mut out, index, bytes);
                            std::thread::sleep(Duration::from_millis(2));
                            out.write_all(said(index, &last).as_bytes())
                                .expect("write a line");
                        }
                        gate.wait();
                        let (started, before) =
                            (Instant::now(), cpu_ms(libc::CLOCK_THREAD_CPUTIME_ID));
                        let reply =
                            fleet::client::request(socket, body, CALL_MS).unwrap_or_default();
                        times.push(elapsed_ms(started) * 1e3);
                        spent.push(cpu_ms(libc::CLOCK_THREAD_CPUTIME_ID) - before);
                        gate.wait();
                        let last = format!("{last}.");
                        let shown = reply["result"]["lines"].as_array().and_then(|l| l.last());
                        let text = shown.and_then(|line| line["text"].as_str());
                        fresh &= reply["result"]["matched"] == true
                            && text.is_some_and(|t| grow.is_none() || t.starts_with(&last));
                    }
                    (times, spent, fresh)
                })
            })
            .collect();
        for _ in 0..=READS {
            gate.wait();
            let before = cpu_ms(libc::CLOCK_PROCESS_CPUTIME_ID);
            gate.wait();
            used.push(cpu_ms(libc::CLOCK_PROCESS_CPUTIME_ID) - before);
        }
        for client in clients {
            let (measured, spent, fresh) = client.join().expect("read the dialogue");
            assert!(fresh, "{name}: a stale dialogue");
            times.extend(measured.into_iter().skip(1));
            for (used, spent) in used.iter_mut().zip(spent) {
                *used -= spent;
            }
        }
    });
    let used = used.into_iter().skip(1).map(|ms| ms.max(0.0) * 1e3);
    report(name, "us", times);
    report(&format!("{name}: CPU of the daemon"), "us", used.collect());
}

fn resident_mb() -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = status.lines().find_map(|l| l.strip_prefix("RssAnon:"))?;
    Some(line.split_whitespace().next()?.parse::<u64>().ok()? / 1024)
}

pub fn measure(bench: &Bench) {
    let _server = bench.serve_terminals();
    GitHub::new(&bench.bin()).save();
    let repos = repos();
    let (setup, raw) = seeded(bench, Path::new(&repos.clone));
    raw.execute_batch("UPDATE sessions SET harness = 'claude'")
        .expect("name the harness");
    run(async {
        let daemon = start_daemon(options(bench, &setup))
            .await
            .expect("start Fleet");
        let socket = daemon.socket_path.clone();
        let snapshot = request(&socket, json!({"method": "desktop-snapshot"})).await;
        let bodies: Vec<Value> = (0..MOST).map(|index| body(&snapshot, index)).collect();
        tokio::task::spawn_blocking(move || {
            for size in [1, 10, 43] {
                for (growth, grow) in [
                    ("idle", None),
                    ("a line added", Some(0)),
                    ("1 MB added", Some(MB)),
                ] {
                    for open in [1, MOST] {
                        let files: Vec<_> = (0..open).map(|i| transcript(i, size * MB)).collect();
                        let name = format!("P8 {size} MB, {growth}, open: {open}");
                        measure_reads(&socket, &name, &bodies[..open], &files, grow);
                    }
                }
            }
            if let Some(resident) = resident_mb() {
                println!("\nP8: {resident} MB resident at the end");
            }
        })
        .await
        .expect("measure");
        daemon.stop().await.expect("stop Fleet");
    });
}
