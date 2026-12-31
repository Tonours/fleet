//! Replayable timings of the owner's slowest paths: `cargo bench --bench speed -- p1 p2 p3 p4 p7 p8 p13 p14`.
//! docs/performance.md holds the method and the frozen reference.

mod board;
#[path = "../../tests/common/mod.rs"]
mod common;
mod dialogue;
mod doubles;
mod first_sweep;
mod gh_reads;
mod hc;
mod queue;
mod rests;
mod scans;
mod sends;
mod starts;
mod steers;
#[path = "../../tests/common/threads.rs"]
mod threads;
mod wakes;

use doubles::Heard;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const TRIALS: usize = 30;
const TIMINGS: [&str; 8] = ["p1", "p2", "p3", "p4", "p7", "p8", "p13", "p14"];
const INSIDE: &str = "FLEET_BENCH_ROOT";
/// Runs only by name.
const QUEUE: &str = "p12";
/// The process that started this one and must outlive it.
const PARENT: &str = "FLEET_BENCH_PARENT";

fn main() {
    doubles::dispatch();
    if wakes::asked() {
        return;
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (flags, chosen): (Vec<String>, Vec<String>) =
        args.into_iter().partition(|arg| arg.starts_with("--"));
    let timings = [&TIMINGS[..], &["p9", QUEUE, "p16"]].concat();
    if let Some(unknown) = chosen.iter().find(|arg| !timings.contains(&arg.as_str())) {
        eprintln!(
            "speed: no timing named {unknown}. Choose among: {}",
            timings.join(" ")
        );
        std::process::exit(2);
    }
    // `cargo test --all-targets` runs this binary too, without the flag of `cargo bench`.
    if chosen.is_empty() && !flags.iter().any(|flag| flag == "--bench") {
        println!("speed: nothing to test. Run `cargo bench --bench speed`");
        return;
    }
    let Some(root) = inside() else {
        std::process::exit(isolated(&chosen));
    };
    hc::exit_with_parent();
    let bench = Bench { root };
    println!("| Measure | n | p50 | p95 |\n| --- | --- | --- | --- |");
    let wanted = |name: &str| chosen.is_empty() || chosen.iter().any(|arg| arg == name);
    if chosen.iter().any(|arg| arg == QUEUE) {
        queue::measure(&bench);
    }
    if wanted("p7") {
        scans::measure();
    }
    if wanted("p1") {
        gh_reads::measure(&bench);
    }
    if wanted("p2") {
        starts::measure(&bench);
    }
    if wanted("p3") {
        sends::measure(&bench);
    }
    if wanted("p4") {
        board::measure(&bench);
    }
    if wanted("p9") {
        steers::measure(&bench);
    }
    if wanted("p16") {
        rests::measure(&bench);
    }
    if wanted("p8") {
        dialogue::measure(&bench);
    }
    if wanted("p13") {
        first_sweep::measure(&bench, true);
    }
    if wanted("p14") {
        first_sweep::measure(&bench, false);
    }
}

/// The folder of this run, when the bench already runs inside it. The variable
/// alone proves nothing, since a shell can carry it over from another run.
fn inside() -> Option<PathBuf> {
    let root = PathBuf::from(std::env::var_os(INSIDE)?);
    (std::env::var(PARENT).ok()? == std::os::unix::process::parent_id().to_string()).then_some(root)
}

/// Runs the bench again with an empty home, so it never reads the owner's
/// harness files nor reaches their terminal server.
fn isolated(chosen: &[String]) -> i32 {
    let root = common::temp_dir();
    let home = root.path().join("home");
    let bin = root.path().join("bin");
    let temporary = root.path().join("tmp");
    std::fs::create_dir(&home).expect("make the home");
    std::fs::create_dir(&temporary).expect("make the temporary folder");
    std::fs::create_dir(&bin).expect("make the bin");
    let shell = slow_shell(root.path());
    doubles::install(&bin);
    // A stop ends the run inside; this process then removes the folder.
    for signal in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP] {
        // SAFETY: the handler only stores a flag, and `Command` resets it in the child.
        unsafe { libc::signal(signal, stop as extern "C" fn(i32) as libc::sighandler_t) };
    }
    let mut child = Command::new(std::env::current_exe().expect("own path"))
        .arg("--bench")
        .args(chosen)
        .env_clear()
        .envs(std::env::var(first_sweep::CASE).map(|case| (first_sweep::CASE, case)))
        .env(INSIDE, root.path())
        .env(PARENT, std::process::id().to_string())
        .env("HOME", &home)
        .env("TMPDIR", &temporary)
        .env("FLEET_TEST_TMP", &temporary)
        .env("SHELL", shell)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_ALLOW_PROTOCOL", "file")
        .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
        .envs(std::env::vars().filter(|(name, _)| name.starts_with("QUEUE_")))
        .spawn()
        .expect("run the bench");
    loop {
        if let Some(status) = child.try_wait().expect("wait for the bench") {
            if STOPPED.load(Ordering::Relaxed) {
                // A command of the run ends by itself once its longest wait is over.
                std::thread::sleep(Duration::from_millis(doubles::FETCH_MS + 1_000));
            }
            return status.code().unwrap_or(1);
        }
        if STOPPED.load(Ordering::Relaxed) {
            let _ = child.kill();
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

static STOPPED: AtomicBool = AtomicBool::new(false);

extern "C" fn stop(_signal: i32) {
    STOPPED.store(true, Ordering::Relaxed);
}

/// A shell whose startup takes 200 ms however it is started, and which reads
/// no file of this machine.
fn slow_shell(root: &Path) -> PathBuf {
    let folder = root.join("shell");
    let shell = folder.join("bash");
    std::fs::create_dir(&folder).expect("make the shell folder");
    std::fs::write(
        &shell,
        "#!/bin/sh\nsleep 0.2\nexec /bin/bash --norc --noprofile \"$@\"\n",
    )
    .expect("write the shell");
    std::fs::set_permissions(&shell, std::fs::Permissions::from_mode(0o755))
        .expect("make the shell executable");
    shell
}

pub struct Bench {
    root: PathBuf,
}

impl Bench {
    pub fn bin(&self) -> PathBuf {
        self.root.join("bin")
    }

    pub fn program(&self, name: &str) -> String {
        self.bin().join(name).to_string_lossy().into_owned()
    }

    fn terminals(&self) -> PathBuf {
        self.root.join("hc.sock")
    }

    pub fn env(&self) -> Vec<(String, String)> {
        std::env::vars()
            .chain([(
                "HC_SOCKET".to_string(),
                self.terminals().to_string_lossy().into_owned(),
            )])
            .collect()
    }

    pub fn serve_terminals(&self) -> TerminalServer {
        let _ = std::fs::remove_file(self.terminals());
        let child = Command::new(self.bin().join("hc"))
            .arg("serve")
            .envs(self.env())
            .env(PARENT, std::process::id().to_string())
            .stdin(Stdio::null())
            .spawn()
            .expect("start the hc double");
        let started = Instant::now();
        while !self.terminals().exists() {
            assert!(
                started.elapsed() < Duration::from_secs(5),
                "the hc double did not start"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        TerminalServer(child)
    }
}

/// Waits until an agent has read a message that `accepts` recognizes.
pub async fn heard(root: &Path, after: usize, accepts: impl Fn(&str) -> bool) -> Heard {
    let started = Instant::now();
    loop {
        let mut messages = doubles::heard(root).split_off(after);
        if let Some(at) = messages.iter().position(|heard| accepts(&heard.text)) {
            return messages.swap_remove(at);
        }
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "the message never reached the agent; it read {messages:?}"
        );
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
}

pub struct TerminalServer(Child);

impl Drop for TerminalServer {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// One line of the table; percentiles are nearest rank.
pub fn report(measure: &str, unit: &str, mut samples: Vec<f64>) {
    assert!(samples.len() >= TRIALS, "{measure}: too few trials");
    samples.sort_by(f64::total_cmp);
    let rank = |percent: usize| samples[(samples.len() * percent).div_ceil(100) - 1];
    println!(
        "| {measure} | {} | {:.0} {unit} | {:.0} {unit} |",
        samples.len(),
        rank(50),
        rank(95)
    );
}

pub fn elapsed_ms(started: Instant) -> f64 {
    started.elapsed().as_secs_f64() * 1_000.0
}

pub fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}
