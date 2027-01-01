#![allow(dead_code)]

use super::common::database::open_storage;
use crate::common::{git_path, temp_dir};
use fleet::config::schema::{
    FleetSpec, HARNESS_KINDS, HarnessKind, HarnessProfile, ProjectSpec, Rules,
};
use fleet::daemon::exchange::ExchangePanes;
use fleet::daemon::panes::{PanePromptResult, PaneRequest, PaneStartResult, PaneStatus};
use fleet::daemon::socket::{CallError, CallResult, LocalFuture};
use fleet::daemon::tasks::Done;
use fleet::daemon::threads::{ThreadDeps, Threads, create_threads};
use fleet::peer::caller::Caller;
use fleet::runtime::AgentStatus;
use fleet::storage::db::{
    NewThread, NewWake, PaneFields, SessionEnd, SessionOutcome, Storage, StorageError,
    ThreadFields, ThreadRecord, ThreadState, WakeRuleName,
};
use serde_json::{Map, Value, json};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;
use std::process::Command;
use std::rc::Rc;
use tempfile::TempDir;

pub type Remembered = Rc<RefCell<Vec<(String, String, String, String)>>>;

/// An empty Pi editor: the cursor Pi draws in reverse video between two rules.
pub const PI_EDITOR: &str = "────\n \x1b[7m \x1b[0m\n────";
/// The default pane screen: an input box that reads empty on Pi and Codex.
pub const EMPTY_BOX: &str = "────\n \x1b[7m \x1b[0m\n────\n\n›";

thread_local! {
    static KEEP: RefCell<Vec<TempDir>> = const { RefCell::new(Vec::new()) };
}

pub fn keep_dir() -> String {
    let dir = temp_dir();
    let path = dir.path().to_string_lossy().into_owned();
    KEEP.with(|keep| keep.borrow_mut().push(dir));
    path
}

pub fn owner() -> Caller {
    Caller::Owner
}

pub fn as_session(session_id: &str) -> Caller {
    Caller::Session {
        session_id: session_id.to_string(),
    }
}

