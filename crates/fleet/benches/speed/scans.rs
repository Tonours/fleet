//! The scan that follows the trees of the open sessions, ten times a second,
//! beside a read of every process.

use crate::report;
use fleet::harness::run::{ProcessScanner, TRACK_INTERVAL_MS, Tracker};
use fleet::peer::native::{
    LibcNative, NativeError, ProcessInfo, ProcessSnapshot, ProcessTable, SnapshotReader,
    load_native,
};
use std::collections::HashSet;
use std::io::{BufRead, BufReader, PipeReader, PipeWriter, Read, Write};
use std::os::fd::AsRawFd;
use std::rc::Rc;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

const INTERVAL: Duration = Duration::from_millis(TRACK_INTERVAL_MS);
/// Five seconds, so each cell holds one of the regular whole reads.
const SCANS: usize = 50;
const TREE: usize = 10;
const STORM: Duration = Duration::from_secs(20);
/// How long the parent of an orphan lives, in milliseconds.
const PARENTS_MS: [u64; 5] = [0, 50, 95, 130, 250];

const FORKS_PER_ORPHAN: usize = 200;

/// `(processes of the machine, open sessions, processes forked meanwhile)`
const CELLS: [(usize, usize, bool); 7] = [
    (300, 1, false),
    (850, 1, false),
    (2500, 1, false),
    (300, 20, false),
    (850, 20, false),
    (2500, 20, false),
    (850, 1, true),
];

pub fn measure() {
    let costs: Vec<String> = CELLS.into_iter().map(cost).collect();
    let misses = misses();
    println!("\n| Processes | Sessions | Every process | Trees | Ratio |");
    println!("| --- | --- | --- | --- | --- |\n{}", costs.join("\n"));
    println!("\n{misses}");
}

fn cost((processes, sessions, is_storm): (usize, usize, bool)) -> String {
    let table = load_native();
    let trees: Vec<Forked> = (0..sessions)
        .map(|_| {
            Forked::new(|| {
                lead_session();
                let _rest: Vec<Forked> = (1..TREE).map(|_| Forked::new(rest)).collect();
                rest();
            })
        })
        .collect();
    std::thread::sleep(Duration::from_millis(300));
    let listed = table.list_pids().expect("list").len();
    let _others: Vec<Forked> = (listed..processes).map(|_| Forked::new(rest)).collect();
    let _storm = is_storm.then(|| {
        Forked::new(|| {
            while is_bench_alive() {
                Forked::new(|| {});
            }
        })
    });
    std::thread::sleep(Duration::from_millis(500));

    let native: Rc<dyn ProcessTable> = Rc::new(table);
    let trackers: Vec<Tracker> = (trees.iter())
        .map(|tree| Tracker::new(Rc::clone(&native), tree.0))
        .collect();
    let mut read = table.tree_reader().expect("a native reader");
    let (mut every, mut partial) = (Vec::new(), Vec::new());
    let survivors = || trackers.iter().flat_map(Tracker::survivors);
    let mut followed: HashSet<i32> = survivors().collect();
    let listed = table.list_pids().expect("list").len();
    for scan in 0..SCANS {
        let started = Instant::now();
        let mut scan_all = || every.push(cpu_us(|| table.snapshot().expect("snapshot")).0);
        let mut scan_trees = || {
            let (cost, snapshot) = cpu_us(|| read(&followed).expect("trees"));
            partial.push(cost);
            for tracker in &trackers {
                tracker.scan(Some(&snapshot));
            }
        };
        if scan % 2 == 0 {
            scan_all();
            scan_trees();
        } else {
            scan_trees();
            scan_all();
        }
        followed = survivors().collect();
        std::thread::sleep(INTERVAL.saturating_sub(started.elapsed()));
    }
    assert_eq!(followed.len(), sessions * TREE);
    let share = |costs: &[f64]| {
        costs.iter().sum::<f64>() / SCANS as f64 / INTERVAL.as_micros() as f64 * 100.0
    };
    let (all, trees) = (share(&every), share(&partial));
    let forks = if is_storm { ", fork storm" } else { "" };
    let name = format!("P7 {listed} processes, {sessions} sessions{forks}");
    report(&format!("{name}, every process"), "us", every);
    report(&format!("{name}, trees"), "us", partial);
    format!(
        "| {listed}{forks} | {sessions} | {all:.2}% of a core | {trees:.2}% | {:.1}x |",
        all / trees
    )
}

