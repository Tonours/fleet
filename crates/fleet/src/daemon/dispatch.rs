//! The hub of a balancer (`[balancer]`): sends a plain thread start of the
//! owner to the machine fit for it, then follows that thread. A start runs
//! once: it goes elsewhere only when its machine refused it, or settled that it
//! never will.

use super::asks::{Params, record, text};
use super::call_guard::named_loop;
use super::machine::{Machine, READ, SETTLE, SETTLE_MAX, START, START_FIELDS};
use super::machine_link::{LinkError, Links, SSH};
use super::placement::{Ask, Place, Reading, place};
use super::slack::quiet::in_quiet;
use super::socket::{CallError, CallResult};
use super::threads::{Threads, dispatch_id, github_origin};
use super::views::Views;
use crate::config::schema::{Balancer, Machine as Declared, ProjectCatalog};
use crate::exec::join_all;
use crate::host::load::Load;
use crate::peer::caller::Caller;
use crate::storage::db::{
    DispatchRecord, DispatchState, NewDispatch, Storage, ThreadKind, ThreadState,
};
use crate::time::now_ms;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;
use tokio::sync::{Mutex, Notify};
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep, sleep_until, timeout};

const HUB: &str = "hub";
const MAX_PROBE_DELAY: Duration = Duration::from_secs(60);

/// The waits of a start. They fit the 300 s of `fleet thread start` with the
/// 90 s that a session may take to open here in the end.
#[derive(Debug, Clone, Copy)]
pub struct Pace {
    pub read: Duration,
    pub start: Duration,
    pub poll: Duration,
    pub confirm: Duration,
    pub sweep: Duration,
}

impl Default for Pace {
    fn default() -> Self {
        Self {
            read: Duration::from_secs(2),
            start: Duration::from_secs(120),
            poll: Duration::from_secs(5),
            confirm: Duration::from_secs(60),
            sweep: Duration::from_secs(30),
        }
    }
}

pub struct DispatcherDeps {
    pub settings: Balancer,
    pub threads: Rc<Threads>,
    pub storage: Rc<Storage>,
    pub projects: ProjectCatalog,
    pub git: String,
    pub here: Rc<Machine>,
    pub log: Rc<dyn Fn(&str)>,
    pub ssh: Option<PathBuf>,
    pub pace: Pace,
    /// The minute of the day in the timezone of the settings.
    pub minute: Rc<dyn Fn() -> u16>,
}

pub struct Dispatcher {
    pub(super) deps: DispatcherDeps,
    pub(super) views: Views,
    pub(super) links: Links,
    /// One start is placed at a time, so the next one counts it.
    placing: Mutex<()>,
    /// The dispatches whose start still runs here: the sweep leaves them.
    in_hand: RefCell<BTreeSet<String>>,
    /// The machines that did not answer the last sweep, logged once.
    silent: RefCell<BTreeSet<String>>,
    /// One placement read state per configured machine, in the same order.
    placement_reads: Vec<MissedReadings>,
}

#[derive(Default)]
struct MissedReadings {
    pending: RefCell<BTreeMap<String, Retry>>,
    wake: Notify,
}

struct Retry {
    due: Instant,
    delay: Duration,
}

#[derive(PartialEq, Eq)]
enum ProbeResult {
    Answered,
    Missed,
    Deferred,
}

impl MissedReadings {
    fn contains(&self, project: &str) -> bool {
        self.pending.borrow().contains_key(project)
    }

    fn miss(&self, project: &str, first: Duration) {
        self.pending.borrow_mut().insert(
            project.to_string(),
            Retry {
                due: Instant::now() + first,
                delay: first,
            },
        );
        self.wake.notify_one();
    }

    fn record_error(&self, project: &str, first: Duration, error: &LinkError) {
        if matches!(error, LinkError::NotSent(_) | LinkError::Unknown(_)) {
            self.miss(project, first);
        }
    }

