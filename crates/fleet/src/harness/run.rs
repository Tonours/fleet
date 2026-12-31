//! Run a harness one-shot and keep track of its whole process tree so a
//! timeout, an abort or a stop kills all of it.
//!
//! Requirements the TS did not have to state: [`ProcessScanner`] spawns its
//! timer with `tokio::task::spawn_local`, so it must be used inside a
//! `LocalSet` (the daemon runs one); [`Tracker`] and the scanner are `Rc`
//! shared. Intentional differences: [`ProcessScanner::add`] and
//! [`ProcessScanner::on_scan`] return a guard that unsubscribes when
//! dropped, [`Tracker::with_kill`] injects the signal sender where the TS
//! tests spy on `process.kill`, and there is no `message()` helper because
//! errors are already strings.

use super::kinds::{HarnessExit, HarnessResult, Usage, harness_args, parse_harness_output};
use crate::config::schema::{HarnessProfile, js_trim};
use crate::errno;
use crate::exec::{ExecError, ExecOptions, exec_file};
use crate::peer::native::{self, NativeError, ProcessInfo, ProcessTable, TreeReader};
use regex::Regex;
use serde::Serialize;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::future::{Future, pending};
use std::io;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::process::Stdio;
use std::rc::{Rc, Weak};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;
use tokio::sync::{oneshot, watch};
use tokio::task::JoinHandle;
use tokio::time::{Instant, MissedTickBehavior, interval_at, sleep, sleep_until};