pub fn git(cwd: &str, args: &[&str]) -> String {
    let output = Command::new(git_path())
        .args(["-C", cwd, "-c", "user.name=t", "-c", "user.email=t@t"])
        .args(args)
        .env("GIT_LFS_SKIP_SMUDGE", "1")
        .output()
        .expect("run git");
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

pub struct Repos {
    pub origin: String,
    pub seed: String,
    pub clone: String,
}

impl Repos {
    pub fn commit(&self, file: &str) -> String {
        std::fs::write(Path::new(&self.seed).join(file), file).expect("write file");
        git(&self.seed, &["add", file]);
        git(&self.seed, &["commit", "--quiet", "-m", file]);
        git(&self.seed, &["push", "--quiet", "origin", "HEAD:main"]);
        git(&self.seed, &["rev-parse", "HEAD"])
    }
}

pub fn repos() -> Repos {
    let root = keep_dir();
    let origin = format!("{root}/origin.git");
    let seed = format!("{root}/seed");
    let clone = format!("{root}/clone");
    let ok = |status: std::process::ExitStatus| assert!(status.success());
    ok(Command::new(git_path())
        .args(["init", "--quiet", "--bare", "-b", "main", &origin])
        .status()
        .expect("git init"));
    ok(Command::new(git_path())
        .args(["clone", "--quiet", &origin, &seed])
        .stderr(std::process::Stdio::null())
        .status()
        .expect("git clone"));
    let made = Repos {
        origin: origin.clone(),
        seed,
        clone: clone.clone(),
    };
    made.commit("one");
    ok(Command::new(git_path())
        .args(["clone", "--quiet", &origin, &clone])
        .stderr(std::process::Stdio::null())
        .status()
        .expect("git clone"));
    made
}

pub fn project() -> ProjectSpec {
    ProjectSpec {
        slug: "p1".into(),
        goal: "First".into(),
        dir: keep_dir(),
        repos: Vec::new(),
        instructions: "Be careful.".into(),
        thread_harness: HarnessProfile {
            kind: HarnessKind::Codex,
            model: None,
            args: None,
            context_limit: None,
        },
        follow_up_profile: None,
        relay: None,
        rules: Rules::default(),
        can_ask: Vec::new(),
        linear: None,
        setup: None,
        worktree: Default::default(),
        queue: None,
        orders: false,
    }
}

pub fn project_with(change: impl FnOnce(&mut ProjectSpec)) -> ProjectSpec {
    let mut spec = project();
    change(&mut spec);
    spec
}

pub fn params(extra: &[(&str, Value)]) -> Value {
    let mut map = Map::new();
    map.insert("project".into(), json!("p1"));
    map.insert("slug".into(), json!("fix-login"));
    map.insert("task".into(), json!("Fix the login."));
    for (key, value) in extra {
        map.insert((*key).to_string(), value.clone());
    }
    Value::Object(map)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartCall {
    pub name: String,
    pub cwd: String,
    pub kind: String,
    pub thread: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromptCall {
    pub id: String,
    pub text: String,
    pub wait: Option<bool>,
}

pub type StateHook = Rc<dyn Fn(String) -> LocalFuture<'static, Option<CallResult<PaneStatus>>>>;
pub type StartHook = Rc<dyn Fn(&PaneRequest) -> Option<PaneStartResult>>;

pub struct Stub {
    pub storage: Rc<Storage>,
    pub run_id: i64,
    pub starts: RefCell<Vec<StartCall>>,
    pub harnesses: RefCell<Vec<HarnessProfile>>,
    pub timeouts: RefCell<Vec<Option<i64>>>,
    pub prompts: RefCell<Vec<PromptCall>>,
    pub ends: RefCell<Vec<String>>,
    pub reads: RefCell<Vec<String>>,
    pub start_with: Cell<&'static str>,
    pub replies: RefCell<VecDeque<CallResult<PanePromptResult>>>,
    pub states: RefCell<VecDeque<CallResult<PaneStatus>>>,
    pub screens: RefCell<VecDeque<CallResult<String>>>,
    pub next: Cell<u32>,
    pub start_gate: RefCell<Option<Done>>,
    /// The start of a named thread also waits for its own gate.
    pub start_gates: RefCell<HashMap<String, Done>>,
    /// Every start asked for, before any gate opens.
    pub start_asks: RefCell<Vec<String>>,
    pub start_hook: RefCell<Option<StartHook>>,
    pub state_hook: RefCell<Option<StateHook>>,
    pub end_failures: RefCell<VecDeque<CallError>>,
    /// `endGate`: `end` waits for it before it answers.
    pub end_gate: RefCell<Option<Done>>,
    /// `endError`: every `end` fails with this message while it is set.
    pub end_error: RefCell<Option<String>>,
    pub cleanup_proven: Cell<bool>,
    pub cleanup_survivors: RefCell<HashSet<String>>,
    /// Each wait for an agent to rest, in order.
    pub waits: RefCell<Vec<RestWait>>,
    /// Whether each wait says at once that the agent rests, whatever its state.
    pub rests_at_once: Cell<bool>,
    pub state_map: RefCell<HashMap<String, Result<PaneStatus, String>>>,
    pub screen_map: RefCell<HashMap<String, String>>,
    pub hold: RefCell<Option<Done>>,
    /// Whether every session belongs to another pane runtime.
    pub foreign: Cell<bool>,
}

/// A wait for the agent of `session` to rest: `end` says whether it did.
pub struct RestWait {
    pub session: String,
    pub end: tokio::sync::oneshot::Sender<bool>,
}

pub struct Handle(pub Rc<Stub>);

impl Stub {
    pub fn push_state(&self, state: CallResult<PaneStatus>) {
        self.states.borrow_mut().push_back(state);
    }

    pub fn push_reply(&self, reply: CallResult<PanePromptResult>) {
        self.replies.borrow_mut().push_back(reply);
    }

    pub fn set_state(&self, id: &str, state: PaneStatus) {
        self.state_map
            .borrow_mut()
            .insert(id.to_string(), Ok(state));
    }

    pub fn set_screen(&self, id: &str, screen: &str) {
        self.screen_map
            .borrow_mut()
            .insert(id.to_string(), screen.to_string());
    }

    pub fn prompt_ids(&self) -> Vec<String> {
        self.prompts
            .borrow()
            .iter()
            .map(|prompt| prompt.id.clone())
            .collect()
    }

    pub fn start_names(&self) -> Vec<String> {
        self.starts
            .borrow()
            .iter()
            .map(|start| start.name.clone())
            .collect()
    }
}

pub const IDLE: PaneStatus = PaneStatus::Agent(AgentStatus::Idle);
pub const WORKING: PaneStatus = PaneStatus::Agent(AgentStatus::Working);

impl ExchangePanes for Handle {
    fn start(&self, request: PaneRequest) -> LocalFuture<'static, CallResult<PaneStartResult>> {
        let stub = Rc::clone(&self.0);
        Box::pin(async move {
            stub.start_asks.borrow_mut().push(request.name.clone());
            let gate = stub.start_gate.borrow().clone();
            let own = stub.start_gates.borrow().get(&request.name).cloned();
            for gate in gate.into_iter().chain(own) {
                gate.wait().await;
            }
            let hook = stub.start_hook.borrow().clone();
            if let Some(hook) = hook
                && let Some(result) = hook(&request)
            {
                return Ok(result);
            }
            stub.starts.borrow_mut().push(StartCall {
                name: request.name.clone(),
                cwd: request.cwd.clone(),
                kind: request.harness.kind.as_str().to_string(),
                thread: request.thread.clone(),
            });
            stub.harnesses.borrow_mut().push(request.harness.clone());
            stub.timeouts.borrow_mut().push(request.timeout_ms);
            match stub.start_with.get() {
                "paused" => return Ok(PaneStartResult::Paused),
                "failed" => {
                    return Ok(PaneStartResult::Failed {
                        error: "herdr server is not running".into(),
                    });
                }
                _ => {}
            }
            let next = stub.next.get() + 1;
            stub.next.set(next);
            let session_id = format!("s{next}");
            stub.storage.begin_labeled_session(
                &session_id,
                stub.run_id,
                request.harness.kind.as_str(),
                Some(&PaneFields {
                    agent_name: request.name.clone(),
                    cwd: request.cwd.clone(),
                    thread: request.thread.clone(),
                }),
                None,
                None,
                None,
                &request.label,
            )?;
            Ok(if stub.start_with.get() == "blocked" {
                PaneStartResult::Blocked { session_id }
            } else {
                PaneStartResult::Started { session_id }
            })
        })
    }

    fn prompt(
        &self,
        id: String,
        text: String,
        _timeout_ms: i64,
        wait: Option<bool>,
    ) -> LocalFuture<'static, CallResult<PanePromptResult>> {
        let stub = Rc::clone(&self.0);
        Box::pin(async move {
            stub.prompts
                .borrow_mut()
                .push(PromptCall { id, text, wait });
            let hold = stub.hold.borrow().clone();
            if let Some(hold) = hold {
                hold.wait().await;
            }
            let reply = stub.replies.borrow_mut().pop_front();
            reply.unwrap_or(Ok(PanePromptResult::Settled {
                status: AgentStatus::Idle,
            }))
        })
    }

    fn read(
        &self,
        id: String,
        _source: &'static str,
        _lines: i64,
        _ansi: bool,
    ) -> LocalFuture<'static, CallResult<String>> {
        let stub = Rc::clone(&self.0);
        Box::pin(async move {
            stub.reads.borrow_mut().push(id.clone());
            if let Some(screen) = stub.screen_map.borrow().get(&id) {
                return Ok(screen.clone());
            }
            let screen = stub.screens.borrow_mut().pop_front();
            screen.unwrap_or_else(|| Ok(EMPTY_BOX.to_string()))
        })
    }

    fn state(&self, id: String) -> LocalFuture<'static, CallResult<PaneStatus>> {
        let stub = Rc::clone(&self.0);
        Box::pin(async move {
            let hook = stub.state_hook.borrow().clone();
            if let Some(hook) = hook
                && let Some(result) = hook(id.clone()).await
            {
                return result;
            }
            if !stub.state_map.borrow().is_empty() {
                return match stub.state_map.borrow().get(&id) {
                    Some(Ok(status)) => Ok(*status),
                    Some(Err(message)) => Err(CallError::Other(message.clone())),
                    None => Ok(PaneStatus::Gone),
                };
            }
            let state = stub.states.borrow_mut().pop_front();
            state.unwrap_or(Ok(IDLE))
        })
    }

    fn rest(&self, session: String, _timeout_ms: u64) -> LocalFuture<'static, CallResult<bool>> {
        let (end, rested) = tokio::sync::oneshot::channel();
        self.0.waits.borrow_mut().push(RestWait { session, end });
        if self.0.rests_at_once.get() {
            return Box::pin(async { Ok(true) });
        }
        Box::pin(async { Ok(rested.await.unwrap_or(false)) })
    }

    fn owns_runtime(&self, _runtime: Option<&str>) -> bool {
        !self.0.foreign.get()
    }

    fn has_survivors(&self, id: &str) -> bool {
        self.0.cleanup_survivors.borrow().contains(id)
    }

    fn end_for_cleanup(&self, id: String) -> LocalFuture<'static, CallResult<bool>> {
        let ended = self.end(id);
        let stub = Rc::clone(&self.0);
        Box::pin(async move { ended.await.map(|_| stub.cleanup_proven.get()) })
    }

    fn end(&self, id: String) -> LocalFuture<'static, CallResult<&'static str>> {
        let stub = Rc::clone(&self.0);
        Box::pin(async move {
            stub.ends.borrow_mut().push(id.clone());
            let gate = stub.end_gate.borrow().clone();
            if let Some(gate) = gate {
                gate.wait().await;
            }
            let message = stub.end_error.borrow().clone();
            if let Some(message) = message {
                return Err(CallError::Other(message));
            }
            let failure = stub.end_failures.borrow_mut().pop_front();
            if let Some(failure) = failure {
                return Err(failure);
            }
            stub.storage.end_session(
                &id,
                &SessionEnd {
                    outcome: SessionOutcome::Gone,
                    exit_code: None,
                    tokens: None,
                },
            )?;
            Ok("gone")
        })
    }
}

