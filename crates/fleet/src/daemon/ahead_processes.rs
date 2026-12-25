use super::ahead_sandbox::Sandbox;
use crate::harness::command::{self, Exit, Options};
use crate::harness::run::{AbortSignal, ProcessScanner, Snapshot, Subscription, Tracker};
use crate::ids::uuid_v4;
use crate::peer::native::{self, ProcessTable};
use crate::storage::db::{AheadProcess, Storage, StorageError};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::time::Duration;

const MAX_BYTES: usize = 1024 * 1024;

struct Active {
    lease: String,
    tag: String,
    tracker: Rc<Tracker>,
    persisted: std::collections::HashMap<i32, (f64, i32)>,
}

/// The same registry supplies caller classification and durable crash recovery.
pub struct ShadowProcesses {
    storage: Rc<Storage>,
    table: Rc<dyn ProcessTable>,
    scanner: Rc<ProcessScanner>,
    active: RefCell<Vec<Active>>,
    listener: RefCell<Option<Subscription>>,
    fatal: Rc<dyn Fn(&StorageError)>,
}

struct Lease {
    registry: Weak<ShadowProcesses>,
    id: String,
}
impl Drop for Lease {
    fn drop(&mut self) {
        if let Some(registry) = self.registry.upgrade() {
            registry
                .active
                .borrow_mut()
                .retain(|active| active.lease != self.id);
            match registry.storage.ahead_processes() {
                Ok(rows) => {
                    for row in rows.into_iter().filter(|row| row.lease == self.id) {
                        if registry
                            .table
                            .process_info(row.pid)
                            .is_none_or(|info| info.started_at_ms != row.started)
                            && let Err(error) = registry.storage.clear_ahead_process(
                                &row.lease,
                                row.pid,
                                row.started,
                            )
                        {
                            (registry.fatal)(&error);
                        }
                    }
                }
                Err(error) => (registry.fatal)(&error),
            }
        }
    }
}

impl ShadowProcesses {
    pub fn new(
        storage: Rc<Storage>,
        table: Rc<dyn ProcessTable>,
        fatal: Rc<dyn Fn(&StorageError)>,
    ) -> Rc<Self> {
        let scanner = ProcessScanner::new(Rc::clone(&table));
        Self::with_scanner(storage, table, scanner, fatal)
    }

    pub fn with_scanner(
        storage: Rc<Storage>,
        table: Rc<dyn ProcessTable>,
        scanner: Rc<ProcessScanner>,
        fatal: Rc<dyn Fn(&StorageError)>,
    ) -> Rc<Self> {
        let registry = Rc::new(Self {
            storage,
            scanner,
            table,
            active: RefCell::new(Vec::new()),
            listener: RefCell::new(None),
            fatal,
        });
        let weak = Rc::downgrade(&registry);
        *registry.listener.borrow_mut() =
            Some(registry.scanner.on_scan(Rc::new(move |snapshot| {
                if let Some(registry) = weak.upgrade()
                    && let Err(error) = registry.persist(snapshot)
                {
                    (registry.fatal)(&error);
                }
            })));
        registry
    }

    pub(super) fn persist(&self, snapshot: &Snapshot) -> Result<(), StorageError> {
        for active in self.active.borrow_mut().iter_mut() {
            for (&pid, info) in snapshot {
                let identity = (info.started_at_ms, info.pgid);
                if active.tracker.matches_group(pid, info)
                    && active.persisted.get(&pid) != Some(&identity)
                {
                    self.storage.record_ahead_process(&AheadProcess {
                        lease: active.lease.clone(),
                        tag: active.tag.clone(),
                        pid,
                        started: info.started_at_ms,
                        pgid: info.pgid,
                    })?;
                    active.persisted.insert(pid, identity);
                }
            }
        }
        Ok(())
    }

    pub fn find(&self, pid: i32, info: &native::ProcessInfo) -> Option<String> {
        let started = info.started_at_ms;
        for active in self.active.borrow().iter() {
            if active.tracker.matches(pid, started) || info.pgid == active.tracker.root() {
                return Some(active.tag.clone());
            }
        }
        match self.storage.ahead_processes() {
            Ok(rows) => rows
                .into_iter()
                .find(|row| {
                    row.pid == pid && row.started == started
                        || info.pgid == row.pgid
                            && self
                                .table
                                .process_info(row.pid)
                                .is_some_and(|root| root.started_at_ms == row.started)
                })
                .map(|row| row.tag),
            Err(error) => {
                (self.fatal)(&error);
                Some("shadow identity unavailable".into())
            }
        }
    }

