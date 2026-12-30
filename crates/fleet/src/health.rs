//! Daemon health observations. Durations use Instant; completed calls belong
//! to their completion hour in UTC. Each layer has its own counters.
use crate::storage::db::{Storage, StorageError};
use crate::time::{Clock, now_ms};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::path::Path;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const HOUR_MS: i64 = 3_600_000;
pub const FLUSH_MS: u64 = 60_000;
const MAX_KEYS: usize = 256;
const MAX_BINARY_KEYS: usize = 32;
const RETENTION_MS: i64 = 30 * 24 * HOUR_MS;
pub(crate) const SLOW: Duration = Duration::from_secs(1);

type Log = Rc<dyn Fn(&str)>;

#[derive(Debug, Clone, Copy)]
pub enum Outcome {
    Ok,
    Failed,
    Timeout,
    Cancelled,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Counts {
    pub calls: i64,
    pub ok: i64,
    pub failed: i64,
    pub timeouts: i64,
    pub cancelled: i64,
    pub duration_us: i64,
    pub max_us: i64,
}

impl Counts {
    fn observe(&mut self, outcome: Outcome, duration: Duration) {
        self.calls += 1;
        match outcome {
            Outcome::Ok => self.ok += 1,
            Outcome::Failed => self.failed += 1,
            Outcome::Timeout => self.timeouts += 1,
            Outcome::Cancelled => self.cancelled += 1,
        }
        let us = i64::try_from(duration.as_micros()).unwrap_or(i64::MAX);
        self.duration_us = self.duration_us.saturating_add(us);
        self.max_us = self.max_us.max(us);
    }

    fn merge(&mut self, other: Self) {
        self.calls += other.calls;
        self.ok += other.ok;
        self.failed += other.failed;
        self.timeouts += other.timeouts;
        self.cancelled += other.cancelled;
        self.duration_us = self.duration_us.saturating_add(other.duration_us);
        self.max_us = self.max_us.max(other.max_us);
    }
}

type Buckets = BTreeMap<(i64, String), Counts>;

/// Only bounded aggregate data crosses threads. No recorder, clock closure,
/// logger or request data is retained by a process supervisor.
#[derive(Clone)]
pub struct CommandSpawnSink {
    buckets: Arc<Mutex<Buckets>>,
    key: String,
}

impl CommandSpawnSink {
    /// Call after each real Command::spawn(), with its monotonic elapsed time.
    /// Record even if the request that needed this process has been dropped.
    pub fn record(&self, outcome: Outcome, duration: Duration) {
        let at = match SystemTime::now().duration_since(UNIX_EPOCH) {
            Ok(time) => i64::try_from(time.as_millis()).unwrap_or(i64::MAX),
            Err(time) => -i64::try_from(time.duration().as_millis()).unwrap_or(i64::MAX),
        };
        self.record_at(outcome, duration, at);
    }

    fn record_at(&self, outcome: Outcome, duration: Duration, at: i64) {
        let mut buckets = self
            .buckets
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        buckets.retain(|(hour, _), _| *hour + HOUR_MS > at - RETENTION_MS);
        buckets
            .entry((at.div_euclid(HOUR_MS) * HOUR_MS, self.key.clone()))
            .or_default()
            .observe(outcome, duration);
    }
}

#[derive(Default)]
struct Pending {
    buckets: BTreeMap<(i64, String), Counts>,
    keys: BTreeSet<String>,
    binaries: BTreeSet<String>,
    slow_logged: BTreeMap<String, Instant>,
}

#[derive(Clone)]
pub struct Recorder {
    pending: Rc<RefCell<Pending>>,
    spawns: Arc<Mutex<Buckets>>,
    now: Rc<Clock>,
    log: Log,
}

impl std::fmt::Debug for Recorder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Recorder").finish_non_exhaustive()
    }
}

impl Default for Recorder {
    fn default() -> Self {
        Self::new(Rc::new(|_| {}), Rc::new(now_ms))
    }
}

impl Recorder {
    pub fn new(log: Log, now: Rc<Clock>) -> Self {
        Self {
            pending: Rc::default(),
            spawns: Arc::default(),
            now,
            log,
        }
    }