    async fn watch(&self, mut probe: impl AsyncFnMut(&str) -> ProbeResult) {
        loop {
            let next = self
                .pending
                .borrow()
                .iter()
                .min_by_key(|(_, retry)| retry.due)
                .map(|(project, retry)| (project.clone(), retry.due));
            let Some((project, due)) = next else {
                self.wake.notified().await;
                continue;
            };
            tokio::select! {
                () = self.wake.notified() => continue,
                () = sleep_until(due) => {}
            }
            let result = probe(&project).await;
            let mut pending = self.pending.borrow_mut();
            if result == ProbeResult::Answered {
                pending.remove(&project);
            } else if let Some(retry) = pending.get_mut(&project) {
                if result == ProbeResult::Missed {
                    retry.delay = (retry.delay * 2).min(MAX_PROBE_DELAY);
                }
                retry.due = Instant::now() + retry.delay;
            }
        }
    }
}

/// A start that may leave this machine.
struct Wanted {
    fields: Params,
    /// The same, with the relay of the project when the start takes it.
    sent: Params,
    project: String,
    slug: String,
    /// `owner/name`, and its checkout here.
    repo: String,
    checkout: String,
    branch: Option<String>,
}

struct Sent<'a> {
    dispatch: NewDispatch,
    _hand: Hand<'a>,
}

struct Hand<'a> {
    held: &'a RefCell<BTreeSet<String>>,
    id: String,
}

impl Drop for Hand<'_> {
    fn drop(&mut self) {
        self.held.borrow_mut().remove(&self.id);
    }
}

impl Dispatcher {
    pub fn new(deps: DispatcherDeps) -> Rc<Self> {
        let keep = deps.ssh.is_none();
        Self::with_links(deps, keep)
    }

    pub(super) fn with_links(deps: DispatcherDeps, keep: bool) -> Rc<Self> {
        let placement_reads = deps
            .settings
            .machines
            .iter()
            .map(|_| MissedReadings::default())
            .collect();
        let aliases = deps
            .settings
            .machines
            .iter()
            .filter(|_| deps.settings.enabled && keep)
            .map(|machine| (machine.ssh.clone(), machine.hours));
        Rc::new(Self {
            links: Links::scheduled(
                deps.ssh.clone().unwrap_or_else(|| SSH.into()),
                aliases,
                Rc::clone(&deps.minute),
            ),
            deps,
            views: Views::default(),
            placing: Mutex::new(()),
            in_hand: RefCell::default(),
            silent: RefCell::default(),
            placement_reads,
        })
    }

    /// `thread-start`: on the machine the balancer picks, else as without one.
    pub async fn start(&self, caller: &Caller, params: Option<&Value>) -> CallResult<Value> {
        if let Some(wanted) = self.wanted(caller, params).await?
            && let Some(sent) = self.place(&wanted).await?
        {
            return self.deliver(&sent.dispatch, wanted).await;
        }
        self.deps.threads.start_routed(caller, params).await
    }

    /// The start when it may leave this machine. One that this machine would
    /// refuse stays, and gets its refusal. So does a discussion: it starts
    /// threads, which a placed one can't.
    async fn wanted(&self, caller: &Caller, params: Option<&Value>) -> CallResult<Option<Wanted>> {
        let deps = &self.deps;
        if !deps.settings.enabled || !matches!(caller, Caller::Owner) {
            return Ok(None);
        }
        let Ok(fields) = record(params) else {
            return Ok(None);
        };
        if fields
            .keys()
            .any(|key| !START_FIELDS.contains(&key.as_str()))
            || fields.get("discussion") == Some(&Value::Bool(true))
        {
            return Ok(None);
        }
        let (Ok(project), Ok(slug)) = (text(&fields, "project"), text(&fields, "slug")) else {
            return Ok(None);
        };
        let Some(spec) = deps.projects.get(&project) else {
            return Ok(None);
        };
        let sent = Threads::with_relay(&spec, &fields);
        if !deps.threads.plain_start(&spec, &sent, &slug)
            || deps.threads.check_start(fields.clone()).await.is_err()
        {
            return Ok(None);
        }
        let named = |key: &str| fields.get(key).and_then(Value::as_str).map(str::to_string);
        let Some(checkout) = named("repo").or(spec.repos.first().cloned()) else {
            return Ok(None);
        };
        let Some(repo) = github_origin(&deps.git, &checkout).await else {
            return Ok(None);
        };
        let wanted = Wanted {
            branch: named("branch"),
            fields,
            sent,
            project,
            slug,
            repo,
            checkout,
        };
        Ok(self.branch_leaves(&wanted).await?.then_some(wanted))
    }