    /// Only reaps durable, birth-matched processes. Active commands are never swept.
    pub async fn recover(&self) -> Result<bool, StorageError> {
        let rows = self.storage.ahead_processes()?;
        let active: Vec<_> = self
            .active
            .borrow()
            .iter()
            .map(|entry| entry.lease.clone())
            .collect();
        let stale: Vec<_> = rows
            .into_iter()
            .filter(|row| !active.contains(&row.lease))
            .collect();
        for row in &stale {
            if let Some(info) = self.table.process_info(row.pid)
                && info.started_at_ms == row.started
            {
                if info.pgid == row.pgid && row.pgid > 1 {
                    let _ = native::kill(-row.pgid, libc::SIGKILL);
                }
                let _ = native::kill(row.pid, libc::SIGKILL);
            }
        }
        let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
        loop {
            let mut remaining = false;
            for row in &stale {
                if self
                    .table
                    .process_info(row.pid)
                    .is_some_and(|info| info.started_at_ms == row.started)
                {
                    remaining = true;
                } else {
                    self.storage
                        .clear_ahead_process(&row.lease, row.pid, row.started)?;
                }
            }
            if !remaining {
                return Ok(true);
            }
            if tokio::time::Instant::now() >= deadline {
                return Ok(false);
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn run(
        self: &Rc<Self>,
        tag: &str,
        binary: String,
        args: Vec<String>,
        cwd: PathBuf,
        env: Vec<(String, String)>,
        input: Option<Vec<u8>>,
        timeout_ms: u64,
        signal: Rc<AbortSignal>,
    ) -> Result<Exit, String> {
        self.track(
            tag,
            Options {
                binary,
                args,
                cwd,
                env,
                input,
                timeout_ms,
                max_bytes: MAX_BYTES,
                signal,
                fence: None,
                table: Rc::clone(&self.table),
                scanner: Rc::clone(&self.scanner),
                on_spawn: Box::new(|_| Ok(())),
            },
        )
        .await
    }

    /// Runs `command` in the work folder of `sandbox`, held to what it allows.
    pub async fn run_in(
        self: &Rc<Self>,
        tag: &str,
        sandbox: &Sandbox,
        command: &[String],
        timeout_ms: u64,
        signal: Rc<AbortSignal>,
    ) -> Result<Exit, String> {
        let launch = sandbox.launch(command)?;
        self.track(
            tag,
            Options {
                binary: launch.binary.into(),
                args: launch.args.clone(),
                cwd: sandbox.work.clone(),
                env: sandbox.env(),
                input: None,
                timeout_ms,
                max_bytes: MAX_BYTES,
                signal,
                fence: launch.fence,
                table: Rc::clone(&self.table),
                scanner: Rc::clone(&self.scanner),
                on_spawn: Box::new(|_| Ok(())),
            },
        )
        .await
    }

    async fn track(self: &Rc<Self>, tag: &str, options: Options) -> Result<Exit, String> {
        let lease = uuid_v4();
        let held = Rc::new(RefCell::new(None));
        let slot = Rc::clone(&held);
        let registry = Rc::clone(self);
        let tag = tag.to_string();
        let result = command::run(Options {
            on_spawn: Box::new(move |tracker| {
                registry.active.borrow_mut().push(Active {
                    lease: lease.clone(),
                    tag: tag.clone(),
                    tracker: Rc::clone(tracker),
                    persisted: Default::default(),
                });
                *slot.borrow_mut() = Some(Lease {
                    registry: Rc::downgrade(&registry),
                    id: lease.clone(),
                });
                let pid = tracker.root();
                if let Some(info) = registry.table.process_info(pid)
                    && let Err(error) = registry.persist(&Snapshot::from([(pid, info)]))
                {
                    (registry.fatal)(&error);
                    return Err(error.message().into());
                }
                Ok(())
            }),
            ..options
        })
        .await;
        drop(held);
        result
    }
}

#[cfg(test)]
#[test]
fn persistence_skips_unchanged_identities_and_updates_changed_groups() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fleet.sqlite");
    let storage = Rc::new(crate::database::open_storage(&path).unwrap());
    let table: Rc<dyn ProcessTable> = Rc::new(native::load_native());
    let registry = ShadowProcesses::new(storage.clone(), table.clone(), Rc::new(|_| panic!()));
    let pid = std::process::id() as i32;
    let mut info = table.process_info(pid).unwrap();
    registry.active.borrow_mut().push(Active {
        lease: "lease".into(),
        tag: "tag".into(),
        tracker: Rc::new(Tracker::new(table, pid)),
        persisted: Default::default(),
    });
    registry.persist(&Snapshot::from([(pid, info)])).unwrap();
    let db = rusqlite::Connection::open(path).unwrap();
    db.execute_batch(
        "CREATE TRIGGER reject_repeat BEFORE INSERT ON ahead_processes
        WHEN EXISTS (SELECT 1 FROM ahead_processes WHERE pgid = NEW.pgid)
        BEGIN SELECT RAISE(ABORT, 'redundant insert'); END",
    )
    .unwrap();
    registry.persist(&Snapshot::from([(pid, info)])).unwrap();
    let current = info;
    info.pgid += 1;
    registry.persist(&Snapshot::from([(pid, info)])).unwrap();
    assert_eq!(storage.ahead_processes().unwrap()[0].pgid, current.pgid);
    registry.active.borrow()[0]
        .tracker
        .scan(Some(&Snapshot::from([(pid, info)])));
    registry.persist(&Snapshot::from([(pid, info)])).unwrap();
    assert_eq!(storage.ahead_processes().unwrap()[0].pgid, info.pgid);
}