    fn key(&self, category: &str, name: &str, known: bool) -> String {
        let valid = known
            && !name.is_empty()
            && name.len() <= 64
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b));
        if !valid {
            return format!("{category}.other");
        }
        let key = format!("{category}.{name}");
        let mut pending = self.pending.borrow_mut();
        if !pending.keys.contains(&key)
            && (pending.keys.len() >= MAX_KEYS
                || (category == "command" && pending.binaries.len() >= MAX_BINARY_KEYS))
        {
            return format!("{category}.other");
        }
        if category == "command" {
            pending.binaries.insert(name.to_string());
        }
        pending.keys.insert(key.clone());
        key
    }

    pub(crate) fn retain_keys(&self, keys: &[String]) {
        for key in keys {
            if let Some((category, name)) = key.split_once('.')
                && matches!(
                    category,
                    "host" | "command" | "socket" | "board" | "runtime"
                )
                && name != "other"
            {
                let name = if category == "command" {
                    name.strip_suffix(".spawn").unwrap_or(name)
                } else {
                    name
                };
                if name != "other" {
                    self.key(category, name, true);
                }
            }
        }
    }

    fn start(&self, key: String) -> Span {
        Span {
            recorder: self.clone(),
            key,
            started: Instant::now(),
            waited: waited(),
            outcome: Outcome::Cancelled,
        }
    }

    fn command_key(&self, binary: &str) -> String {
        let name = Path::new(binary)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("");
        // Reserve the suffix so complete-command and spawn-only durations cannot collide.
        self.key("command", name, !name.ends_with(".spawn"))
    }

    pub fn command(&self, binary: &str) -> Span {
        self.start(self.command_key(binary))
    }

    pub fn command_spawn_sink(&self, binary: &str) -> CommandSpawnSink {
        CommandSpawnSink {
            buckets: Arc::clone(&self.spawns),
            key: format!("{}.spawn", self.command_key(binary)),
        }
    }

    pub fn host(&self, method: &str) -> Span {
        let known = matches!(
            method,
            "server.status"
                | "terminal.get"
                | "terminal.list"
                | "terminal.run"
                | "terminal.send"
                | "terminal.read"
                | "terminal.keys"
                | "terminal.label"
                | "terminal.kill"
                | "terminal.rm"
                | "agent.focus"
        );
        self.start(self.key("host", method, known))
    }

    pub(crate) fn board(&self, phase: &str) -> Span {
        let known = matches!(
            phase,
            "sessions" | "pane_states" | "threads" | "activity_signals" | "progress" | "rest"
        );
        self.start(self.key("board", phase, known))
    }

    pub fn socket(&self, method: &str, known: bool) -> Span {
        self.start(self.key("socket", method, known))
    }

    pub(crate) fn board_elapsed(&self, phase: &str, duration: Duration, outcome: Outcome) {
        let key = self.key("board", phase, true);
        self.record(&key, outcome, duration);
    }

    /// The wait for a process scan that started after a socket request.
    pub fn caller_scan(&self) -> Span {
        self.start(self.key("runtime", "caller_scan", true))
    }

    pub(crate) fn loop_delay(&self, delay: Duration) {
        let outcome = if delay >= SLOW {
            Outcome::Timeout
        } else {
            Outcome::Ok
        };
        self.record("runtime.loop_delay", outcome, delay);
    }

    fn record(&self, key: &str, outcome: Outcome, duration: Duration) {
        let now = (self.now)();
        let mut pending = self.pending.borrow_mut();
        pending
            .buckets
            .retain(|(hour, _), _| *hour + HOUR_MS > now - RETENTION_MS);
        let counts = pending
            .buckets
            .entry((now.div_euclid(HOUR_MS) * HOUR_MS, key.to_string()))
            .or_default();
        counts.observe(outcome, duration);
        let instant = Instant::now();
        let log = duration >= SLOW
            && pending.slow_logged.get(key).is_none_or(|last| {
                instant.duration_since(*last) >= Duration::from_millis(FLUSH_MS)
            });
        if log {
            pending.slow_logged.insert(key.to_string(), instant);
        }
        drop(pending);
        if log {
            (self.log)(&format!(
                "health: slow {key} {} ms {outcome:?}",
                duration.as_millis()
            ));
        }
    }

    /// Persistence is synchronous and transactional. Keep the exact pending
    /// batch on any failure; no task can append between commit and clear.
    pub(crate) fn flush(&self, storage: &Storage) -> Result<(), StorageError> {
        // Drain under the lock, then release it before SQLite can block.
        // New spawn observations enter a fresh batch while this batch commits.
        let spawns = std::mem::take(
            &mut *self
                .spawns
                .lock()
                .unwrap_or_else(|poison| poison.into_inner()),
        );
        let mut pending = self.pending.borrow_mut();
        for (key, counts) in spawns {
            pending.buckets.entry(key).or_default().merge(counts);
        }
        let cutoff = (self.now)() - RETENTION_MS;
        pending
            .buckets
            .retain(|(hour, _), _| *hour + HOUR_MS > cutoff);
        if pending.buckets.is_empty() {
            return Ok(());
        }
        storage.write_health(&pending.buckets)?;
        pending.buckets.clear();
        Ok(())
    }
}