struct EveryProcess(LibcNative);

impl ProcessTable for EveryProcess {
    fn process_info(&self, pid: i32) -> Option<ProcessInfo> {
        self.0.process_info(pid)
    }

    fn list_pids(&self) -> Result<Vec<i32>, NativeError> {
        self.0.list_pids()
    }

    fn snapshot(&self) -> Result<ProcessSnapshot, NativeError> {
        self.0.snapshot()
    }

    fn snapshot_reader(&self) -> Option<SnapshotReader> {
        self.0.snapshot_reader()
    }
}

/// Two scanners follow one tree that forks all the time, side by side.
fn misses() -> String {
    let (reader, writer) = std::io::pipe().expect("a pipe");
    let session = Forked::new(|| {
        lead_session();
        churn(&writer, 's');
    });
    let _stranger = Forked::new(|| churn(&writer, 'o'));
    drop(writer);
    let tables: [Rc<dyn ProcessTable>; 2] =
        [Rc::new(EveryProcess(load_native())), Rc::new(load_native())];
    let trackers = tables.map(|table| {
        (
            ProcessScanner::new(Rc::clone(&table)),
            Rc::new(Tracker::new(table, session.0)),
        )
    });
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a runtime");
    tokio::task::LocalSet::new().block_on(&runtime, async {
        let _scans: Vec<_> = (trackers.iter())
            .map(|(scanner, tracker)| scanner.add(Rc::clone(tracker)))
            .collect();
        tokio::time::sleep(STORM + Duration::from_secs(1)).await;
    });
    let orphans = orphans(reader);
    let mut lines = vec![
        "| Orphans, by the life of their parent | n | Missed by both reads | Missed only by the read of every process | Missed only by the read of the trees |".to_string(),
        "| --- | --- | --- | --- | --- |".to_string(),
    ];
    let mut forks = 0;
    let mut strangers = [0, 0];
    let mut counts = [[0; 4]; PARENTS_MS.len()];
    for (side, parent_ms, pid) in orphans {
        if side == 'f' {
            forks += parent_ms;
            continue;
        }
        let Some(info) = load_native().process_info(pid) else {
            continue;
        };
        let [by_every, by_trees] =
            [0, 1].map(|at: usize| !trackers[at].1.matches(pid, info.started_at_ms));
        if side == 'o' {
            strangers[0] += usize::from(!by_every);
            strangers[1] += usize::from(!by_trees);
        } else {
            let row = PARENTS_MS.iter().position(|ms| *ms == parent_ms);
            let count = &mut counts[row.expect("a known life")];
            count[0] += 1;
            count[1] += usize::from(by_every && by_trees);
            count[2] += usize::from(by_every && !by_trees);
            count[3] += usize::from(by_trees && !by_every);
        }
        let _ = fleet::peer::native::kill(pid, libc::SIGKILL);
    }
    for (parent_ms, [n, both, every, trees]) in PARENTS_MS.iter().zip(counts) {
        lines.push(format!(
            "| {parent_ms} ms | {n} | {both} | {every} | {trees} |"
        ));
    }
    lines.push(format!(
        "\n{forks} forks in {} s. Strangers taken for members: {} and {}.",
        STORM.as_secs(),
        strangers[0],
        strangers[1]
    ));
    lines.join("\n")
}