    /// Whether the branch the start names, if any, is new to this machine. One
    /// that exists here, or whose work another machine pushed, goes on here.
    async fn branch_leaves(&self, wanted: &Wanted) -> CallResult<bool> {
        let Some(branch) = &wanted.branch else {
            return Ok(true);
        };
        let (threads, repo) = (&self.deps.threads, Some(wanted.repo.as_str()));
        threads.new_branch(&wanted.checkout, repo, branch).await
    }

    /// Picks the machine and records the dispatch, or `None` to start here.
    async fn place(&self, wanted: &Wanted) -> CallResult<Option<Sent<'_>>> {
        let deps = &self.deps;
        let _turn = self.placing.lock().await;
        // Before the readings: a start that lands during them counts in one at least.
        let mut leaving = deps.storage.open_dispatches()?;
        leaving.retain(|dispatch| dispatch.state == DispatchState::Sent);
        let minute = (deps.minute)();
        let hub = async {
            if deps.settings.threads == Some(0) {
                return None;
            }
            let reading = deps.here.reading(HUB, &wanted.project);
            Some(timeout(deps.pace.read, reading).await)
        };
        let (hub, workers) = tokio::join!(
            hub,
            join_all(
                self.machines()
                    .filter(|(machine, read)| {
                        takes_starts(machine, minute) && !read.contains(&wanted.project)
                    })
                    .map(|(machine, read)| self.reading(machine, read, &wanted.project))
                    .collect()
            ),
        );
        let hub = match hub {
            None => None,
            Some(Ok(Ok(hub))) => Some(hub),
            Some(Ok(Err(error))) => {
                self.log(&format!("nothing leaves this machine: {}", error.message()));
                return Ok(None);
            }
            Some(Err(_)) => {
                self.log("nothing leaves this machine: its load took too long to read");
                return Ok(None);
            }
        };
        // Read again: the readings took a while. Nothing waits from here to the record.
        if !self.branch_leaves(wanted).await? {
            return Ok(None);
        }
        let plain = deps.projects.get(&wanted.project).is_some_and(|spec| {
            let same = Threads::with_relay(&spec, &wanted.fields) == wanted.sent;
            same && deps.threads.plain_start(&spec, &wanted.sent, &wanted.slug)
        });
        if !plain || deps.threads.halted() || deps.storage.paused()? {
            return Ok(None);
        }
        let mut fleets = BTreeMap::new();
        let mut readings = Vec::new();
        for (fleet, mut reading) in workers.into_iter().flatten() {
            reading.running += leaving.iter().filter(|one| one.fleet == fleet).count() as u64;
            fleets.insert(reading.name.clone(), fleet);
            readings.push(reading);
        }
        let ask = Ask {
            project: &wanted.project,
            repo: Some(&wanted.repo),
        };
        let Place::On(name) = place(&ask, &deps.settings, hub.as_ref(), &readings) else {
            return Ok(None);
        };
        let machines = &deps.settings.machines;
        let (Some(machine), Some(fleet)) = (
            machines.iter().find(|machine| machine.name == name),
            fleets.remove(&name),
        ) else {
            return Ok(None);
        };
        let dispatch = NewDispatch {
            id: dispatch_id(),
            project: wanted.project.clone(),
            slug: wanted.slug.clone(),
            kind: ThreadKind::Thread,
            ssh: machine.ssh.clone(),
            machine: name,
            fleet,
            repo: wanted.repo.clone(),
            branch: wanted.branch.clone(),
        };
        if let Err(error) = deps.storage.record_dispatch(&dispatch) {
            self.log(&format!("not sent: {}", error.message()));
            return Ok(None);
        }
        self.log(&format!(
            "{} sends {}/{} to {}",
            dispatch.id, dispatch.project, dispatch.slug, dispatch.machine
        ));
        self.in_hand.borrow_mut().insert(dispatch.id.clone());
        Ok(Some(Sent {
            _hand: Hand {
                held: &self.in_hand,
                id: dispatch.id.clone(),
            },
            dispatch,
        }))
    }

    async fn deliver(&self, sent: &NewDispatch, wanted: Wanted) -> CallResult<Value> {
        let mut request = wanted.sent.clone();
        request.insert("fleet".into(), json!(sent.fleet));
        request.insert("dispatch".into(), json!(sent.id));
        request.insert("repo".into(), json!(wanted.repo));
        let limit = self.deps.pace.start;
        let answer = match self
            .ask(&sent.ssh, START, Value::Object(request), limit)
            .await
        {
            Ok(answer) if answer.as_object().is_some_and(|one| one.len() == 1) => answer,
            Err(error @ (LinkError::NotSent(_) | LinkError::Busy | LinkError::Local(_))) => {
                return self.start_here(sent, wanted, &error.to_string()).await;
            }
            unclear => {
                let why = unclear.err().map(|error| error.to_string());
                let why = why.unwrap_or("unexpected answer".into());
                self.log(&format!("{}: {why}", sent.id));
                Value::Null
            }
        };
        if let Some(refused) = answer["refused"].as_str() {
            return self.start_here(sent, wanted, refused).await;
        }
        if let Some(thread) = answer["started"]["thread"].as_str() {
            let state = match answer["started"]["outcome"].as_str() {
                Some("blocked") => ThreadState::Blocked,
                Some("paused") => ThreadState::Starting,
                _ => ThreadState::Working,
            };
            let storage = &self.deps.storage;
            if storage.dispatch_started(&sent.id, thread, state, None)? {
                self.follow_branch(&sent.id, &answer["started"])?;
            }
            return Ok(answer["started"].clone());
        }
        let receipt = &answer["receipt"];
        if receipt["thread"].is_string() && receipt["state"] != "starting" {
            self.note(&sent.id, receipt)?;
            return reply(receipt);
        }
        match self.confirm(sent).await? {
            Some(Value::Null) => {
                self.start_here(sent, wanted, "it started nothing there")
                    .await
            }
            Some(receipt) => reply(&receipt),
            None => Err(CallError::other(format!(
                "{}/{}: its start is not confirmed yet. Do not start it again: `fleet topo` says what became of it",
                wanted.project, wanted.slug
            ))),
        }
    }

    /// Asks what became of a start whose reply was lost: its thread, `null`
    /// when it has none for good, `None` when the machine does not answer.
    async fn confirm(&self, sent: &NewDispatch) -> CallResult<Option<Value>> {
        let pace = &self.deps.pace;
        let end = Instant::now() + pace.confirm;
        let mut last = None;
        loop {
            let ids = std::slice::from_ref(&sent.id);
            if let Ok(threads) = self.threads_of(&sent.ssh, &sent.fleet, ids).await {
                let receipt = threads[&sent.id].clone();
                self.note(&sent.id, &receipt)?;
                if receipt["state"] != "starting" {
                    return Ok(Some(receipt));
                }
                last = Some(receipt);
            }
            if Instant::now() + pace.poll >= end {
                return Ok(last);
            }
            sleep(pace.poll).await;
        }
    }

    async fn start_here(&self, sent: &NewDispatch, wanted: Wanted, why: &str) -> CallResult<Value> {
        self.log(&format!(
            "{} starts here, not on {}: {why}",
            sent.id, sent.machine
        ));
        let started = self
            .deps
            .threads
            .start_instead(wanted.fields, &sent.id)
            .await;
        match started {
            Ok(started) => Ok(started.to_value()),
            Err(error) => {
                self.deps.storage.fail_dispatch(&sent.id, error.message())?;
                Err(error.into())
            }
        }
    }

    /// Reads the machines that have an open dispatch, whatever `[balancer]`
    /// says of them by now. It starts nothing.
    pub async fn settle(&self) -> CallResult<()> {
        let mut open: BTreeMap<_, Vec<_>> = BTreeMap::new();
        for dispatch in self.deps.storage.open_dispatches()? {
            if !self.in_hand.borrow().contains(&dispatch.id) {
                let there = (dispatch.ssh.clone(), dispatch.fleet.clone());
                open.entry(there).or_default().push(dispatch);
            }
        }
        let reads = open.iter().flat_map(|((ssh, fleet), dispatches)| {
            dispatches.chunks(SETTLE_MAX).map(move |some| async move {
                let ids: Vec<String> = some.iter().map(|one| one.id.clone()).collect();
                (ssh, some, self.threads_of(ssh, fleet, &ids).await)
            })
        });
        for (ssh, dispatches, threads) in join_all(reads.collect()).await {
            match threads {
                Ok(threads) => {
                    self.silent.borrow_mut().remove(ssh);
                    for dispatch in dispatches {
                        self.settle_one(dispatch, &threads[&dispatch.id])?;
                    }
                }
                Err(error) => {
                    if self.silent.borrow_mut().insert(ssh.clone()) {
                        self.log(&format!("cannot settle: {ssh}: {error}"));
                    }
                }
            }
        }
        Ok(())
    }

    /// Reads what one thread became, so that its slug is free at once. The next
    /// sweep does it when this read fails.
    pub(super) async fn settle_now(&self, dispatch: &DispatchRecord) {
        let ids = std::slice::from_ref(&dispatch.id);
        let read = self.threads_of(&dispatch.ssh, &dispatch.fleet, ids).await;
        if let Ok(threads) = read
            && let Err(error) = self.settle_one(dispatch, &threads[&dispatch.id])
        {
            self.log(&format!("{}: {error}", dispatch.id));
        }
    }

    fn settle_one(&self, dispatch: &DispatchRecord, receipt: &Value) -> CallResult<()> {
        let (id, storage) = (&dispatch.id, &self.deps.storage);
        if receipt["thread"].is_string() {
            let same = self.note(id, receipt)?;
            if same && receipt["held"] == false && storage.close_dispatch(id)? {
                self.views.revisit(&dispatch.ssh, &dispatch.fleet);
                self.log(&format!("{id} is over, its slug is free"));
            }
        } else if storage.fail_dispatch(id, "no machine started it")? {
            self.log(&format!("{id} never started"));
        }
        Ok(())
    }

    /// Records the thread of a dispatch as its machine shows it. `false` when
    /// the dispatch has another thread.
    fn note(&self, id: &str, receipt: &Value) -> CallResult<bool> {
        let Some(thread) = receipt["thread"].as_str() else {
            return Ok(false);
        };
        let state = match receipt["state"].as_str() {
            Some(state) => ThreadState::parse(state)
                .ok_or_else(|| CallError::other(format!("{id}: unknown thread state {state}")))?,
            None => ThreadState::Resolved,
        };
        let storage = &self.deps.storage;
        let same = storage.dispatch_started(id, thread, state, receipt["error"].as_str())?;
        if same {
            self.follow_branch(id, receipt)?;
        }
        Ok(same)
    }

    /// Holds here the branch that the thread has there, named by its start or not.
    fn follow_branch(&self, id: &str, said: &Value) -> CallResult<()> {
        if let Some(branch) = said["branch"].as_str() {
            self.deps.storage.follow_dispatch_branch(id, branch)?;
        }
        Ok(())
    }

    fn machines(&self) -> impl Iterator<Item = (&Declared, &MissedReadings)> {
        self.deps
            .settings
            .machines
            .iter()
            .zip(&self.placement_reads)
    }

    async fn ask_read(&self, machine: &Declared, project: &str) -> Result<Value, LinkError> {
        let params = json!({ "project": project });
        self.ask(&machine.ssh, READ, params, self.deps.pace.read)
            .await
    }

    async fn reading(
        &self,
        machine: &Declared,
        state: &MissedReadings,
        project: &str,
    ) -> Option<(String, Reading)> {
        let read = match self.ask_read(machine, project).await {
            Ok(answer) => reading_of(&machine.name, &answer).ok_or("no usable reading".to_string()),
            Err(error) => {
                state.record_error(project, self.deps.pace.poll, &error);
                Err(error.to_string())
            }
        };
        read.inspect_err(|why| self.log(&format!("{} takes nothing: {why}", machine.name)))
            .ok()
    }

    /// A valid reply makes the machine a candidate for a fresh read of this project.
    async fn probe(&self, machine: &Declared, project: &str) -> ProbeResult {
        while !takes_starts(machine, (self.deps.minute)()) {
            sleep(self.deps.pace.poll).await;
        }
        match self.ask_read(machine, project).await {
            Ok(answer) if reading_of(&machine.name, &answer).is_some() => {
                self.log(&format!(
                    "{} answers placement reads for {project} again",
                    machine.name
                ));
                ProbeResult::Answered
            }
            Err(LinkError::Busy | LinkError::Local(_)) => ProbeResult::Deferred,
            _ => ProbeResult::Missed,
        }
    }

    /// The thread of each of `ids`, or `null` for one that never starts any
    /// more. An answer that leaves one out proves nothing.
    async fn threads_of(&self, ssh: &str, fleet: &str, ids: &[String]) -> Result<Value, String> {
        let params = json!({ "fleet": fleet, "dispatches": ids });
        let read = self.ask(ssh, SETTLE, params, self.deps.pace.read).await;
        let mut answer = read.map_err(|error| error.to_string())?;
        let threads = answer["threads"].take();
        let clear = |id: &String| {
            let said = threads.get(id);
            said.is_some_and(|one| one.is_null() || one["thread"].is_string())
        };
        if !ids.iter().all(clear) {
            return Err("unexpected answer".to_string());
        }
        Ok(threads)
    }

    pub(super) async fn ask(
        &self,
        host: &str,
        method: &str,
        params: Value,
        limit: Duration,
    ) -> Result<Value, LinkError> {
        self.links
            .call(host, method, params, limit, self.deps.pace.read)
            .await
    }

    pub(super) fn log(&self, line: &str) {
        (self.deps.log)(&format!("balancer: {line}"));
    }

    /// Settles at once, then every `pace.sweep`. Looks every `pace.poll` at
    /// what is due and probes the machines that missed a placement read.
    pub fn follow(self: &Rc<Self>) -> JoinHandle<()> {
        self.links.refresh();
        let this = Rc::clone(self);
        tokio::task::spawn_local(named_loop("balancer", async move {
            let settling = async {
                loop {
                    if let Err(error) = this.settle().await {
                        this.log(&error.to_string());
                    }
                    sleep(this.deps.pace.sweep).await;
                }
            };
            let looking = async {
                loop {
                    if let Err(error) = this.look(now_ms()).await {
                        this.log(&error.to_string());
                    }
                    sleep(this.deps.pace.poll).await;
                }
            };
            let probing = async {
                if !this.deps.settings.enabled {
                    return;
                }
                let dispatcher = this.as_ref();
                join_all(
                    dispatcher
                        .machines()
                        .map(|(machine, read)| {
                            read.watch(async move |project: &str| {
                                dispatcher.probe(machine, project).await
                            })
                        })
                        .collect(),
                )
                .await;
            };
            let opening = async {
                loop {
                    sleep(this.deps.pace.poll).await;
                    this.links.refresh();
                }
            };
            tokio::join!(settling, looking, probing, opening);
        }))
    }
}