tokio::task_local! {
    /// How long the call under way has waited on purpose.
    static WAITED: Cell<Duration>;
}

/// Runs a call whose waits on purpose are left out of its spans.
pub(crate) async fn call<T>(call: impl Future<Output = T>) -> T {
    WAITED.scope(Cell::default(), call).await
}

/// Awaits what a call is made to wait for, until `end` at the latest: an
/// answer, the next change. A wait for a turn behind other work is not one: it
/// tells that the daemon is busy, as does what comes after `end`.
pub(crate) async fn waiting<T>(end: tokio::time::Instant, awaited: impl Future<Output = T>) -> T {
    let _wait = Wait {
        from: Instant::now(),
        end: end.into_std(),
    };
    awaited.await
}

/// Counts a wait when it ends, or when a daemon that stops drops its call.
struct Wait {
    from: Instant,
    end: Instant,
}

impl Drop for Wait {
    fn drop(&mut self) {
        let end = self.end.min(Instant::now());
        let wait = end.saturating_duration_since(self.from);
        let _ = WAITED.try_with(|waited| waited.set(waited.get() + wait));
    }
}

fn waited() -> Duration {
    WAITED.try_with(Cell::get).unwrap_or_default()
}

pub struct Span {
    recorder: Recorder,
    key: String,
    started: Instant,
    waited: Duration,
    outcome: Outcome,
}

impl Span {
    pub fn finish(mut self, outcome: Outcome) {
        self.outcome = outcome;
    }
}

impl Drop for Span {
    fn drop(&mut self) {
        let waited = waited().saturating_sub(self.waited);
        let took = self.started.elapsed().saturating_sub(waited);
        self.recorder.record(&self.key, self.outcome, took);
    }
}