pub type Restart = Box<dyn Fn(&dyn Fn(&mut ThreadDeps)) -> Rc<Threads>>;

pub struct Env {
    pub storage: Rc<Storage>,
    pub run_id: i64,
    pub panes: Rc<Stub>,
    pub log: Rc<RefCell<Vec<String>>>,
    pub fatal: Rc<RefCell<Vec<String>>>,
    pub stopping: Rc<Cell<bool>>,
    pub remembered: Remembered,
    pub threads: Rc<Threads>,
    pub dir: String,
    /// Builds a new threads module on the same storage; the argument adjusts its deps.
    pub restart: Restart,
}

impl Env {
    pub fn log(&self) -> Vec<String> {
        self.log.borrow().clone()
    }

    pub fn thread(&self, id: &str) -> ThreadRecord {
        self.storage
            .thread(id)
            .expect("read thread")
            .expect("thread exists")
    }

    pub fn record(&self, id: &str, project: &str) -> ThreadRecord {
        self.storage
            .record_thread(&NewThread {
                id: id.into(),
                project: project.into(),
                slug: "s".into(),
                repo: None,
                dir: format!("/d/{id}"),
                task: "t".into(),
                created_by: "owner".into(),
                kind: None,
                parent: None,
                model: None,
                effort: None,
                harness: None,
                profile: None,
                done_when: None,
            })
            .expect("record thread")
    }

