//! The repositories Claude Code has not trusted yet, read for the owner on an
//! explicit gesture. It writes nothing, approves nothing and names no path.
//!
//! One binding is one project with one configured repository: a repository two
//! projects share counts twice. What could not be verified is counted, never
//! listed and never read as trusted.
use super::call_guard::contained;
use super::desktop_attention::{Cursor, Keys, hex, label};
use super::socket::{CallError, CallResult};
use crate::config::schema::{HarnessKind, ProjectCatalog, ProjectSpec};
use crate::harness::run::AbortSignal;
use crate::harness::trust_check::{Checked, check};
use crate::storage::db::{Storage, StorageError};
use crate::time::{Clock, now_ms};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tokio::sync::{Semaphore, oneshot};
use tokio::time::{Instant, timeout_at};

pub const METHOD: &str = "desktop-access";
const PAGE: usize = 100;
/// For the wait behind another read and the files together. The desktop adds
/// its connection and two caller scans to it.
const BUDGET: Duration = Duration::from_secs(3);

type Read = dyn Fn(&Path, &[String], &dyn Fn() -> bool) -> Option<Checked> + Send + Sync;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    epoch: String,
    instance: Option<String>,
    cursor: Option<String>,
    row: Option<Selection>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Selection {
    reference: String,
}

/// The rank of a repository in its project's configured list.
#[derive(Clone, Copy, Serialize)]
struct Rank {
    ordinal: usize,
    total: usize,
}

#[derive(Serialize)]
struct Row {
    reference: String,
    project: Option<String>,
    repository: Rank,
    actor: &'static str,
    state: &'static str,
    route: &'static str,
}

/// What a read depends on besides the files. Compared again after them.
struct Scope {
    epoch: String,
    live: Vec<String>,
    catalog: Option<Arc<[ProjectSpec]>>,
}

struct Binding {
    project: String,
    rank: Rank,
}

impl Scope {
    fn load(db: &Storage, projects: &ProjectCatalog) -> Result<Self, StorageError> {
        db.read_snapshot(|| {
            Ok(Self {
                epoch: db.journal_epoch()?,
                live: db.live_claude_projects()?,
                catalog: Some(projects.snapshot()),
            })
        })
    }

    fn same(&self, other: &Self) -> bool {
        self.epoch == other.epoch
            && self.live == other.live
            && ProjectCatalog::same_snapshot(&self.catalog, &other.catalog)
    }

    /// Every binding with its configured folder, then the live projects the
    /// configuration no longer has.
    fn bindings(&self) -> (Vec<Binding>, Vec<String>, Vec<&str>) {
        let mut specs: Vec<_> = self
            .catalog
            .iter()
            .flat_map(|specs| specs.iter())
            .filter(|spec| {
                spec.thread_harness.kind == HarnessKind::Claude
                    || self.live.binary_search(&spec.slug).is_ok()
            })
            .collect();
        specs.sort_by(|a, b| a.slug.cmp(&b.slug));
        let missing = self
            .live
            .iter()
            .map(String::as_str)
            .filter(|slug| !specs.iter().any(|spec| spec.slug == *slug))
            .collect();
        let (bindings, repos) = specs
            .iter()
            .flat_map(|spec| {
                spec.repos.iter().enumerate().map(|(at, repo)| {
                    let rank = Rank {
                        ordinal: at + 1,
                        total: spec.repos.len(),
                    };
                    let project = spec.slug.clone();
                    (Binding { project, rank }, repo.clone())
                })
            })
            .unzip();
        (bindings, repos, missing)
    }
}

/// What the worker ended with, or why it did not.
enum Outcome {
    Checked(Checked),
    Busy,
    TimedOut,
}

/// Tells the worker to stop at its next repository once nobody waits for it.
struct Stop(Arc<AtomicBool>);

impl Drop for Stop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

struct List {
    rows: Vec<Row>,
    fingerprint: String,
    recognized: bool,
    checked: usize,
    unresolved: usize,
}

pub struct DesktopAccess {
    storage: Rc<Storage>,
    projects: ProjectCatalog,
    file: PathBuf,
    keys: Keys,
    clock: Box<Clock>,
    budget: Duration,
    read: Arc<Read>,
    /// One read at a time. Its thread keeps the permit until it really ends,
    /// so a stuck mount costs one thread and nothing else.
    worker: Arc<Semaphore>,
}

fn invalid() -> CallError {
    CallError::range("invalid access request")
}

fn state(name: &str) -> Value {
    json!({"version":1,"state":name})
}

impl DesktopAccess {
    pub fn new(storage: Rc<Storage>, projects: ProjectCatalog, file: PathBuf) -> Self {
        Self {
            storage,
            projects,
            file,
            keys: Keys::default(),
            clock: Box::new(now_ms),
            budget: BUDGET,
            read: Arc::new(check),
            worker: Arc::new(Semaphore::new(1)),
        }
    }