pub(crate) fn set_open_files_limit(
    health: &mut serde_json::Value,
    limit: std::io::Result<libc::rlim_t>,
) {
    match limit {
        Ok(soft) => health["openFilesLimit"] = serde_json::json!(soft),
        Err(error) => {
            health["openFilesLimit"] = serde_json::Value::Null;
            health["openFilesLimitError"] = serde_json::json!(error.to_string());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::open_storage;
    use std::cell::Cell;

    #[test]
    fn event_loop_delay_records_the_threshold_and_persists_the_largest_sample() {
        let log = Rc::new(RefCell::new(Vec::new()));
        let messages = Rc::clone(&log);
        let recorder = Recorder::new(
            Rc::new(move |message| messages.borrow_mut().push(message.to_string())),
            Rc::new(|| 0),
        );
        let dir = tempfile::tempdir().unwrap();
        let storage = open_storage(dir.path().join("fleet.sqlite")).unwrap();
        storage.set_health_recorder(recorder.clone()).unwrap();
        recorder.loop_delay(Duration::from_millis(5));
        recorder.loop_delay(Duration::from_millis(1_250));
        assert_eq!(log.borrow().len(), 1);
        assert!(log.borrow()[0].contains("runtime.loop_delay"));
        let (metrics, _) = storage
            .metrics("1970-01-01T00:00:00.000Z", "1970-01-01T00:00:00.001Z")
            .unwrap();
        let lag = &metrics["health"]["runtime"]["loop_delay"];
        assert_eq!(lag["calls"], 2);
        assert_eq!(lag["timeouts"], 1);
        assert_eq!(lag["maxMs"], 1_250.0);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_call_is_slow_only_beyond_what_it_is_made_to_wait_for() {
        let log = Rc::new(RefCell::new(Vec::new()));
        let messages = Rc::clone(&log);
        let recorder = Recorder::new(
            Rc::new(move |message| messages.borrow_mut().push(message.to_string())),
            Rc::new(|| 0),
        );
        let sleep = |ms| tokio::time::sleep(Duration::from_millis(ms));
        let one = |method, most, waits, works| {
            let recorder = &recorder;
            call(async move {
                let span = recorder.socket(method, true);
                let end = tokio::time::Instant::now() + Duration::from_millis(most);
                waiting(end, sleep(waits)).await;
                let command = recorder.command(method);
                sleep(works).await;
                command.finish(Outcome::Ok);
                span.finish(Outcome::Ok);
            })
        };
        let dropped = one("dropped", 9_000, 9_000, 0);
        let (dropped, ..) = tokio::join!(
            tokio::time::timeout(Duration::from_millis(1_100), dropped),
            one("waits", 1_100, 1_100, 1),
            one("works", 9_000, 1, 1_100),
            one("late", 1, 1_100, 0),
        );
        assert!(dropped.is_err());
        let log = log.borrow();
        let slow = |key: &str| {
            log.iter()
                .any(|line| line.contains(&format!("slow {key} ")))
        };
        assert!(slow("socket.works") && slow("command.works"), "{log:?}");
        assert!(slow("socket.late") && log.len() == 3, "{log:?}");
        let pending = recorder.pending.borrow();
        let ms = |key: &str| pending.buckets[&(0, key.to_string())].max_us / 1_000;
        assert!((1..1_000).contains(&ms("socket.waits")) && ms("command.waits") >= 1);
        assert!(ms("socket.dropped") < 1_000 && ms("socket.works") >= 1_100);
    }

    #[test]
    fn spawn_sink_keys_share_bounded_basename_admission() {
        let recorder = Recorder::default();
        for i in 0..1000 {
            recorder
                .command_spawn_sink(&format!("/private/hc{i}"))
                .record_at(Outcome::Ok, Duration::ZERO, 0);
        }
        assert_eq!(
            recorder.command_spawn_sink("/bin/hc.spawn").key,
            "command.other.spawn"
        );
        assert_eq!(recorder.command("/bin/hc.spawn").key, "command.other");
        assert_eq!(recorder.pending.borrow().binaries.len(), MAX_BINARY_KEYS);
        let spawns = recorder.spawns.lock().unwrap();
        assert_eq!(spawns.len(), MAX_BINARY_KEYS + 1);
        assert_eq!(spawns.values().map(|c| c.calls).sum::<i64>(), 1000);
    }

    #[test]
    fn spawn_buckets_keep_completion_hour_and_retry_drained_counts_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("health.sqlite");
        let storage = open_storage(&path).unwrap();
        let recorder = Recorder::new(Rc::new(|_| {}), Rc::new(|| HOUR_MS + 2));
        storage.set_health_recorder(recorder.clone()).unwrap();
        let sink = recorder.command_spawn_sink("/bin/hc");
        sink.record_at(Outcome::Ok, Duration::from_millis(2), HOUR_MS - 1);
        sink.record_at(Outcome::Failed, Duration::from_millis(8), HOUR_MS);
        let raw = rusqlite::Connection::open(&path).unwrap();
        raw.execute_batch("CREATE TRIGGER fail_spawn BEFORE INSERT ON health_buckets BEGIN SELECT RAISE(ABORT,'spawn flush failure'); END;").unwrap();
        assert!(storage.flush_health().is_err());
        assert!(recorder.spawns.lock().unwrap().is_empty());
        // A fresh observation after the failed drain must join the retained batch exactly once.
        sink.record_at(Outcome::Ok, Duration::from_millis(3), HOUR_MS + 1);
        raw.execute_batch("DROP TRIGGER fail_spawn").unwrap();
        storage.flush_health().unwrap();
        let left = storage
            .metrics(
                &crate::time::iso_string(HOUR_MS - 1),
                &crate::time::iso_string(HOUR_MS),
            )
            .unwrap()
            .0;
        assert_eq!(left["health"]["command"]["hc.spawn"]["calls"], 1);
        let right = storage
            .metrics(
                &crate::time::iso_string(HOUR_MS),
                &crate::time::iso_string(HOUR_MS + 1),
            )
            .unwrap()
            .0;
        let c = &right["health"]["command"]["hc.spawn"];
        assert_eq!(c["calls"], 2);
        assert_eq!(c["failed"], 1);
        assert_eq!(c["ok"], 1);
        assert_eq!(c["totalDurationMs"], 11.0);
        assert_eq!(c["maxMs"], 8.0);
        storage.flush_health().unwrap();
        assert_eq!(
            raw.query_row::<i64, _, _>("SELECT sum(calls) FROM health_buckets", [], |r| r.get(0))
                .unwrap(),
            3
        );
        // Final close must drain a supervisor observation without any host call or query.
        sink.record_at(Outcome::Ok, Duration::from_millis(1), HOUR_MS + 2);
        storage.close().unwrap();
        assert_eq!(
            raw.query_row::<i64, _, _>("SELECT sum(calls) FROM health_buckets", [], |r| r.get(0))
                .unwrap(),
            4
        );
    }

    #[test]
    fn registered_method_admission_is_bounded_too() {
        let recorder = Recorder::default();
        for i in 0..1000 {
            recorder
                .socket(&format!("known{i}"), true)
                .finish(Outcome::Ok);
        }
        let pending = recorder.pending.borrow();
        assert_eq!(pending.keys.len(), MAX_KEYS);
        assert_eq!(pending.buckets.len(), MAX_KEYS + 1);
    }

    #[test]
    fn unavailable_limit_stays_null_and_the_effective_value_is_preserved() {
        let mut health = serde_json::json!({});
        set_open_files_limit(&mut health, Err(std::io::Error::other("limit unavailable")));
        assert!(health["openFilesLimit"].is_null());
        assert_eq!(health["openFilesLimitError"], "limit unavailable");
        let mut health = serde_json::json!({});
        set_open_files_limit(&mut health, Ok(8192));
        assert_eq!(health["openFilesLimit"], 8192);
    }

    #[test]
    fn weighted_mean_uses_summed_durations_and_slow_logs_are_limited_per_key() {
        let logs = Rc::new(RefCell::new(Vec::new()));
        let lines = logs.clone();
        let at = Rc::new(Cell::new(0));
        let clock = at.clone();
        let recorder = Recorder::new(
            Rc::new(move |s| lines.borrow_mut().push(s.to_string())),
            Rc::new(move || clock.get()),
        );
        recorder.record("host.terminal.get", Outcome::Ok, Duration::from_secs(2));
        recorder.record(
            "host.terminal.get",
            Outcome::Timeout,
            Duration::from_secs(4),
        );
        assert_eq!(logs.borrow().len(), 1);
        recorder.pending.borrow_mut().slow_logged.insert(
            "host.terminal.get".into(),
            Instant::now() - Duration::from_secs(60),
        );
        at.set(HOUR_MS);
        recorder.record("host.terminal.get", Outcome::Failed, Duration::from_secs(6));
        recorder.record("socket.board", Outcome::Ok, Duration::from_secs(2));
        assert_eq!(logs.borrow().len(), 3);
        let dir = tempfile::tempdir().unwrap();
        let storage = open_storage(dir.path().join("health.sqlite")).unwrap();
        storage.set_health_recorder(recorder).unwrap();
        let m = storage
            .metrics(
                &crate::time::iso_string(0),
                &crate::time::iso_string(HOUR_MS + 1),
            )
            .unwrap()
            .0;
        let c = &m["health"]["host"]["terminal.get"];
        assert_eq!(c["calls"], 3);
        assert_eq!(c["meanMs"], 4000.0);
        assert_eq!(c["totalDurationMs"], 12000.0);
        assert_eq!(c["maxMs"], 6000.0);
    }
}