    /// Puts a recorded thread to sleep.
    pub fn sleep(&self, id: &str) {
        self.storage
            .set_thread_state(id, ThreadState::Sleeping, &ThreadFields::default())
            .expect("sleep");
    }

    /// Four threads whose agents start and do not come up until the gate opens: they
    /// take every slot of the wakes.
    pub fn take_slots(&self) -> Done {
        let gate = Done::new();
        let taken = ["slot1", "slot2", "slot3", "slot4"];
        for id in taken {
            self.record(id, "p1");
            self.sleep(id);
            let wake = NewWake {
                head: None,
                key: format!("{id}:resumed"),
                rule: WakeRuleName::Resumed,
                event: "go on".into(),
                cause: None,
                question_id: None,
                session_id: None,
            };
            self.storage.record_wakes(id, &[wake]).expect("record");
            let gates = &self.panes.start_gates;
            gates.borrow_mut().insert(id.into(), gate.clone());
            self.threads.woken(id);
        }
        assert!(
            self.panes
                .start_asks
                .borrow()
                .ends_with(&taken.map(String::from))
        );
        gate
    }

    /// Lets the agents of [`Env::take_slots`] come up, and waits for their slots.
    pub async fn free_slots(&self, gate: Done) {
        gate.finish();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        for id in ["slot1", "slot2", "slot3", "slot4"] {
            while let Some(wake) = self.storage.pending_wakes(id).expect("wakes").first() {
                assert!(
                    std::time::Instant::now() < deadline,
                    "the wake {} never ended: {:?}",
                    wake.key,
                    self.log()
                );
                tokio::time::sleep(std::time::Duration::from_millis(2)).await;
            }
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }

    /// The owner puts the order of the thread aside (`suspend`), or takes it up again (`resume`).
    pub fn order(&self, thread: &str, kind: &str) {
        rusqlite::Connection::open(format!("{}/fleet.sqlite", self.dir))
            .expect("open")
            .execute_batch(&format!(
                "UPDATE threads SET repo = dir WHERE id = '{thread}' AND repo IS NULL;
                 INSERT OR IGNORE INTO factory_orders (id, request, project, slug, repo, thread, tier, recipe, recipe_digest, phase, seq, created_at)
                 SELECT 'o1', 'r', project, slug, repo, id, 'standard', '{{}}', 'd', 'building', 1, created_at
                 FROM threads WHERE id = '{thread}';
                 INSERT INTO factory_facts (order_id, source_key, kind, producer, body, observed_at)
                 VALUES ('o1', '{kind}', '{kind}', 'owner', '{{\"reason\":\"later\"}}', '2026-10-17T00:00:00.000Z');"
            ))
            .expect("order");
    }

    pub fn session(&self, id: &str, thread: &str, agent: &str) {
        self.storage
            .begin_session(
                id,
                self.run_id,
                "claude",
                Some(&PaneFields {
                    agent_name: agent.into(),
                    cwd: format!("/d/{thread}"),
                    thread: Some(thread.into()),
                }),
                None,
                None,
                None,
            )
            .expect("begin session");
    }

    pub fn end_session(&self, id: &str, outcome: SessionOutcome) {
        self.storage
            .end_session(
                id,
                &SessionEnd {
                    outcome,
                    exit_code: None,
                    tokens: None,
                },
            )
            .expect("end session");
    }
}

fn make_deps(
    projects: Vec<ProjectSpec>,
    storage: &Rc<Storage>,
    stub: &Rc<Stub>,
    log: &Rc<RefCell<Vec<String>>>,
    fatal: &Rc<RefCell<Vec<String>>>,
    stopping: &Rc<Cell<bool>>,
    remembered: &Remembered,
) -> ThreadDeps {
    ThreadDeps {
        fleet: FleetSpec {
            timezone: "Europe/Paris".into(),
            agents: Vec::new(),
            projects: projects.into(),
        },
        storage: Rc::clone(storage),
        panes: Rc::new(Handle(Rc::clone(stub))),
        git: git_path().into(),
        context: Rc::new(|slug: &str| Ok(json!({ "project": slug, "threads": [] }))),
        log: {
            let log = Rc::clone(log);
            Rc::new(move |line: &str| log.borrow_mut().push(line.to_string()))
        },
        on_fatal: {
            let fatal = Rc::clone(fatal);
            Rc::new(move |error: &StorageError| {
                fatal.borrow_mut().push(error.message().to_string())
            })
        },
        stopping: {
            let stopping = Rc::clone(stopping);
            Rc::new(move || stopping.get())
        },
        gh: None,
        context_size: None,
        turn: None,
        harnesses: HARNESS_KINDS.to_vec(),
        profiles: std::collections::BTreeMap::new(),
        fallbacks: std::collections::BTreeMap::new(),
        settings: None,
        pi_guard: None,
        adversaries: Vec::new(),
        one_shot: None,
        intake: None,
        moves: None,
        status_dir: None,
        size_ms: None,
        sweep_ms: None,
        pr_sweep_ms: None,
        quiet_pr_ms: Some(0),
        busy_wait_ms: Some(0),
        sleep_after_ms: None,
        start_grace_ms: None,
        threads_root: None,
        remember: {
            let remembered = Rc::clone(remembered);
            Rc::new(
                move |session: &str, thread: &str, project: &str, text: &str| {
                    remembered.borrow_mut().push((
                        session.into(),
                        thread.into(),
                        project.into(),
                        text.into(),
                    ));
                    Ok(())
                },
            )
        },
    }
}

pub fn setup(projects: Vec<ProjectSpec>) -> Env {
    setup_with(projects, |_| {})
}

pub fn setup_with(projects: Vec<ProjectSpec>, extra: impl FnOnce(&mut ThreadDeps)) -> Env {
    build(keep_dir(), projects, extra)
}

/// Drops `env`, its module and its storage, then opens its database file
/// again with a new run, fresh stub panes and a new `Threads`.
pub fn reopened(env: Env, projects: Vec<ProjectSpec>) -> Env {
    let dir = env.dir.clone();
    drop(env);
    build(dir, projects, |_| {})
}

fn build(dir: String, projects: Vec<ProjectSpec>, extra: impl FnOnce(&mut ThreadDeps)) -> Env {
    let storage = Rc::new(open_storage(format!("{dir}/fleet.sqlite")).expect("open"));
    let (run, _) = storage
        .begin_run(i64::from(std::process::id()))
        .expect("begin run");
    let stub = Rc::new(Stub {
        storage: Rc::clone(&storage),
        run_id: run.id,
        starts: RefCell::default(),
        harnesses: RefCell::default(),
        timeouts: RefCell::default(),
        prompts: RefCell::default(),
        ends: RefCell::default(),
        reads: RefCell::default(),
        start_with: Cell::new("started"),
        replies: RefCell::default(),
        states: RefCell::default(),
        screens: RefCell::default(),
        next: Cell::new(0),
        start_gate: RefCell::default(),
        start_gates: RefCell::default(),
        start_asks: RefCell::default(),
        start_hook: RefCell::default(),
        state_hook: RefCell::default(),
        end_failures: RefCell::default(),
        end_gate: RefCell::default(),
        end_error: RefCell::default(),
        cleanup_proven: Cell::new(true),
        cleanup_survivors: RefCell::default(),
        waits: RefCell::default(),
        rests_at_once: Cell::new(false),
        state_map: RefCell::default(),
        screen_map: RefCell::default(),
        hold: RefCell::default(),
        foreign: Cell::new(false),
    });
    let log: Rc<RefCell<Vec<String>>> = Rc::default();
    let fatal: Rc<RefCell<Vec<String>>> = Rc::default();
    let stopping = Rc::new(Cell::new(false));
    let remembered: Remembered = Rc::default();
    let mut deps = make_deps(
        projects.clone(),
        &storage,
        &stub,
        &log,
        &fatal,
        &stopping,
        &remembered,
    );
    extra(&mut deps);
    let restart: Restart = {
        let (storage, stub, log, fatal, stopping, remembered) = (
            Rc::clone(&storage),
            Rc::clone(&stub),
            Rc::clone(&log),
            Rc::clone(&fatal),
            Rc::clone(&stopping),
            Rc::clone(&remembered),
        );
        Box::new(move |adjust| {
            let mut deps = make_deps(
                projects.clone(),
                &storage,
                &stub,
                &log,
                &fatal,
                &stopping,
                &remembered,
            );
            adjust(&mut deps);
            create_threads(deps)
        })
    };
    let threads = create_threads(deps);
    Env {
        storage,
        run_id: run.id,
        panes: stub,
        log,
        fatal,
        stopping,
        remembered,
        threads,
        dir,
        restart,
    }
}

pub fn error_text(result: Result<impl std::fmt::Debug, impl std::fmt::Display>) -> String {
    match result {
        Ok(value) => format!("ok {value:?}"),
        Err(error) => error.to_string(),
    }
}