pub const MAX_STDOUT_BYTES: usize = 16 * 1024 * 1024;
pub const STDERR_TAIL_BYTES: usize = 4096;
pub const KILL_GRACE_MS: u64 = 2000;
pub const TRACK_INTERVAL_MS: u64 = 100;
pub const READ_COMMAND_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum OneShotOutcome {
    Ok,
    Error,
    Timeout,
    SpawnFailed,
    OutputTooLarge,
    Interrupted,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OneShotResult {
    pub outcome: OneShotOutcome,
    pub exit_code: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usage: Option<Usage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl OneShotResult {
    fn failure(outcome: OneShotOutcome, exit_code: Option<i32>, error: String) -> Self {
        Self {
            outcome,
            exit_code,
            text: None,
            usage: None,
            error: Some(error),
        }
    }
}

/// `process.kill`: send `signal` to `pid` (negative: the group).
pub type KillFn = Rc<dyn Fn(i32, i32) -> io::Result<()>>;

/// Wakes `wait_aborted` once; the `AbortSignal` of the TS.
#[derive(Debug)]
pub struct AbortSignal {
    sender: tokio::sync::watch::Sender<bool>,
}

impl Default for AbortSignal {
    fn default() -> Self {
        Self {
            sender: tokio::sync::watch::channel(false).0,
        }
    }
}

impl AbortSignal {
    pub fn abort(&self) {
        self.sender.send_replace(true);
    }

    pub fn is_aborted(&self) -> bool {
        *self.sender.borrow()
    }

    pub async fn wait_aborted(&self) {
        let mut receiver = self.sender.subscribe();
        let _ = receiver.wait_for(|aborted| *aborted).await;
    }
}

pub struct OneShotOptions {
    pub binary: String,
    pub profile: HarnessProfile,
    pub prompt: String,
    pub cwd: String,
    pub timeout_ms: u64,
    /// The whole environment of the harness.
    pub env: Vec<(String, String)>,
    pub scanner: Rc<ProcessScanner>,
    pub signal: Option<Rc<AbortSignal>>,
    /// Called with the tracker once the harness runs; an error kills the
    /// tree and fails the run.
    #[allow(clippy::type_complexity)]
    pub on_spawn: Option<Box<dyn Fn(&Rc<Tracker>) -> Result<(), String>>>,
    /// Optional line-by-line stdout observer for live progress streaming.
    #[allow(clippy::type_complexity)]
    pub on_stdout_line: Option<Box<dyn Fn(&str)>>,
}

pub type Snapshot = native::ProcessSnapshot;

type Listener = Rc<dyn Fn(&Snapshot)>;
type SnapshotReply = oneshot::Sender<Result<Snapshot, NativeError>>;
type SnapshotRequest = (HashSet<i32>, SnapshotReply);
type ScanResult = Result<(), NativeError>;

struct ScanWorker(std::sync::mpsc::Sender<SnapshotRequest>);

impl ScanWorker {
    fn new(mut read: TreeReader) -> Result<Self, NativeError> {
        let (send, receive) = std::sync::mpsc::channel::<SnapshotRequest>();
        std::thread::Builder::new()
            .name("fleet-process-scan".into())
            .spawn(move || {
                for (followed, reply) in receive {
                    let _ = reply.send(read(&followed));
                }
            })
            .map_err(|error| NativeError(format!("start process scanner: {error}")))?;
        Ok(Self(send))
    }
}

#[derive(Clone)]
struct ScanFlight {
    started: Instant,
    admitted: u64,
    result: watch::Receiver<Option<ScanResult>>,
}

/// One timer and at most one native read for every tracker.
pub struct ProcessScanner {
    pub table: Rc<dyn ProcessTable>,
    trackers: RefCell<Vec<(u64, Rc<Tracker>)>>,
    listeners: RefCell<Vec<(u64, Listener)>>,
    interval_ms: u64,
    next_id: Cell<u64>,
    timer: RefCell<Option<JoinHandle<()>>>,
    worker: RefCell<Option<ScanWorker>>,
    flight: RefCell<Option<ScanFlight>>,
    waiting_callers: Cell<usize>,
    discovery_failed: Cell<bool>,
}

#[derive(Clone, Copy)]
enum Registry {
    Tracker,
    Listener,
}

/// Unsubscribes on drop (or [`Subscription::remove`]).
pub struct Subscription {
    scanner: Weak<ProcessScanner>,
    registry: Registry,
    id: u64,
}

impl Subscription {
    pub fn remove(self) {}
}

impl Drop for Subscription {
    fn drop(&mut self) {
        let Some(scanner) = self.scanner.upgrade() else {
            return;
        };
        match self.registry {
            Registry::Tracker => {
                let mut trackers = scanner.trackers.borrow_mut();
                trackers.retain(|(id, _)| *id != self.id);
                if trackers.is_empty()
                    && let Some(timer) = scanner.timer.borrow_mut().take()
                {
                    timer.abort();
                }
            }
            Registry::Listener => scanner
                .listeners
                .borrow_mut()
                .retain(|(id, _)| *id != self.id),
        }
    }
}

impl ProcessScanner {
    pub fn new(table: Rc<dyn ProcessTable>) -> Rc<Self> {
        Self::with_interval(table, TRACK_INTERVAL_MS)
    }

    pub fn with_interval(table: Rc<dyn ProcessTable>, interval_ms: u64) -> Rc<Self> {
        Rc::new(Self {
            table,
            trackers: RefCell::new(Vec::new()),
            listeners: RefCell::new(Vec::new()),
            interval_ms,
            next_id: Cell::new(0),
            timer: RefCell::new(None),
            worker: RefCell::new(None),
            flight: RefCell::new(None),
            waiting_callers: Cell::new(0),
            discovery_failed: Cell::new(false),
        })
    }

    fn next_id(&self) -> u64 {
        self.next_id.set(self.next_id.get() + 1);
        self.next_id.get()
    }

    pub fn add(self: &Rc<Self>, tracker: Rc<Tracker>) -> Subscription {
        let id = self.next_id();
        self.trackers.borrow_mut().push((id, tracker));
        if self.timer.borrow().is_none() {
            let weak = Rc::downgrade(self);
            let period = Duration::from_millis(self.interval_ms.max(1));
            let handle = tokio::task::spawn_local(async move {
                let mut ticks = interval_at(Instant::now() + period, period);
                ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
                loop {
                    ticks.tick().await;
                    let Some(scanner) = weak.upgrade() else {
                        break;
                    };
                    // An overdue tick must not start another scan before
                    // callers woken by the previous publication can resume.
                    if scanner.waiting_callers.get() == 0 {
                        let _ = scanner.refresh(None).await;
                    }
                }
            });
            *self.timer.borrow_mut() = Some(handle);
        }
        Subscription {
            scanner: Rc::downgrade(self),
            registry: Registry::Tracker,
            id,
        }
    }

    /// `listener` gets the trees of the trackers. The snapshot may leave out the
    /// processes that belong to none.
    pub fn on_scan(self: &Rc<Self>, listener: Listener) -> Subscription {
        let id = self.next_id();
        self.listeners.borrow_mut().push((id, listener));
        Subscription {
            scanner: Rc::downgrade(self),
            registry: Registry::Listener,
            id,
        }
    }

    /// Throttle housekeeping without slowing the ancestry fold used for socket authorization.
    pub fn on_scan_every(self: &Rc<Self>, interval: Duration, listener: Listener) -> Subscription {
        let last = Cell::new(None::<Instant>);
        self.on_scan(Rc::new(move |snapshot| {
            let now = Instant::now();
            if last.get().is_none_or(|at| now - at >= interval) {
                last.set(Some(now));
                listener(snapshot);
            }
        }))
    }

    fn followed(&self) -> HashSet<i32> {
        let trackers = self.trackers.borrow();
        trackers
            .iter()
            .flat_map(|(_, tracker)| tracker.pids())
            .collect()
    }

    async fn read(&self) -> Result<Snapshot, NativeError> {
        let (reply, receive) = oneshot::channel();
        {
            let mut worker = self.worker.borrow_mut();
            if worker.is_none() {
                let Some(read) = self.table.tree_reader() else {
                    drop(worker);
                    return self.table.snapshot();
                };
                *worker = Some(ScanWorker::new(read)?);
            }
            if worker
                .as_ref()
                .expect("initialized scanner")
                .0
                .send((self.followed(), reply))
                .is_err()
            {
                worker.take();
                return Err(NativeError("process scanner stopped".into()));
            }
        }
        match receive.await {
            Ok(result) => result,
            Err(_) => {
                self.worker.borrow_mut().take();
                Err(NativeError(
                    "process scanner stopped without a result".into(),
                ))
            }
        }
    }

    fn begin_scan(self: &Rc<Self>) -> ScanFlight {
        let mut flight = self.flight.borrow_mut();
        if let Some(flight) = &*flight {
            return flight.clone();
        }
        let (send, result) = watch::channel(None);
        let request = ScanFlight {
            started: Instant::now(),
            admitted: self.next_id.get(),
            result,
        };
        *flight = Some(request.clone());
        // Fail closed on cancellation or unwind as well as native errors.
        // Only a published full scan restores discovery for active trackers.
        self.discovery_failed.set(true);

        // The read and completion belong to the scanner, so one dropped
        // socket request cannot cause a duplicate in-flight read.
        let flight = ActiveScan(Rc::clone(self));
        let admitted = request.admitted;
        let started = request.started;
        tokio::task::spawn_local(async move {
            let result = flight.0.read().await.map(|snapshot| {
                flight.0.apply(admitted, started, &snapshot);
                flight.0.discovery_failed.set(false);
            });
            drop(flight);
            send.send_replace(Some(result));
        });
        request
    }

    pub async fn refresh(self: &Rc<Self>, fresh_after: Option<Instant>) -> ScanResult {
        loop {
            if self.trackers.borrow().is_empty() {
                return Ok(());
            }
            let ScanFlight {
                started,
                admitted,
                mut result,
            } = self.begin_scan();
            let result = result
                .wait_for(Option::is_some)
                .await
                .map_err(|_| NativeError("process scan cancelled".into()))?
                .as_ref()
                .expect("completed scan")
                .clone();
            if fresh_after.is_none_or(|fresh| started >= fresh && admitted == self.next_id.get()) {
                return result;
            }
        }
    }

    /// Publish any older evidence before walking the caller's current
    /// ancestry. A parent seen by the worker may already have exited.
    pub(crate) async fn join_pending(&self) -> ScanResult {
        let Some(mut flight) = self.flight.borrow().clone() else {
            return self.check_discovery();
        };
        struct Waiting<'a>(&'a Cell<usize>);
        impl Drop for Waiting<'_> {
            fn drop(&mut self) {
                self.0.set(self.0.get() - 1);
            }
        }
        self.waiting_callers.set(self.waiting_callers.get() + 1);
        let _waiting = Waiting(&self.waiting_callers);
        let outcome = flight
            .result
            .wait_for(Option::is_some)
            .await
            .map_err(|_| NativeError("process scan cancelled".into()))?;
        outcome.as_ref().expect("completed scan").clone()
    }

    fn check_discovery(&self) -> ScanResult {
        if self.discovery_failed.get() && !self.trackers.borrow().is_empty() {
            return Err(NativeError("process discovery has not recovered".into()));
        }
        Ok(())
    }

    /// Only read the reverse closure of the caller. Missing session leaders
    /// are significant, but processes outside the closure were never probed.
    pub fn caller_snapshot(&self, peer: i32) -> Result<Snapshot, NativeError> {
        if self.flight.borrow().is_some() {
            return Err(NativeError("caller discovery still pending".into()));
        }
        self.check_discovery()?;
        let mut pending = VecDeque::from([peer]);
        let mut visited = HashSet::new();
        let mut table = Snapshot::new();
        while let Some(pid) = pending.pop_front() {
            if pid <= 1 || !visited.insert(pid) {
                continue;
            }
            if visited.len() > 2 * crate::peer::caller::MAX_ANCESTRY_DEPTH {
                return Err(NativeError("caller ancestry exceeds scan limit".into()));
            }
            if let Some(info) = self.table.process_info(pid) {
                pending.extend([info.ppid, info.sid]);
                table.insert(pid, info);
            }
        }
        let index = SnapshotIndex::build(&table);
        for (_, tracker) in self.trackers.borrow().iter() {
            tracker.fold(&table, &index, visited.iter().copied());
        }
        Ok(table)
    }

    fn apply(&self, admitted: u64, started: Instant, snapshot: &Snapshot) {
        let trackers: Vec<_> = self
            .trackers
            .borrow()
            .iter()
            .filter(|(id, _)| *id <= admitted)
            .map(|(_, tracker)| Rc::clone(tracker))
            .collect();
        if !trackers.is_empty() {
            let index = SnapshotIndex::build(snapshot);
            for tracker in trackers {
                tracker.apply_snapshot(snapshot, &index, started);
            }
        }
        let listeners: Vec<_> = self
            .listeners
            .borrow()
            .iter()
            .filter(|(id, _)| *id <= admitted)
            .map(|(_, listener)| Rc::clone(listener))
            .collect();
        for listener in listeners {
            listener(snapshot);
        }
    }
}