fn takes_starts(machine: &Declared, minute: u16) -> bool {
    machine.hours.is_none_or(|hours| in_quiet(hours, minute))
}

fn reading_of(name: &str, answer: &Value) -> Option<(String, Reading)> {
    let target = &answer["target"];
    let reading = Reading {
        name: name.to_string(),
        load: Load {
            cpus: target["cpus"].as_u64()?,
            memory_available_mb: target["memoryAvailableMb"].as_u64()?,
            memory_pressure: target["memoryPressure"].as_f64()?,
            disk_free_mb: target["diskFreeMb"].as_u64()?,
        },
        paused: target["paused"].as_bool()?,
        running: target["running"].as_u64()?,
        projects: serde_json::from_value(target["projects"].clone()).ok()?,
    };
    Some((answer["fleet"].as_str()?.to_string(), reading))
}

/// The reply of `thread-start` for a thread read back from its machine.
fn reply(receipt: &Value) -> CallResult<Value> {
    let outcome = match receipt["state"].as_str() {
        Some("failed") => {
            let why = receipt["error"].as_str().unwrap_or("the start failed");
            return Err(CallError::other(why));
        }
        Some("starting") => "pending",
        Some("blocked") => "blocked",
        _ => "started",
    };
    Ok(json!({
        "thread": receipt["thread"],
        "outcome": outcome,
        "session": receipt["session"],
        "dir": receipt["dir"],
        "branch": receipt["branch"],
        "base": receipt["base"],
        "profile": receipt["profile"],
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::sync::mpsc;

    #[tokio::test(start_paused = true)]
    async fn doubles_probe_delay_up_to_a_minute_and_resets_after_recovery() {
        let state = MissedReadings::default();
        let first = Pace::default().poll;
        let started = Instant::now();
        let (sent, mut seen) = mpsc::unbounded_channel();
        let watch = state.watch(async |project: &str| {
            let seconds = started.elapsed().as_secs();
            sent.send((project.to_string(), seconds)).unwrap();
            if project == "other" || seconds == 615 {
                ProbeResult::Answered
            } else {
                ProbeResult::Missed
            }
        });
        let check = async {
            state.miss("slow", first);
            assert_eq!(seen.recv().await, Some(("slow".into(), 5)));
            state.miss("other", first);
            assert_eq!(seen.recv().await, Some(("other".into(), 10)));
            assert!(!state.contains("other"));
            assert!(state.contains("slow"));

            for seconds in [15, 35, 75, 135, 195, 255, 315, 375, 435, 495, 555, 615] {
                assert_eq!(seen.recv().await, Some(("slow".into(), seconds)));
            }
            assert!(!state.contains("slow"));

            state.miss("slow", first);
            assert_eq!(seen.recv().await, Some(("slow".into(), 620)));
        };
        tokio::select! {
            () = watch => panic!("watch ended"),
            () = check => {}
        }
    }

    #[tokio::test(start_paused = true)]
    async fn local_saturation_neither_excludes_a_machine_nor_grows_its_probe_delay() {
        let state = MissedReadings::default();
        let first = Pace::default().poll;
        state.record_error("project", first, &LinkError::Busy);
        assert!(!state.contains("project"));
        state.record_error(
            "project",
            first,
            &LinkError::Local("could not start ssh".into()),
        );
        assert!(!state.contains("project"));
        state.record_error("project", first, &LinkError::NotSent("disconnected".into()));
        assert!(state.contains("project"));

        let started = Instant::now();
        let (sent, mut seen) = mpsc::unbounded_channel();
        let watch = state.watch(async |_: &str| {
            sent.send(started.elapsed()).unwrap();
            ProbeResult::Deferred
        });
        let check = async {
            assert_eq!(seen.recv().await, Some(first));
            assert_eq!(seen.recv().await, Some(first * 2));
            assert!(state.contains("project"));
        };
        tokio::select! {
            () = watch => panic!("watch ended"),
            () = check => {}
        }
    }
}