    /// Runs the blocking read on a thread of its own: neither the runtime nor
    /// a daemon shutdown ever waits for it.
    async fn observe(&self, repos: Vec<String>) -> CallResult<Outcome> {
        let failed = || CallError::other("the access check failed");
        let deadline = Instant::now() + self.budget;
        let admission = Arc::clone(&self.worker).acquire_owned();
        let Ok(permit) = timeout_at(deadline, admission).await else {
            return Ok(Outcome::Busy);
        };
        let permit = permit.map_err(|_| failed())?;
        let stop = Stop(Arc::default());
        let stopped = Arc::clone(&stop.0);
        let (read, file) = (Arc::clone(&self.read), self.file.clone());
        let (sender, receiver) = oneshot::channel();
        std::thread::Builder::new()
            .name("access-check".into())
            .spawn(move || {
                let checked = contained(METHOD, || {
                    read(&file, &repos, &|| stopped.load(Ordering::Relaxed))
                });
                drop(permit);
                let _ = sender.send(checked.flatten());
            })
            .map_err(|_| failed())?;
        match timeout_at(deadline, receiver).await {
            Err(_) => Ok(Outcome::TimedOut),
            Ok(Ok(Some(checked))) => Ok(Outcome::Checked(checked)),
            Ok(_) => Err(failed()),
        }
    }

    fn list(&self, scope: &Scope, checked: Checked) -> List {
        let (bindings, repos, missing) = scope.bindings();
        let (mut rows, mut facts) = (Vec::new(), Vec::new());
        let (mut seen, mut unresolved) = (0, missing.len());
        for ((binding, repo), found) in bindings.iter().zip(&repos).zip(checked.repos) {
            let Binding { project, rank } = binding;
            let root = found.as_ref().map(|found| &found.root);
            let identity = json!([project, repo, rank.ordinal, rank.total, root]);
            let reference = self.keys.seal("row", &identity);
            facts.push(json!([
                reference,
                found.as_ref().map(|found| found.trusted)
            ]));
            match found {
                None => unresolved += 1,
                Some(found) => {
                    seen += 1;
                    if !found.trusted {
                        rows.push(Row {
                            reference,
                            project: label(Some(project)),
                            repository: *rank,
                            actor: "owner",
                            state: "notTrusted",
                            route: "ownerTerminal",
                        });
                    }
                }
            }
        }
        let whole = json!([checked.recognized, facts, missing]);
        List {
            rows,
            fingerprint: self.keys.seal("list", &whole),
            recognized: checked.recognized,
            checked: seen,
            unresolved,
        }
    }

    fn page(&self, epoch: &str, list: List, at: i64, from: Option<&Cursor>) -> Value {
        let rows = &list.rows;
        if from.is_some_and(|c| c.fingerprint != list.fingerprint || c.position >= rows.len()) {
            return state("stale");
        }
        let start = from.map_or(0, |c| c.position);
        let end = rows.len().min(start + PAGE);
        let next = (end < rows.len()).then(|| {
            let cursor = Cursor {
                at,
                position: end,
                fingerprint: list.fingerprint,
            };
            self.keys.issue(epoch, &cursor)
        });
        json!({
            "version":1, "state":"page", "instance":self.keys.instance, "epoch":epoch, "at":at,
            "source":if list.recognized { "read" } else { "unresolved" },
            "counts":{
                "checked":list.checked,
                "notTrusted":rows.len(),
                "unresolved":list.unresolved,
            },
            "observed":end, "omitted":rows.len() - end, "rows":rows[start..end], "next":next,
        })
    }

    pub async fn call(
        self: Rc<Self>,
        input: Option<Value>,
        signal: Rc<AbortSignal>,
    ) -> CallResult<Value> {
        let req: Request =
            serde_json::from_value(input.unwrap_or_default()).map_err(|_| invalid())?;
        let shaped = req.epoch.len() <= 128
            && req.instance.as_ref().is_none_or(|id| hex(id, 32))
            && req.row.as_ref().is_none_or(|r| hex(&r.reference, 64))
            && match (&req.instance, &req.cursor, &req.row) {
                (None, None, None) => true,
                (Some(_), cursor, row) => cursor.is_some() != row.is_some(),
                _ => false,
            };
        if !shaped {
            return Err(invalid());
        }
        let at = (self.clock)();
        let scope = Scope::load(&self.storage, &self.projects)?;
        let foreign = |id: &String| *id != self.keys.instance;
        if req.instance.as_ref().is_some_and(foreign) || scope.epoch != req.epoch {
            return Ok(state("stale"));
        }
        let cursor = match &req.cursor {
            Some(text) => Some(self.keys.open(&req.epoch, text).ok_or_else(invalid)?),
            None => None,
        };
        if cursor.as_ref().is_some_and(|c| c.expired(at)) {
            return Ok(state("stale"));
        }
        let checked = tokio::select! {
            biased;
            () = signal.wait_aborted() => return Err(CallError::other("access check cancelled")),
            outcome = self.observe(scope.bindings().1) => match outcome? {
                Outcome::Checked(checked) => checked,
                Outcome::Busy => return Ok(state("busy")),
                Outcome::TimedOut => return Ok(state("timedOut")),
            },
        };
        // The files were read for the scope above. Anything else is stale.
        if !scope.same(&Scope::load(&self.storage, &self.projects)?)
            || cursor.as_ref().is_some_and(|c| c.expired((self.clock)()))
        {
            return Ok(state("stale"));
        }
        let list = self.list(&scope, checked);
        let Some(wanted) = &req.row else {
            let at = cursor.as_ref().map_or(at, |c| c.at);
            return Ok(self.page(&req.epoch, list, at, cursor.as_ref()));
        };
        let chosen = list.rows.iter().find(|r| r.reference == wanted.reference);
        Ok(match chosen {
            Some(row) => json!({
                "version":1, "state":"selected", "instance":self.keys.instance,
                "epoch":req.epoch, "at":at, "row":row,
            }),
            None => state("stale"),
        })
    }
}

#[cfg(test)]
mod tests;