struct ActiveScan(Rc<ProcessScanner>);

impl Drop for ActiveScan {
    fn drop(&mut self) {
        self.0.flight.borrow_mut().take();
    }
}

impl Drop for ProcessScanner {
    fn drop(&mut self) {
        if let Some(timer) = self.timer.get_mut().take() {
            timer.abort();
        }
    }
}

struct SnapshotIndex {
    children_by_ppid: HashMap<i32, Vec<i32>>,
    members_by_sid: HashMap<i32, Vec<i32>>,
}

impl SnapshotIndex {
    fn build(table: &Snapshot) -> Self {
        let mut children_by_ppid: HashMap<i32, Vec<i32>> = HashMap::with_capacity(table.len());
        let mut members_by_sid: HashMap<i32, Vec<i32>> = HashMap::new();
        for (&pid, info) in table {
            children_by_ppid.entry(info.ppid).or_default().push(pid);
            members_by_sid.entry(info.sid).or_default().push(pid);
        }
        Self {
            children_by_ppid,
            members_by_sid,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Tracked {
    started_at_ms: f64,
    pgid: i32,
    sid: i32,
}

impl Tracked {
    fn of(info: &ProcessInfo) -> Self {
        Self {
            started_at_ms: info.started_at_ms,
            pgid: info.pgid,
            sid: info.sid,
        }
    }
}

/// The processes of one harness tree: the root, its descendants and the
/// members of the sessions it leads, each told apart by its start time so a
/// reused pid is never taken for a member.
pub struct Tracker {
    root: i32,
    root_started_at_ms: Option<f64>,
    table: Rc<dyn ProcessTable>,
    tracked: RefCell<BTreeMap<i32, Tracked>>,
    last_scan: Cell<Option<Instant>>,
    own_group: Option<i32>,
    kill: KillFn,
}

fn real_kill() -> KillFn {
    Rc::new(native::kill)
}

impl Tracker {
    pub fn new(table: Rc<dyn ProcessTable>, root: i32) -> Self {
        Self::with_kill(table, root, real_kill())
    }

    /// The caller owns an unreaped child whose pre-exec setsid succeeded.
    /// Its PID cannot be reused yet; an exited root can still anchor live
    /// descendants in that known session without treating zombies as survivors.
    pub(crate) fn detached_child(table: Rc<dyn ProcessTable>, root: i32) -> Self {
        let mut tracker = Self::new(Rc::clone(&table), root);
        if tracker.root_started_at_ms.is_none()
            && let Some(started_at_ms) = table.process_started_at_ms(root)
        {
            tracker.root_started_at_ms = Some(started_at_ms);
            tracker.tracked.get_mut().insert(
                root,
                Tracked {
                    started_at_ms,
                    pgid: root,
                    sid: root,
                },
            );
        }
        tracker
    }

    pub fn with_kill(table: Rc<dyn ProcessTable>, root: i32, kill: KillFn) -> Self {
        let own_group = table
            .process_info(std::process::id() as i32)
            .map(|info| info.pgid);
        let info = table.process_info(root);
        let mut tracked = BTreeMap::new();
        if let Some(info) = &info {
            tracked.insert(root, Tracked::of(info));
        }
        Self {
            root,
            root_started_at_ms: info.map(|info| info.started_at_ms),
            table,
            tracked: RefCell::new(tracked),
            last_scan: Cell::new(None),
            own_group,
            kill,
        }
    }

    pub fn root(&self) -> i32 {
        self.root
    }

    pub fn root_started_at_ms(&self) -> Option<f64> {
        self.root_started_at_ms
    }

    /// An exited session leader stays among them.
    pub(crate) fn pids(&self) -> Vec<i32> {
        self.tracked.borrow().keys().copied().collect()
    }

    pub fn matches(&self, pid: i32, started_at_ms: f64) -> bool {
        self.tracked
            .borrow()
            .get(&pid)
            .is_some_and(|tracked| tracked.started_at_ms == started_at_ms)
    }

    pub(crate) fn matches_group(&self, pid: i32, info: &ProcessInfo) -> bool {
        self.tracked.borrow().get(&pid).is_some_and(|entry| {
            entry.started_at_ms == info.started_at_ms && entry.pgid == info.pgid
        })
    }

    /// Fold `snapshot` (the process table when `None`) into the tracked set.
    pub fn scan(&self, snapshot: Option<&Snapshot>) {
        let started = Instant::now();
        let read;
        let table = match snapshot {
            Some(snapshot) => snapshot,
            None => {
                let Ok(snapshot) = self.table.snapshot() else {
                    return;
                };
                read = snapshot;
                &read
            }
        };
        let index = SnapshotIndex::build(table);
        self.apply_snapshot(table, &index, started);
    }

    fn apply_snapshot(&self, table: &Snapshot, index: &SnapshotIndex, started: Instant) {
        // A worker read that started before a synchronous discovery must not
        // undo it when the worker finally publishes its older table.
        if self.last_scan.get().is_some_and(|last| last > started) {
            return;
        }
        self.last_scan.set(Some(started));
        self.fold(table, index, self.pids());
    }

    fn fold(&self, table: &Snapshot, index: &SnapshotIndex, pids: impl IntoIterator<Item = i32>) {
        let mut tracked = self.tracked.borrow_mut();
        let mut leaders: HashMap<i32, f64> = HashMap::new();
        let mut parent_queue: VecDeque<(i32, f64)> = VecDeque::new();
        let mut leader_queue: VecDeque<(i32, f64)> = VecDeque::new();
        for pid in pids {
            let Some(entry) = tracked.get(&pid).copied() else {
                continue;
            };
            let info = table.get(&pid);
            let gone = match info {
                Some(info) => info.started_at_ms != entry.started_at_ms,
                None => entry.sid != pid,
            };
            if gone {
                tracked.remove(&pid);
                continue;
            }
            let mut entry = entry;
            if let Some(info) = info {
                entry.pgid = info.pgid;
                entry.sid = info.sid;
                tracked.insert(pid, entry);
                parent_queue.push_back((pid, entry.started_at_ms));
            }
            if entry.sid == pid {
                leaders.insert(pid, entry.started_at_ms);
                leader_queue.push_back((pid, entry.started_at_ms));
            }
        }
        let visit = |candidates: &[i32],
                     anchor_start: f64,
                     tracked: &mut BTreeMap<i32, Tracked>,
                     leaders: &mut HashMap<i32, f64>,
                     parent_queue: &mut VecDeque<(i32, f64)>,
                     leader_queue: &mut VecDeque<(i32, f64)>| {
            for &pid in candidates {
                let Some(info) = table.get(&pid) else {
                    continue;
                };
                if tracked
                    .get(&pid)
                    .is_some_and(|entry| entry.started_at_ms == info.started_at_ms)
                {
                    continue;
                }
                if info.started_at_ms < anchor_start {
                    continue;
                }
                tracked.insert(pid, Tracked::of(info));
                parent_queue.push_back((pid, info.started_at_ms));
                if info.sid == pid && leaders.insert(pid, info.started_at_ms).is_none() {
                    leader_queue.push_back((pid, info.started_at_ms));
                }
            }
        };
        loop {
            if let Some((ppid, parent_start)) = parent_queue.pop_front() {
                if let Some(children) = index.children_by_ppid.get(&ppid) {
                    visit(
                        children,
                        parent_start,
                        &mut tracked,
                        &mut leaders,
                        &mut parent_queue,
                        &mut leader_queue,
                    );
                }
                continue;
            }
            if let Some((sid, leader_start)) = leader_queue.pop_front() {
                if let Some(members) = index.members_by_sid.get(&sid) {
                    visit(
                        members,
                        leader_start,
                        &mut tracked,
                        &mut leaders,
                        &mut parent_queue,
                        &mut leader_queue,
                    );
                }
                continue;
            }
            break;
        }
    }

    pub fn survivors(&self) -> Vec<i32> {
        self.tracked
            .borrow()
            .iter()
            .filter(|(pid, tracked)| {
                self.table
                    .process_info(**pid)
                    .is_some_and(|info| info.started_at_ms == tracked.started_at_ms)
            })
            .map(|(pid, _)| *pid)
            .collect()
    }

    /// Signal every live member, and each group whose leader is a live
    /// member (never pid 1 or this process's own group).
    pub fn signal(&self, signal: i32) {
        self.scan(None);
        let alive = self.survivors();
        let mut groups = Vec::new();
        for pid in &alive {
            let pgid = self.tracked.borrow().get(pid).map(|tracked| tracked.pgid);
            if let Some(pgid) = pgid
                && alive.contains(&pgid)
                && !groups.contains(&pgid)
            {
                groups.push(pgid);
            }
            // A vanished (ESRCH) or foreign (EPERM) process is not an error.
            let _ = (self.kill)(*pid, signal);
        }
        for group in groups {
            if group > 1 && Some(group) != self.own_group {
                let _ = (self.kill)(-group, signal);
            }
        }
    }
}

pub async fn terminate(tracker: Rc<Tracker>, grace_ms: u64, settled: impl Fn(&Tracker) -> bool) {
    tracker.signal(libc::SIGTERM);
    let deadline = Instant::now() + Duration::from_millis(grace_ms);
    while Instant::now() < deadline {
        sleep(Duration::from_millis(50)).await;
        tracker.scan(None);
        if settled(&tracker) {
            break;
        }
    }
    tracker.signal(libc::SIGKILL);
}

pub fn is_directory(path: impl AsRef<Path>) -> bool {
    path.as_ref().is_dir()
}

#[derive(Debug, Default, Clone)]
pub struct ReadCommandOptions {
    pub health: Option<crate::health::Recorder>,
    pub cwd: Option<PathBuf>,
    /// The whole environment of the command; inherited when `None`.
    pub env: Option<Vec<(String, String)>>,
    /// Written to the command's stdin, which is then closed; open and unused
    /// when `None`.
    pub stdin: Option<String>,
}

/// The `PATH` of the commands that hold a secret.
pub const BARE_PATH: &str = "/usr/bin:/bin";
const KEYCHAIN_TIMEOUT_MS: u64 = 10_000;

/// The secret of `service` in the Keychain, or in the Secret Service on Linux,
/// trimmed and whole-string validated by `pattern`; `None` when it is missing or
/// invalid.
pub async fn keychain_secret(security: &str, service: &str, pattern: &Regex) -> Option<String> {
    keychain_secret_recorded(security, service, pattern, None).await
}

pub async fn keychain_secret_recorded(
    security: &str,
    service: &str,
    pattern: &Regex,
    health: Option<crate::health::Recorder>,
) -> Option<String> {
    let args: &[&str] = if cfg!(target_os = "linux") {
        &["lookup", "--", "service", service]
    } else {
        &["find-generic-password", "-s", service, "-w"]
    };
    let args: Vec<String> = args.iter().map(ToString::to_string).collect();
    let mut env = vec![("PATH".to_string(), BARE_PATH.to_string())];
    if cfg!(target_os = "linux") {
        env.extend(
            ["DBUS_SESSION_BUS_ADDRESS", "XDG_RUNTIME_DIR"]
                .iter()
                .filter_map(|name| Some(((*name).to_string(), std::env::var(name).ok()?))),
        );
    }
    let text = read_command(
        security,
        &args,
        KEYCHAIN_TIMEOUT_MS,
        Some(&ReadCommandOptions {
            health,
            cwd: None,
            env: Some(env),
            stdin: None,
        }),
    )
    .await
    .ok()?;
    let secret = js_trim(&text);
    pattern.is_match(secret).then(|| secret.to_string())
}

/// Run `binary` and return its stdout; every failure is one message.
pub async fn read_command(
    binary: &str,
    args: &[String],
    timeout_ms: u64,
    options: Option<&ReadCommandOptions>,
) -> Result<String, String> {
    read_command_or_partial(binary, args, timeout_ms, options)
        .await
        .map_err(|(message, _)| message)
}

/// `read_command`, whose failure also carries what the command had printed.
pub async fn read_command_or_partial(
    binary: &str,
    args: &[String],
    timeout_ms: u64,
    options: Option<&ReadCommandOptions>,
) -> Result<String, (String, String)> {
    read_command_up_to(binary, args, timeout_ms, READ_COMMAND_BYTES, options).await
}

/// `read_command_or_partial`, refusing over `max_bytes` instead of
/// `READ_COMMAND_BYTES`.
pub async fn read_command_up_to(
    binary: &str,
    args: &[String],
    timeout_ms: u64,
    max_bytes: usize,
    options: Option<&ReadCommandOptions>,
) -> Result<String, (String, String)> {
    let exec = ExecOptions {
        health: options.and_then(|options| options.health.clone()),
        timeout_ms,
        max_buffer: max_bytes,
        cwd: options.and_then(|options| options.cwd.clone()),
        env: options.and_then(|options| options.env.clone()),
        stdin: options.and_then(|options| options.stdin.clone().map(String::into_bytes)),
        ..ExecOptions::default()
    };
    let nothing = String::new();
    match exec_file(binary, args, &exec).await {
        Ok(output) => Ok(output.stdout),
        Err(ExecError::MaxBuffer) => {
            Err((format!("{binary} printed over {max_bytes} bytes"), nothing))
        }
        Err(ExecError::Killed) => {
            Err((format!("{binary} timed out after {timeout_ms} ms"), nothing))
        }
        Err(ExecError::Spawn { message, .. }) => {
            Err((format!("{binary} failed: {message}"), nothing))
        }
        Err(ExecError::Exited {
            message, stdout, ..
        }) => Err((format!("{binary} failed: {message}"), stdout)),
    }
}

type Pending = Option<Pin<Box<dyn Future<Output = ()>>>>;

async fn drive(future: &mut Pending) {
    match future {
        Some(future) => future.await,
        None => pending().await,
    }
}

struct Stopper {
    tracker: Rc<Tracker>,
    exited: Rc<Cell<bool>>,
    aborted: Option<(OneShotOutcome, String)>,
    killing: Pending,
}

impl Stopper {
    fn stop(&mut self, outcome: OneShotOutcome, error: String) {
        if self.aborted.is_some() || self.exited.get() {
            return;
        }
        self.aborted = Some((outcome, error));
        let exited = Rc::clone(&self.exited);
        self.killing = Some(Box::pin(terminate(
            Rc::clone(&self.tracker),
            KILL_GRACE_MS,
            move |tracker| exited.get() && tracker.survivors().is_empty(),
        )));
    }
}

/// What starts an Ahead command in its sandbox.
#[cfg(target_os = "macos")]
pub const AHEAD_SANDBOX: &str = SANDBOX_EXEC;
#[cfg(target_os = "linux")]
pub const AHEAD_SANDBOX: &str = "/usr/bin/bwrap";

#[cfg(target_os = "linux")]
pub const AHEAD_SANDBOX_REQUIRED: &str =
    "ahead requires bubblewrap at /usr/bin/bwrap; no unsandboxed fallback";
#[cfg(not(target_os = "linux"))]
pub const AHEAD_SANDBOX_REQUIRED: &str =
    "ahead requires the macOS sandbox; no unsandboxed fallback";

pub fn ahead_sandbox_available() -> bool {
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    return Path::new(AHEAD_SANDBOX).is_file();
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    false
}

#[cfg(target_os = "macos")]
const SANDBOX_EXEC: &str = "/usr/bin/sandbox-exec";

// Name resolution on macOS reaches mDNSResponder over this Unix socket, so the
// blanket socket denial would turn every lookup that /etc/hosts cannot answer
// into ENOTFOUND. The rule names
// the resolved path: the sandbox does not match the `/var/run` symlink.
#[cfg(target_os = "macos")]
pub const REVIEW_SANDBOX_PROFILE: &str = concat!(
    "(version 1)(allow default)(deny network-outbound (remote unix-socket))",
    "(allow network-outbound (remote unix-socket (path-literal \"/private/var/run/mDNSResponder\")))",
);

pub async fn run_one_shot(options: OneShotOptions) -> Result<OneShotResult, String> {
    let command = Command::new(&options.binary);
    run_command(options, command).await
}

// The kernel applies this restriction to the child and its descendants. It
// survives a daemon restart, unlike the in-memory session ancestry tracker.
pub(crate) async fn run_review_observer(options: OneShotOptions) -> Result<OneShotResult, String> {
    match review_command(&options.binary) {
        Ok(command) => run_command(options, command).await,
        Err(error) => Ok(OneShotResult::failure(
            OneShotOutcome::SpawnFailed,
            None,
            error.into(),
        )),
    }
}

#[cfg(target_os = "macos")]
fn review_command(binary: &str) -> Result<Command, &'static str> {
    if !Path::new(SANDBOX_EXEC).is_file() {
        return Err("native review observer requires the macOS sandbox; no unsandboxed fallback");
    }
    let mut command = Command::new(SANDBOX_EXEC);
    command.args(["-p", REVIEW_SANDBOX_PROFILE, binary]);
    Ok(command)
}

/// Names still resolve: the C library asks the name servers itself when it
/// cannot reach the local resolver socket.
#[cfg(target_os = "linux")]
fn review_command(binary: &str) -> Result<Command, &'static str> {
    let mut command = Command::new(binary);
    crate::platform::fence::fence(command.as_std_mut());
    Ok(command)
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn review_command(_binary: &str) -> Result<Command, &'static str> {
    Err("native review observer has no sandbox on this system; no unsandboxed fallback")
}

async fn run_command(
    options: OneShotOptions,
    mut command: Command,
) -> Result<OneShotResult, String> {
    let failed = |error: String| {
        Ok(OneShotResult::failure(
            OneShotOutcome::SpawnFailed,
            None,
            error,
        ))
    };
    if !is_directory(&options.cwd) {
        return failed(format!("cwd is not a directory: {}", options.cwd));
    }
    command
        .args(harness_args(&options.profile))
        .current_dir(&options.cwd)
        .env_clear()
        .envs(options.env.iter().map(|(key, value)| (key, value)))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    native::detach_session(command.as_std_mut());
    let mut child = match crate::exec::spawn(&mut command).await {
        Ok(child) => child,
        Err(error) => {
            let text = errno::code_name(&error).map_or_else(
                || error.to_string(),
                |code| format!("spawn {} {code}", options.binary),
            );
            return failed(format!("cannot start {}: {text}", options.binary));
        }
    };
    let Some(pid) = child.id().map(|pid| pid as i32) else {
        return failed(format!("cannot start {}: no pid", options.binary));
    };
    let tracker = Rc::new(Tracker::new(Rc::clone(&options.scanner.table), pid));
    if tracker.root_started_at_ms().is_none() {
        let _ = native::kill(-pid, libc::SIGKILL);
        let _ = child.wait().await;
        return failed("cannot read the harness process".to_string());
    }
    if let Some(on_spawn) = &options.on_spawn
        && let Err(error) = on_spawn(&tracker)
    {
        tracker.signal(libc::SIGKILL);
        let _ = child.wait().await;
        return Err(error);
    }

    let mut stopper = Stopper {
        tracker: Rc::clone(&tracker),
        exited: Rc::new(Cell::new(false)),
        aborted: None,
        killing: None,
    };
    let untrack = options.scanner.add(Rc::clone(&tracker));
    let signal = options.signal.clone();
    let mut abort_pending = signal.is_some();
    let timeout = sleep(Duration::from_millis(options.timeout_ms));
    tokio::pin!(timeout);
    let mut timeout_pending = true;

    let (Some(stdin), Some(mut stdout), Some(mut stderr)) =
        (child.stdin.take(), child.stdout.take(), child.stderr.take())
    else {
        tracker.signal(libc::SIGKILL);
        return failed("cannot read the harness process".to_string());
    };
    let prompt = options.prompt.clone();
    let mut writing: Pending = Some(Box::pin(async move {
        let mut stdin = stdin;
        let _ = stdin.write_all(prompt.as_bytes()).await;
    }));

    let mut chunks: Vec<u8> = Vec::new();
    let mut line_buf: Vec<u8> = Vec::new();
    let mut stdout_bytes = 0usize;
    let mut stderr_tail: Vec<u8> = Vec::new();
    let (mut out_open, mut err_open) = (true, true);
    let mut exit_status: Option<io::Result<std::process::ExitStatus>> = None;
    let mut drain: Option<Instant> = None;
    let mut out_chunk = vec![0u8; 64 * 1024];
    let mut err_chunk = vec![0u8; 64 * 1024];

    while exit_status.is_none() || out_open || err_open {
        tokio::select! {
            biased;
            () = async {
                match &signal {
                    Some(signal) => signal.wait_aborted().await,
                    None => pending().await,
                }
            }, if abort_pending => {
                abort_pending = false;
                stopper.stop(OneShotOutcome::Interrupted, "interrupted".to_string());
            }
            () = &mut timeout, if timeout_pending => {
                timeout_pending = false;
                stopper.stop(
                    OneShotOutcome::Timeout,
                    format!("timed out after {} ms", options.timeout_ms),
                );
            }
            status = child.wait(), if exit_status.is_none() => {
                stopper.exited.set(true);
                tracker.signal(libc::SIGKILL);
                drain = Some(Instant::now() + Duration::from_millis(KILL_GRACE_MS));
                exit_status = Some(status);
            }
            () = drive(&mut writing), if writing.is_some() => {
                writing = None;
            }
            read = stdout.read(&mut out_chunk), if out_open => {
                match read {
                    Ok(read) if read > 0 => {
                        stdout_bytes += read;
                        if stdout_bytes > MAX_STDOUT_BYTES {
                            chunks.clear();
                            stopper.stop(
                                OneShotOutcome::OutputTooLarge,
                                format!("stdout exceeded {MAX_STDOUT_BYTES} bytes"),
                            );
                        } else if stopper.aborted.is_none() {
                            let slice = &out_chunk[..read];
                            chunks.extend_from_slice(slice);
                            if let Some(on_line) = &options.on_stdout_line {
                                line_buf.extend_from_slice(slice);
                                while let Some(pos) = line_buf.iter().position(|&b| b == b'\n') {
                                    let raw_line: Vec<u8> = line_buf.drain(..=pos).collect();
                                    if let Ok(text) = std::str::from_utf8(&raw_line) {
                                        let trimmed = text.trim();
                                        if !trimmed.is_empty() {
                                            on_line(trimmed);
                                        }
                                    }
                                }
                            }
                        }
                    }
                    _ => {
                        if let Some(on_line) = &options.on_stdout_line
                            && let Ok(text) = std::str::from_utf8(&line_buf)
                            && !text.trim().is_empty()
                        {
                            on_line(text.trim());
                        }
                        out_open = false;
                    }
                }
            }
            read = stderr.read(&mut err_chunk), if err_open => {
                match read {
                    Ok(read) if read > 0 => {
                        stderr_tail.extend_from_slice(&err_chunk[..read]);
                        if stderr_tail.len() > STDERR_TAIL_BYTES {
                            let cut = stderr_tail.len() - STDERR_TAIL_BYTES;
                            stderr_tail.drain(..cut);
                        }
                    }
                    _ => err_open = false,
                }
            }
            () = drive(&mut stopper.killing), if stopper.killing.is_some() => {
                stopper.killing = None;
            }
            () = async {
                match drain {
                    Some(at) => sleep_until(at).await,
                    None => pending().await,
                }
            }, if drain.is_some() => {
                drain = None;
                out_open = false;
                err_open = false;
            }
        }
    }
    drop(untrack);
    if let Some(killing) = stopper.killing.take() {
        killing.await;
    }
    tracker.signal(libc::SIGKILL);
    let (exit_code, exit_signal) = match &exit_status {
        Some(Ok(status)) => (status.code(), status.signal().map(errno::signal_name)),
        _ => (None, None),
    };
    if let Some((outcome, error)) = stopper.aborted {
        return Ok(OneShotResult::failure(outcome, exit_code, error));
    }
    let output = String::from_utf8_lossy(&chunks);
    let result = parse_harness_output(
        options.profile.kind,
        &HarnessExit {
            lines: output.split('\n').map(str::to_string).collect(),
            exit_code,
            signal: exit_signal,
            stderr_tail: String::from_utf8_lossy(&stderr_tail).into_owned(),
        },
    );
    Ok(match result {
        HarnessResult::Ok { text, usage } => OneShotResult {
            outcome: OneShotOutcome::Ok,
            exit_code,
            text: Some(text),
            usage,
            error: None,
        },
        HarnessResult::Failed { error } => {
            OneShotResult::failure(OneShotOutcome::Error, exit_code, error)
        }
    })
}