/// Forks processes that end at once, and orphans that leave their session. Each
/// orphan writes `side parent_ms pid`, and the churn its number of forks.
fn churn(orphans: &PipeWriter, side: char) {
    let started = Instant::now();
    let mut forks = 0;
    let mut parents: Vec<Forked> = Vec::new();
    while started.elapsed() < STORM && is_bench_alive() {
        let parent_ms = PARENTS_MS[forks / FORKS_PER_ORPHAN % PARENTS_MS.len()];
        parents.push(Forked::new(|| {
            std::mem::forget(Forked::new(|| {
                lead_session();
                let line = format!("{side} {parent_ms} {}\n", std::process::id());
                let _ = (&*orphans).write_all(line.as_bytes());
                rest();
            }));
            std::thread::sleep(Duration::from_millis(parent_ms));
        }));
        for _ in 2..FORKS_PER_ORPHAN {
            drop(Forked::new(|| {}));
        }
        forks += FORKS_PER_ORPHAN;
        parents.retain_mut(|parent| !parent.has_ended());
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = (&*orphans).write_all(format!("f {forks} 0\n").as_bytes());
    rest();
}

/// The orphans keep the pipe open, so the read stops at the line of each churn.
fn orphans(reader: PipeReader) -> Vec<(char, u64, i32)> {
    let mut lines = Vec::new();
    let mut ended = 0;
    for line in BufReader::new(reader).lines() {
        let line = line.expect("read the pipe");
        let mut fields = line.split(' ');
        let mut next = || fields.next().expect("three fields");
        let side = next().chars().next().expect("a side");
        lines.push((
            side,
            next().parse().expect("a number"),
            next().parse().expect("a pid"),
        ));
        ended += usize::from(side == 'f');
        if ended == 2 {
            break;
        }
    }
    lines
}

fn cpu_us<T>(work: impl FnOnce() -> T) -> (f64, T) {
    let now = || {
        let mut time = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        // SAFETY: the kernel writes one timespec to a valid pointer.
        unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &raw mut time) };
        time.tv_sec as f64 * 1e6 + time.tv_nsec as f64 / 1e3
    };
    let started = now();
    let result = work();
    (now() - started, result)
}

fn lead_session() {
    // SAFETY: setsid takes no argument.
    unsafe { libc::setsid() };
}

/// Open for writing in the bench alone, so its children read the end of it once
/// the bench is gone, however it ended.
static LIFELINE: LazyLock<(PipeReader, PipeWriter, u32)> = LazyLock::new(|| {
    let (reader, writer) = std::io::pipe().expect("a pipe");
    (reader, writer, std::process::id())
});

/// Waits to be killed, or for the end of the bench.
fn rest() {
    let _ = (&LIFELINE.0).read(&mut [0]);
}

/// Asked by a direct child of the bench.
fn is_bench_alive() -> bool {
    std::os::unix::process::parent_id() == LIFELINE.2
}

/// A child killed on drop with the group it leads, then reaped. Zero once reaped.
struct Forked(i32);

impl Forked {
    fn new(run: impl FnOnce()) -> Self {
        let is_bench = LIFELINE.2 == std::process::id();
        // SAFETY: the other thread of the bench only sleeps and allocates, and libc
        // keeps its allocator usable in the child.
        let pid = unsafe { libc::fork() };
        assert!(pid >= 0, "fork: {}", std::io::Error::last_os_error());
        if pid == 0 {
            if is_bench {
                // SAFETY: this copy of the descriptor is used by nothing else.
                unsafe { libc::close(LIFELINE.1.as_raw_fd()) };
            }
            run();
            // SAFETY: the child ends here, without the destructors of its parent.
            unsafe { libc::_exit(0) };
        }
        Self(pid)
    }

    fn has_ended(&mut self) -> bool {
        // SAFETY: a null status is allowed.
        if unsafe { libc::waitpid(self.0, std::ptr::null_mut(), libc::WNOHANG) } != 0 {
            self.0 = 0;
        }
        self.0 == 0
    }
}

impl Drop for Forked {
    fn drop(&mut self) {
        if self.0 == 0 {
            return;
        }
        let _ = fleet::peer::native::kill(-self.0, libc::SIGKILL);
        let _ = fleet::peer::native::kill(self.0, libc::SIGKILL);
        // SAFETY: a null status is allowed, and the pid is of this process's child.
        unsafe { libc::waitpid(self.0, std::ptr::null_mut(), 0) };
    }
}
