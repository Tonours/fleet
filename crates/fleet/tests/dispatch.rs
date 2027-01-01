//! Where a hub starts a thread, and what it does when the link fails. The hub
//! and the machine each have their own storage and threads; a stand-in for
//! `ssh` runs the real `fleet machine serve` between them.

mod common;
#[cfg(target_os = "linux")]
#[path = "common/fixtures.rs"]
mod fixtures;
#[path = "common/machines.rs"]
mod machines;
#[cfg(target_os = "linux")]
#[path = "common/platform.rs"]
mod platform;
#[path = "common/threads.rs"]
mod support;

use common::gh::{FakeGh, fake_gh};
use common::support::run;
#[cfg(target_os = "linux")]
use common::temp_dir;
use fleet::config::schema::{
    Balancer, HarnessKind, HarnessProfile, Machine as Declared, ProjectRelay, ProjectSpec, RelayGo,
};
use fleet::daemon::asks::thread_of_ref;
use fleet::daemon::dispatch::{Dispatcher, DispatcherDeps, Pace};
use fleet::daemon::machine::{CALL, Machine, READ, SETTLE, START, VIEW};
use fleet::daemon::relay::relay_methods;
use fleet::daemon::socket::{Access, CallContext, CallError, CallResult, Method, Methods};
use fleet::daemon::threads::cost::Cost;
use fleet::harness::transcripts::{Budget, Homes};
use fleet::peer::caller::Caller;
use fleet::storage::db::{
    DispatchState, NewDispatch, NewQuestion, NewThread, QuestionFrom, Storage, ThreadFields,
    ThreadKind, ThreadState,
};
#[cfg(target_os = "linux")]
use machines::{installed, request};
use machines::{machine, web};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};
use support::{Env, as_session, git, owner, params, project_with, setup, setup_with};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};
use tokio::time::sleep;

/// What happens to a request on its way to the machine.
#[derive(Clone, Copy, PartialEq)]
enum Link {
    Up,
    Down,
    SilentRead,
    SlowProjectRead,
    ReadError,
    /// The start waits on its way, and the caller sees the link close.
    LoseStart,
    /// The same, and nothing answers from then on.
    Cut,
    /// The start runs, and its reply never comes back.
    LoseReply,
    /// The start never arrives, and the link stays open.
    HangStart,
    /// Every start runs, and each answer comes back as valid JSON that says
    /// two things or nothing.
    Garble,
    /// Each receipt names another thread, which is over.
    Stray,
    /// A start runs, then answers an error.
    FailReply,
    /// An older Fleet: no `machine-view`, and a start with fewer fields.
    Old,
}

/// The fields of a start that every Fleet of a balancer takes.
const FIRST_FIELDS: [&str; 10] = [
    "project",
    "slug",
    "task",
    "repo",
    "discussion",
    "model",
    "effort",
    "harness",
    "fleet",
    "dispatch",
];

/// The machine `mini`, served on a socket.
struct Mini {
    env: Env,
    gh: FakeGh,
    link: Cell<Link>,
    here: Machine,
    /// The starts that wait on their way.
    lost: RefCell<Vec<Value>>,
    cpus: Cell<u64>,
    asked: RefCell<Vec<String>>,
    on_start: RefCell<Option<Box<dyn Fn()>>>,
    on_read: RefCell<Option<Box<dyn Fn()>>>,
    on_view: RefCell<Option<Box<dyn Fn()>>>,
    /// A hub whose second reading comes back only once its first start is
    /// recorded, and whose first start runs only once that reading was taken.
    race: RefCell<Option<Rc<Storage>>>,
    ssh: PathBuf,
}

/// Threads that read GitHub from `gh`, and know the profiles of a relay or none.
fn with_gh(projects: Vec<ProjectSpec>, gh: &FakeGh, relays: bool) -> Env {
    let binary = gh.binary.to_string_lossy().into_owned();
    setup_with(projects, |deps| {
        deps.gh = Some(binary);
        if relays {
            let profile = |(name, kind, model): (&str, _, &str)| {
                let profile = HarnessProfile {
                    kind,
                    model: Some(model.into()),
                    args: None,
                    context_limit: None,
                };
                (name.to_string(), profile)
            };
            deps.profiles = [
                ("planner", HarnessKind::Claude, "claude-fable-5-2"),
                ("builder", HarnessKind::Claude, "claude-sonnet-5-5"),
                ("judge", HarnessKind::Codex, "gpt-6.1-sol"),
            ]
            .map(profile)
            .into();
            deps.adversaries = vec!["judge".into()];
        }
    })
}

fn mini(projects: Vec<ProjectSpec>, relays: bool) -> Rc<Mini> {
    let gh = fake_gh();
    let env = with_gh(projects.clone(), &gh, relays);
    let dir = PathBuf::from(&env.dir);
    let socket = dir.join("mini.sock");
    let ssh = dir.join("ssh");
    let script = format!(
        "#!/bin/sh\n[ \"$2\" = -V ] && exit 0\nFLEET_SOCKET='{}' exec '{}' machine serve\n",
        socket.display(),
        env!("CARGO_BIN_EXE_fleet"),
    );
    fs::write(&ssh, script).unwrap();
    fs::set_permissions(&ssh, fs::Permissions::from_mode(0o755)).unwrap();
    let here = machine(&env, projects);
    let listener = UnixListener::bind(socket).unwrap();
    let mini = Rc::new(Mini {
        env,
        gh,
        link: Cell::new(Link::Up),
        here,
        lost: RefCell::default(),
        cpus: Cell::new(4),
        asked: RefCell::default(),
        on_start: RefCell::default(),
        on_read: RefCell::default(),
        on_view: RefCell::default(),
        race: RefCell::default(),
        ssh,
    });
    let served = Rc::clone(&mini);
    tokio::task::spawn_local(async move {
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            tokio::task::spawn_local(serve(Rc::clone(&served), stream));
        }
    });
    mini
}

async fn serve(mini: Rc<Mini>, stream: UnixStream) {
    let (requests, mut replies) = stream.into_split();
    let mut line = String::new();
    BufReader::new(requests).read_line(&mut line).await.unwrap();
    let request: Value = serde_json::from_str(&line).unwrap();
    let (method, params) = (request["method"].as_str().unwrap(), &request["params"]);
    mini.asked.borrow_mut().push(method.to_string());
    let link = mini.link.get();
    let race = mini.race.borrow().clone();
    let readings = || {
        mini.asked
            .borrow()
            .iter()
            .filter(|asked| *asked == READ)
            .count()
    };
    let answer = match method {
        _ if link == Link::Down => return,
        START => {
            if let Some(hook) = mini.on_start.borrow().as_ref() {
                hook();
            }
            match link {
                Link::LoseStart | Link::Cut => {
                    mini.lost.borrow_mut().push(params.clone());
                    if link == Link::Cut {
                        mini.link.set(Link::Down);
                    }
                    return;
                }
                Link::HangStart => std::future::pending::<()>().await,
                _ => {}
            }
            while race.is_some() && readings() < 2 {
                sleep(Duration::from_millis(5)).await;
            }
            let fields = params.as_object().unwrap();
            let newer = fields
                .keys()
                .find(|key| !FIRST_FIELDS.contains(&key.as_str()));
            let answer = match newer.filter(|_| link == Link::Old) {
                Some(key) => Err(CallError::other(format!("{START} does not take {key}"))),
                None => mini.here.start(Some(params)).await,
            };
            match link {
                Link::LoseReply => return,
                Link::FailReply => Err(CallError::other("database is locked")),
                _ => answer,
            }
        }
        READ if link == Link::ReadError => Err(CallError::other("cannot read the load")),
        READ => {
            if let Some(hook) = mini.on_read.borrow().as_ref() {
                hook();
            }
            if link == Link::SilentRead
                || link == Link::SlowProjectRead && params["project"] == "p1"
            {
                std::future::pending::<()>().await;
            }
            let second = readings() == 2;
            let mut read = mini.here.read(Some(params)).await.unwrap();
            read["target"]["cpus"] = json!(mini.cpus.get());
            if let Some(hub) = race.filter(|_| second) {
                let sent = || hub.open_dispatches().unwrap()[0].state == DispatchState::Sent;
                while sent() {
                    sleep(Duration::from_millis(5)).await;
                }
            }
            Ok(read)
        }
        VIEW if link == Link::Old => Err(CallError::other("unknown method machine-view")),
        VIEW => {
            let answer = mini.here.view(Some(params)).await;
            if let Some(hook) = mini.on_view.borrow().as_ref() {
                hook();
            }
            answer
        }
        _ => mini.here.settle(Some(params)),
    };
    let answer = answer.map(|mut answer| {
        if link == Link::Garble && method == START {
            answer["refused"] = json!("no room");
        } else if link == Link::Garble && [SETTLE, VIEW].contains(&method) {
            answer["threads"] = json!({});
        } else if link == Link::Stray && method == SETTLE {
            for (_, receipt) in answer["threads"].as_object_mut().unwrap() {
                receipt["thread"] = json!("t0000other");
                receipt["held"] = json!(false);
            }
        }
        answer
    });
    let reply = match answer {
        Ok(result) => json!({"ok": true, "result": result}),
        Err(error) => json!({"ok": false, "error": error.message()}),
    };
    let _ = replies.write_all(format!("{reply}\n").as_bytes()).await;
}

const FAST: Pace = Pace {
    read: Duration::from_secs(10),
    start: Duration::from_secs(10),
    poll: Duration::from_millis(20),
    confirm: Duration::from_millis(600),
    sweep: Duration::from_secs(3600),
};

/// The hub is full, so that a start leaves it when `mini` can take it, and
/// `mini` runs two threads at once.
fn full() -> Balancer {
    with_room(2)
}

fn with_room(threads: u64) -> Balancer {
    Balancer {
        enabled: true,
        min_memory_gb: 1,
        min_disk_gb: 1,
        threads: Some(0),
        machines: vec![Declared {
            name: "mini".into(),
            ssh: "mini-alias".into(),
            threads: Some(threads),
            code: Some(true),
            hours: None,
        }],
    }
}

fn hub_with(
    env: &Env,
    projects: Vec<ProjectSpec>,
    mini: &Mini,
    settings: Balancer,
    pace: Pace,
) -> Rc<Dispatcher> {
    let log = Rc::clone(&env.log);
    Dispatcher::new(DispatcherDeps {
        settings,
        threads: Rc::clone(&env.threads),
        storage: Rc::clone(&env.storage),
        projects: projects.clone().into(),
        git: common::git_path().into(),
        here: Rc::new(machine(env, projects)),
        log: Rc::new(move |line: &str| log.borrow_mut().push(line.to_string())),
        ssh: Some(mini.ssh.clone()),
        pace,
        minute: Rc::new(|| 1079),
    })
}

struct World {
    hub: Env,
    gh: FakeGh,
    /// The clone of the repo on the hub.
    clone: String,
    /// The bare repository that the hub fetches from.
    origin: String,
    project: ProjectSpec,
    mini: Rc<Mini>,
    /// The clone of the repo on `mini`.
    checkout: String,
}

impl World {
    fn new() -> Self {
        Self::with(None, false)
    }

    /// A hub whose project starts its threads on `relay`, unlike the one of
    /// `mini`, which knows the profiles of that relay or not.
    fn with(relay: Option<ProjectRelay>, known: bool) -> Self {
        let ((mut project, ssh), (there, _)) = (web(), web());
        let gh = fake_gh();
        let relays = relay.is_some();
        project.relay = relay;
        Self {
            hub: with_gh(vec![project.clone()], &gh, relays),
            gh,
            clone: project.repos[0].clone(),
            origin: ssh.display().to_string().replace(".ssh", ""),
            project,
            checkout: there.repos[0].clone(),
            mini: mini(vec![there], known),
        }
    }

    fn balancer(&self, settings: Balancer) -> Rc<Dispatcher> {
        hub_with(
            &self.hub,
            vec![self.project.clone()],
            &self.mini,
            settings,
            FAST,
        )
    }

    /// The live threads of the hub, then of `mini`.
    fn threads(&self) -> (i64, i64) {
        let count = |env: &Env| env.storage.live_threads(None, 100).unwrap().total;
        (count(&self.hub), count(&self.mini.env))
    }

    fn open(&self) -> Vec<DispatchState> {
        let open = self.hub.storage.open_dispatches().unwrap();
        open.iter().map(|dispatch| dispatch.state).collect()
    }

    fn failed(&self) -> Vec<String> {
        let failed = self.hub.storage.failed_dispatches("").unwrap();
        failed.into_iter().filter_map(|one| one.error).collect()
    }
}

async fn start(balancer: &Dispatcher, more: &[(&str, Value)]) -> CallResult<Value> {
    balancer.start(&owner(), Some(&params(more))).await
}

fn why(result: CallResult<Value>) -> String {
    result.unwrap_err().message().to_string()
}

/// A question of `thread` handed to the owner.
fn escalated(storage: &Storage, id: &str, thread: &str) {
    let at = "2026-12-31T00:00:00.000Z";
    let text = format!("Which one for {id}?");
    storage
        .record_question(&NewQuestion {
            id: id.into(),
            from: QuestionFrom::Thread(thread.into()),
            project: Some("p1".into()),
            chain: thread.into(),
            digest: id.into(),
            session_id: None,
            text: text.clone(),
            options: Vec::new(),
            created_at: at.into(),
        })
        .unwrap();
    assert!(storage.escalate_question(id, &text, None, at).unwrap());
}

// it: starts a thread on the machine that has room, and answers as for a start here
#[test]
fn starts_a_thread_on_the_machine_that_has_room_and_answers_as_for_a_start_here() {
    run(async {
        let world = World::new();
        let balancer = world.balancer(full());
        let asked = [("model", json!("gpt-5"))];
        let started = start(&balancer, &asked).await.unwrap();
        assert_eq!(world.threads(), (0, 1));
        assert_eq!(started["outcome"], "started");
        let there = world.mini.env.thread(started["thread"].as_str().unwrap());
        assert_eq!(there.model.as_deref(), Some("gpt-5"));
        assert_eq!(started["dir"], json!(there.dir));
        assert_eq!(there.repo.as_deref(), Some(world.checkout.as_str()));

        let open = world.hub.storage.open_dispatches().unwrap();
        assert_eq!(open[0].thread.as_deref(), started["thread"].as_str());
        assert_eq!(open[0].machine, "mini");
        assert!(world.hub.log().iter().any(|line| line.ends_with("to mini")));

        let taken = why(start(&balancer, &[]).await);
        assert!(
            taken.contains("already a thread on another machine"),
            "{taken}"
        );
        assert_eq!(world.threads(), (0, 1));
        assert_eq!(world.failed(), [""; 0]);
    });
}

// it: sends what ends the thread, once, even when the reply is lost
#[test]
fn sends_what_ends_the_thread_once_even_when_the_reply_is_lost() {
    run(async {
        let world = World::new();
        let balancer = world.balancer(full());
        for (link, slug) in [(Link::Up, "one"), (Link::LoseReply, "two")] {
            world.mini.link.set(link);
            let asked = [("slug", json!(slug)), ("done", json!("the login works"))];
            let started = start(&balancer, &asked).await.unwrap();
            let there = world.mini.env.thread(started["thread"].as_str().unwrap());
            assert_eq!(there.slug, slug);
            assert_eq!(there.done_when.as_deref(), Some("the login works"));
        }
        assert_eq!(world.threads(), (0, 2));
    });
}

// it: starts here, with what ends the thread, when an older machine does not take it
#[test]
fn starts_here_with_what_ends_the_thread_when_an_older_machine_does_not_take_it() {
    run(async {
        let world = World::new();
        world.mini.link.set(Link::Old);
        let asked = [("done", json!("the login works"))];
        let started = start(&world.balancer(full()), &asked).await.unwrap();
        assert!(world.mini.asked.borrow().contains(&START.to_string()));
        assert_eq!((world.threads(), world.open()), ((1, 0), vec![]));
        let here = world.hub.thread(started["thread"].as_str().unwrap());
        assert_eq!(here.done_when.as_deref(), Some("the login works"));
    });
}

const BRANCH: &str = "feat/eng-5-scope";

fn on_branch(slug: &str) -> [(&'static str, Value); 2] {
    [("slug", json!(slug)), ("branch", json!(BRANCH))]
}

// it: sends a start on a new branch, once, even when the reply is lost, and keeps that branch from every other start until the thread is over
#[test]
fn sends_a_start_on_a_new_branch_once_and_keeps_that_branch_from_any_other_start_meanwhile() {
    run(async {
        for link in [Link::Up, Link::LoseReply] {
            let world = World::new();
            let balancer = world.balancer(full());
            world.mini.link.set(link);
            let started = start(&balancer, &on_branch("one")).await.unwrap();
            world.mini.link.set(Link::Up);
            assert_eq!(started["branch"], BRANCH);
            let id = started["thread"].as_str().unwrap();
            let there = world.mini.env.thread(id);
            assert_eq!(there.branch.as_deref(), Some(BRANCH));
            assert_eq!(world.threads(), (0, 1));

            let held = format!(
                "thread start refused: branch {BRANCH} is held by thread p1/one on another machine: steer that thread or resolve it first"
            );
            assert_eq!(why(start(&balancer, &on_branch("two")).await), held);
            let pr = json!({
                "number": 7,
                "url": "https://github.com/acme/web/pull/7",
                "headRefName": BRANCH,
                "state": "OPEN",
                "isCrossRepository": false,
            });
            world.gh.set(&json!({ "prs": [pr] }));
            git(&world.origin, &["branch", BRANCH, "main"]);
            let pr = [("slug", json!("two")), ("pr", json!(7))];
            assert_eq!(why(start(&balancer, &pr).await), held);
            world.gh.set(&json!({ "prs": [] }));
            assert_eq!(world.threads(), (0, 1));

            let over = ThreadFields::default();
            let storage = &world.mini.env.storage;
            storage
                .set_thread_state(id, ThreadState::Resolved, &over)
                .unwrap();
            balancer.settle().await.unwrap();
            start(&balancer, &on_branch("two")).await.unwrap();
            assert_eq!(world.threads(), (1, 0), "its work goes on here");
        }
    });
}

// it: goes on here from what a thread on another machine pushed on the branch
#[test]
fn goes_on_here_from_what_a_thread_on_another_machine_pushed_on_the_branch() {
    run(async {
        for pushed in [true, false] {
            let world = World::new();
            let balancer = world.balancer(full());
            let first = start(&balancer, &on_branch("one")).await.unwrap();
            let tip = if pushed {
                let work = format!("{}.work", world.origin);
                git("/", &["clone", "--quiet", &world.origin, &work]);
                git(
                    &work,
                    &["commit", "--quiet", "--allow-empty", "-m", "there"],
                );
                git(
                    &work,
                    &["push", "--quiet", "origin", &format!("HEAD:{BRANCH}")],
                );
                git(&work, &["rev-parse", "HEAD"])
            } else {
                git(&world.clone, &["rev-parse", "origin/main"])
            };
            let over = ThreadFields::default();
            let storage = &world.mini.env.storage;
            storage
                .set_thread_state(
                    first["thread"].as_str().unwrap(),
                    ThreadState::Resolved,
                    &over,
                )
                .unwrap();
            balancer.settle().await.unwrap();
            let next = start(&balancer, &on_branch("two")).await.unwrap();
            let here = world.hub.thread(next["thread"].as_str().unwrap());
            assert_eq!(git(&here.dir, &["rev-parse", "HEAD"]), tip, "{pushed}");
            assert_eq!(here.branch.as_deref(), Some(BRANCH));
        }
    });
}

// it: keeps here a start on a branch that is here, or that a thread here is about to take
#[test]
fn keeps_here_a_start_on_a_branch_that_is_here_or_that_a_thread_here_is_about_to_take() {
    run(async {
        let world = World::new();
        git(&world.clone, &["branch", BRANCH, "main"]);
        start(&world.balancer(full()), &on_branch("one"))
            .await
            .unwrap();
        assert_eq!(world.threads(), (1, 0));
        assert_eq!(*world.mini.asked.borrow(), [""; 0]);

        let world = World::new();
        let storage = &world.hub.storage;
        storage
            .record_thread(&NewThread {
                id: "t0".to_string(),
                project: "p2".to_string(),
                slug: "other-clone".to_string(),
                repo: Some("/another/clone".to_string()),
                dir: "/d/t0".to_string(),
                task: "do it".to_string(),
                created_by: "owner".to_string(),
                kind: None,
                parent: None,
                model: None,
                effort: None,
                harness: None,
                profile: None,
                done_when: None,
            })
            .unwrap();
        storage.set_thread_branch("t0", BRANCH).unwrap();
        start(&world.balancer(full()), &on_branch("one"))
            .await
            .unwrap();
        assert_eq!(
            *world.mini.asked.borrow(),
            [""; 0],
            "on it in another clone"
        );

        let world = Rc::new(World::new());
        let taking = Rc::downgrade(&world);
        let took = Cell::new(false);
        let take: Box<dyn Fn()> = Box::new(move || {
            if took.replace(true) {
                return;
            }
            let threads = Rc::clone(&taking.upgrade().unwrap().hub.threads);
            tokio::task::spawn_local(async move {
                let asked = params(&on_branch("first"));
                threads.start(&owner(), Some(&asked)).await.unwrap();
            });
        });
        world.mini.on_read.replace(Some(take));
        let balancer = world.balancer(full());
        let _ = start(&balancer, &on_branch("second")).await;
        let holders = |env: &Env| {
            let on_it = env.storage.threads_on_branch(BRANCH).unwrap();
            on_it.len()
        };
        while holders(&world.hub) + holders(&world.mini.env) == 0 {
            sleep(Duration::from_millis(5)).await;
        }
        assert_eq!(holders(&world.hub) + holders(&world.mini.env), 1);
        world.mini.on_read.replace(None);
    });
}

// it: starts here, on its branch, what another machine cannot start on it
#[test]
fn starts_here_on_its_branch_what_another_machine_cannot_start_on_it() {
    run(async {
        for case in ["known", "blind", "older", "lost"] {
            let world = World::new();
            match case {
                "known" => {
                    git(&world.checkout, &["branch", BRANCH, "main"]);
                }
                "blind" => {
                    let failure = json!({ "prs": [], "exit": 4, "stderr": "not logged in" });
                    world.mini.gh.set(&failure);
                }
                "older" => world.mini.link.set(Link::Old),
                _ => world.mini.link.set(Link::LoseStart),
            }
            let started = start(&world.balancer(full()), &on_branch("one"))
                .await
                .unwrap();
            assert!(world.mini.asked.borrow().contains(&START.to_string()));
            assert_eq!((world.threads(), world.open()), ((1, 0), vec![]), "{case}");
            assert_eq!(started["branch"], BRANCH, "{case}");
            assert_eq!(world.failed(), [""; 0], "{case}");
        }
    });
}

fn relay(go: RelayGo) -> Option<ProjectRelay> {
    Some(ProjectRelay {
        plan_profile: "planner".into(),
        implement_profile: "builder".into(),
        go,
    })
}

// it: sends the relay of the project with the start, once, even when the reply is lost
#[test]
fn sends_the_relay_of_the_project_with_the_start_once_even_when_the_reply_is_lost() {
    run(async {
        for (link, go) in [(Link::Up, RelayGo::Auto), (Link::LoseReply, RelayGo::Owner)] {
            let world = World::with(relay(go), true);
            world.mini.link.set(link);
            let started = start(&world.balancer(full()), &[]).await.unwrap();
            assert_eq!(world.threads(), (0, 1));
            assert_eq!(started["profile"], "planner");
            let there = &world.mini.env.storage;
            let relay = there.relay(started["thread"].as_str().unwrap()).unwrap();
            let relay = relay.expect("a relay there");
            assert_eq!(relay.plan_profile, "planner");
            assert_eq!(relay.implement_profile, "builder");
            assert_eq!(relay.go, Some(go), "its project there has no relay");
        }
    });
}

// it: starts here, on the relay of the project, what another machine cannot relay
#[test]
fn starts_here_on_the_relay_of_the_project_what_another_machine_cannot_relay() {
    run(async {
        for case in ["unknown", "older", "untrusted", "lost"] {
            let world = World::with(relay(RelayGo::Auto), case != "unknown");
            match case {
                "older" => world.mini.link.set(Link::Old),
                "lost" => world.mini.link.set(Link::LoseStart),
                "untrusted" => {
                    let known = format!("{}/.claude.json", world.mini.env.dir);
                    fs::write(known, r#"{"projects":{}}"#).unwrap();
                }
                _ => {}
            }
            let started = start(&world.balancer(full()), &[]).await.unwrap();
            assert!(world.mini.asked.borrow().contains(&START.to_string()));
            assert_eq!((world.threads(), world.open()), ((1, 0), vec![]), "{case}");
            let id = started["thread"].as_str().unwrap();
            let relay = world.hub.storage.relay(id).unwrap().expect(case);
            assert_eq!(relay.go, None, "{case}: the project here says it");
        }
    });
}

// it: asks nothing of a machine outside its hours and starts the thread here
#[test]
fn asks_nothing_of_a_machine_outside_its_hours_and_starts_the_thread_here() {
    run(async {
        for (hours, threads) in [
            ((120, 1080), (0, 1)),
            ((120, 1079), (1, 0)),
            ((1080, 120), (1, 0)),
            ((1079, 120), (0, 1)),
        ] {
            let world = World::new();
            let mut settings = full();
            settings.machines[0].hours = Some(hours);
            start(&world.balancer(settings), &[]).await.unwrap();
            assert_eq!(world.threads(), threads, "{hours:?}");
            let asked = world.mini.asked.borrow().len();
            assert_eq!(asked == 0, threads == (1, 0), "{hours:?}");
        }
    });
}

// it: keeps every other start here, without a word to the machines
#[test]
fn keeps_every_other_start_here_without_a_word_to_the_machines() {
    run(async {
        let world = World::new();
        let off = Balancer {
            enabled: false,
            ..full()
        };
        start(&world.balancer(off), &[("slug", json!("off"))])
            .await
            .unwrap();
        let balancer = world.balancer(full());
        let talk = [("slug", json!("talk")), ("discussion", json!(true))];
        start(&balancer, &talk).await.unwrap();
        let asked = params(&[("slug", json!("other"))]);
        let refused = balancer.start(&as_session("nobody"), Some(&asked)).await;
        assert!(refused.is_err(), "not the owner");
        for (more, reason) in [
            (vec![("slug", json!("Bad Slug"))], "slug must match"),
            (vec![("project", json!("p9"))], "unknown project p9"),
            (vec![("slug", json!("off"))], "already a live thread"),
        ] {
            let refused = why(start(&balancer, &more).await);
            assert!(refused.contains(reason), "{refused}");
        }
        assert_eq!(world.threads(), (2, 0));

        let queued = project_with(|project| {
            project.repos = world.project.repos.clone();
            project.queue = Some("one".into());
        });
        let env = setup(vec![queued.clone()]);
        let balancer = hub_with(&env, vec![queued], &world.mini, full(), FAST);
        let answer = start(&balancer, &[]).await.unwrap();
        assert_eq!(answer["queue"], "one", "{answer}");
        assert_eq!(*world.mini.asked.borrow(), [""; 0]);
        assert_eq!(world.open(), []);
        assert_eq!(env.storage.open_dispatches().unwrap(), []);
    });
}

#[test]
fn skips_a_silent_machine_on_the_next_start_and_starts_here() {
    run(async {
        let world = World::new();
        let pace = Pace {
            read: Pace::default().read,
            ..FAST
        };
        let mut settings = full();
        settings.machines.push(Declared {
            name: "spare".into(),
            ssh: "spare-alias".into(),
            ..settings.machines[0].clone()
        });
        let balancer = hub_with(
            &world.hub,
            vec![world.project.clone()],
            &world.mini,
            settings,
            pace,
        );
        world.mini.link.set(Link::SilentRead);

        for slug in ["first", "second"] {
            let started = start(&balancer, &[("slug", json!(slug))]).await.unwrap();
            assert_eq!(started["outcome"], "started");
            let here = world.hub.thread(started["thread"].as_str().unwrap());
            assert_eq!(here.slug, slug);
            assert_eq!(*world.mini.asked.borrow(), [READ, READ], "{slug}");
        }
        assert_eq!((world.threads(), world.open()), ((2, 0), vec![]));
    });
}

#[test]
fn skips_only_the_slow_project_until_its_own_probe_answers() {
    run(async {
        let projects = |project: ProjectSpec| {
            vec![
                project.clone(),
                ProjectSpec {
                    slug: "p2".into(),
                    ..project
                },
            ]
        };
        let here_projects = projects(web().0);
        let gh = fake_gh();
        let hub = with_gh(here_projects.clone(), &gh, false);
        let mini = mini(projects(web().0), false);
        let pace = Pace {
            read: Pace::default().read,
            poll: Duration::from_millis(250),
            ..FAST
        };
        let balancer = hub_with(&hub, here_projects, &mini, full(), pace);
        mini.link.set(Link::SlowProjectRead);
        start(&balancer, &[("slug", json!("slow"))]).await.unwrap();
        let follow = balancer.follow();

        tokio::time::timeout(pace.poll + pace.read, async {
            while mini
                .asked
                .borrow()
                .iter()
                .filter(|method| *method == READ)
                .count()
                < 2
            {
                sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("the background probe tries the slow read again");
        sleep(pace.read).await;

        let second = [("slug", json!("second"))];
        let started = tokio::time::timeout(pace.read, start(&balancer, &second))
            .await
            .expect("the second start skips the slow reading")
            .unwrap();
        assert_eq!(
            hub.thread(started["thread"].as_str().unwrap()).slug,
            "second"
        );

        let other = [("project", json!("p2")), ("slug", json!("other"))];
        let started = start(&balancer, &other).await.unwrap();
        assert_eq!(
            mini.env.thread(started["thread"].as_str().unwrap()).project,
            "p2"
        );

        let third = [("slug", json!("third"))];
        let started = tokio::time::timeout(pace.read, start(&balancer, &third))
            .await
            .expect("the other project does not clear the slow project's miss")
            .unwrap();
        assert_eq!(
            hub.thread(started["thread"].as_str().unwrap()).slug,
            "third"
        );

        mini.link.set(Link::LoseReply);
        tokio::time::timeout(Duration::from_secs(8), async {
            while !hub
                .log()
                .iter()
                .any(|line| line.ends_with("mini answers placement reads for p1 again"))
            {
                sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("a successful reading of the slow project clears its miss");
        let started = start(&balancer, &[]).await.unwrap();
        assert_eq!(
            mini.env.thread(started["thread"].as_str().unwrap()).project,
            "p1"
        );
        let open = hub.storage.open_dispatches().unwrap();
        assert_eq!(open.len(), 2);
        assert!(
            open.iter()
                .any(|dispatch| dispatch.thread.as_deref() == started["thread"].as_str())
        );
        assert_eq!(
            mini.asked
                .borrow()
                .iter()
                .filter(|method| *method == START)
                .count(),
            2
        );
        follow.abort();
    });
}

#[test]
fn keeps_asking_a_machine_that_answered_with_an_error() {
    run(async {
        let world = World::new();
        let balancer = world.balancer(full());
        world.mini.link.set(Link::ReadError);
        start(&balancer, &[("slug", json!("read-error"))])
            .await
            .unwrap();
        assert_eq!(world.threads(), (1, 0));
        world.mini.link.set(Link::Up);
        start(&balancer, &[]).await.unwrap();
        assert_eq!(world.threads(), (1, 1));
        assert_eq!(*world.mini.asked.borrow(), [READ, READ, START]);
    });
}

// it: starts here when the machine is paused or full, and says nothing of it
#[test]
fn starts_here_when_the_machine_is_paused_or_full_and_says_nothing_of_it() {
    run(async {
        let world = World::new();
        let balancer = world.balancer(full());
        let at = |slug: &str| [("slug", json!(slug))];
        world.mini.env.storage.set_paused(true).unwrap();
        start(&balancer, &at("paused")).await.unwrap();
        world.mini.env.storage.set_paused(false).unwrap();
        assert_eq!(world.threads(), (1, 0));
        for slug in ["one", "two", "three"] {
            start(&balancer, &at(slug)).await.unwrap();
        }
        assert_eq!(world.threads(), (2, 2), "two at once on mini");
        assert_eq!(world.failed(), [""; 0]);
    });
}

// it: sends from a machine whose load cannot be read, as a Mac, only when it keeps no thread
#[test]
fn sends_from_a_machine_whose_load_cannot_be_read_as_a_mac_only_when_it_keeps_no_thread() {
    run(async {
        let world = World::new();
        let sends = world.balancer(full());
        let keeps = world.balancer(Balancer {
            threads: None,
            ..full()
        });
        fs::remove_file(format!("{}/proc/meminfo", world.hub.dir)).unwrap();
        let why = "nothing leaves this machine: ";
        let kept = || world.hub.log().iter().any(|line| line.contains(why));
        start(&sends, &[("slug", json!("sent"))]).await.unwrap();
        assert_eq!((world.threads(), kept()), ((0, 1), false));
        start(&keeps, &[("slug", json!("kept"))]).await.unwrap();
        assert_eq!((world.threads(), kept()), ((1, 1), true));
    });
}

// it: sends nothing once the hub is paused or stops, even during the readings
#[test]
fn sends_nothing_once_the_hub_is_paused_or_stops_even_during_the_readings() {
    run(async {
        for (stops, said) in [(false, "the fleet is paused"), (true, "daemon stopped")] {
            let world = World::new();
            let balancer = world.balancer(full());
            let hub = Rc::clone(&world.hub.storage);
            let threads = Rc::clone(&world.hub.threads);
            let hook: Box<dyn Fn()> = Box::new(move || {
                let threads = Rc::clone(&threads);
                if stops {
                    tokio::task::spawn_local(async move { threads.stop().await });
                } else {
                    hub.set_paused(true).unwrap();
                }
            });
            world.mini.on_read.replace(Some(hook));
            assert_eq!(why(start(&balancer, &[]).await), said);
            assert_eq!((world.threads(), world.open()), ((0, 0), vec![]));
            assert_eq!(*world.mini.asked.borrow(), [READ]);
        }
    });
}

// it: starts here what the machine refuses, or shows why neither did
#[test]
fn starts_here_what_the_machine_refuses_or_shows_why_neither_did() {
    run(async {
        let world = World::new();
        let balancer = world.balancer(with_room(9));
        let taken = params(&[("discussion", json!(true))]);
        let there = &world.mini.env.threads;
        there.start(&owner(), Some(&taken)).await.unwrap();
        let started = start(&balancer, &[]).await.unwrap();
        assert_eq!(world.threads(), (1, 1));
        assert_eq!(
            world.hub.thread(started["thread"].as_str().unwrap()).slug,
            "fix-login"
        );
        assert_eq!((world.open(), world.failed().len()), (vec![], 0));

        let other = [("slug", json!("other"))];
        let taken = params(&[("discussion", json!(true)), other[0].clone()]);
        there.start(&owner(), Some(&taken)).await.unwrap();
        let hub = Rc::clone(&world.hub.storage);
        let pause: Box<dyn Fn()> = Box::new(move || hub.set_paused(true).unwrap());
        world.mini.on_start.replace(Some(pause));
        let refused = why(start(&balancer, &other).await);
        assert_eq!(refused, "the fleet is paused");
        assert_eq!(world.failed(), [refused]);
        assert_eq!((world.threads(), world.open()), ((1, 2), vec![]));
        world.hub.storage.set_paused(false).unwrap();
        world.mini.on_start.replace(None);
        start(&balancer, &other).await.unwrap();
        assert_eq!(world.failed(), [""; 0], "started again since");
    });
}

// it: starts here at once a start that never left
#[test]
fn starts_here_at_once_a_start_that_never_left() {
    run(async {
        let world = World::new();
        let balancer = world.balancer(full());
        let socket = PathBuf::from(&world.mini.env.dir).join("mini.sock");
        let gone: Box<dyn Fn()> = Box::new(move || fs::remove_file(&socket).unwrap());
        world.mini.on_read.replace(Some(gone));
        let started = start(&balancer, &[]).await.unwrap();
        assert_eq!(started["outcome"], "started");
        assert_eq!((world.threads(), world.open()), ((1, 0), vec![]));
        assert_eq!(world.failed(), [""; 0]);
        assert_eq!(*world.mini.asked.borrow(), [READ], "no question after it");
    });
}

// it: finds the thread again when its reply is lost, failed or slow to start included
#[test]
fn finds_the_thread_again_when_its_reply_is_lost_failed_or_slow_to_start_included() {
    run(async {
        let world = World::new();
        let balancer = world.balancer(full());
        world.mini.link.set(Link::LoseReply);
        let started = start(&balancer, &[]).await.unwrap();
        assert_eq!(world.threads(), (0, 1));
        let there = world.mini.env.thread(started["thread"].as_str().unwrap());
        assert_eq!(started["outcome"], "started");
        assert_eq!(started["session"], json!(there.session_id));
        assert_eq!(started["dir"], json!(there.dir));

        world.mini.link.set(Link::FailReply);
        let slug = [("slug", json!("unlucky"))];
        let started = start(&world.balancer(with_room(9)), &slug).await.unwrap();
        let there = world.mini.env.thread(started["thread"].as_str().unwrap());
        assert_eq!(there.slug, "unlucky");
        assert_eq!(world.threads(), (0, 2));
        world.mini.link.set(Link::LoseReply);
        let balancer = world.balancer(with_room(9));

        world.mini.env.panes.start_with.set("failed");
        let failed = why(start(&balancer, &[("slug", json!("failed"))]).await);
        assert!(failed.contains("herdr server is not running"), "{failed}");
        assert_eq!(world.threads(), (0, 3));

        world.mini.env.panes.start_with.set("started");
        let gate = fleet::daemon::tasks::spawn_tracked(std::future::pending());
        world.mini.env.panes.start_gate.replace(Some(gate));
        let pace = Pace {
            start: Duration::from_millis(500),
            ..FAST
        };
        let hub = hub_with(
            &world.hub,
            vec![world.project.clone()],
            &world.mini,
            with_room(9),
            pace,
        );
        let slow = start(&hub, &[("slug", json!("slow"))]).await.unwrap();
        assert_eq!(slow["outcome"], "pending", "{slow}");
        assert_eq!(world.threads(), (0, 4));
        assert_eq!(world.open(), [DispatchState::Started; 4]);
    });
}

// it: keeps the slug of a thread when its machine speaks of another one
#[test]
fn keeps_the_slug_of_a_thread_when_its_machine_speaks_of_another_one() {
    run(async {
        let world = World::new();
        let balancer = world.balancer(full());
        start(&balancer, &[]).await.unwrap();
        world.mini.link.set(Link::Stray);
        balancer.settle().await.unwrap();
        assert_eq!(world.open(), [DispatchState::Started]);
    });
}

// it: takes an answer that says two things or nothing for no answer, and a paused start for one to come
#[test]
fn takes_an_answer_that_says_two_things_or_nothing_for_no_answer_and_a_paused_start_for_one_to_come()
 {
    run(async {
        let world = World::new();
        let balancer = world.balancer(full());
        world.mini.link.set(Link::Garble);
        let unsure = why(start(&balancer, &[]).await);
        assert!(unsure.contains("not confirmed yet"), "{unsure}");
        balancer.settle().await.unwrap();
        assert_eq!(world.threads(), (0, 1));
        assert_eq!(world.open(), [DispatchState::Sent]);
        world.mini.link.set(Link::Up);
        balancer.settle().await.unwrap();
        assert_eq!(world.open(), [DispatchState::Started]);

        world.mini.env.panes.start_with.set("paused");
        let paused = start(&balancer, &[("slug", json!("paused"))]).await;
        assert_eq!(paused.unwrap()["outcome"], "paused");
        let open = world.hub.storage.open_dispatches().unwrap();
        assert_eq!(open[1].thread_state, Some(ThreadState::Starting));
        assert_eq!(world.threads(), (0, 2));
    });
}

// it: starts here what was lost on its way only once the machine refuses it for good
#[test]
fn starts_here_what_was_lost_on_its_way_only_once_the_machine_refuses_it_for_good() {
    run(async {
        let world = World::new();
        let balancer = world.balancer(full());
        let mini = &world.mini;
        let arrives = async |at: usize| {
            let late = mini.lost.borrow()[at].clone();
            let answer = mini.here.start(Some(&late)).await.unwrap();
            let refused = answer["refused"].as_str().unwrap().to_string();
            assert!(refused.contains("already settled"), "{refused}");
        };
        mini.link.set(Link::LoseStart);
        let settle = async {
            for _ in 0..20 {
                balancer.settle().await.unwrap();
            }
        };
        let (started, ()) = tokio::join!(start(&balancer, &[]), settle);
        let here = world
            .hub
            .thread(started.unwrap()["thread"].as_str().unwrap());
        assert_eq!(here.slug, "fix-login");
        arrives(0).await;
        assert_eq!((world.threads(), world.open()), ((1, 0), vec![]));
        assert_eq!(world.failed(), [""; 0]);

        mini.link.set(Link::Cut);
        let other = [("slug", json!("other"))];
        let unsure = why(start(&balancer, &other).await);
        assert!(unsure.contains("not confirmed yet"), "{unsure}");
        assert!(!unsure.contains("mini"), "{unsure}");
        balancer.settle().await.unwrap();
        assert_eq!(world.open(), [DispatchState::Sent], "no answer, no change");
        let taken = why(start(&balancer, &other).await);
        assert!(
            taken.contains("already a thread on another machine"),
            "{taken}"
        );

        let stranger = self::mini(vec![web().0], false);
        rusqlite::Connection::open(format!("{}/fleet.sqlite", stranger.env.dir))
            .unwrap()
            .execute("UPDATE journal_meta SET epoch = 'other'", [])
            .unwrap();
        let moved = hub_with(
            &world.hub,
            vec![world.project.clone()],
            &stranger,
            full(),
            FAST,
        );
        moved.settle().await.unwrap();
        assert_eq!(world.open(), [DispatchState::Sent], "another Fleet answers");

        mini.link.set(Link::Up);
        balancer.settle().await.unwrap();
        arrives(1).await;
        assert_eq!((world.threads(), world.open()), ((1, 0), vec![]));
        assert_eq!(world.failed(), ["no machine started it"]);
    });
}

// it: settles after a stop of the hub what it had sent, and starts nothing itself
#[test]
fn settles_after_a_stop_of_the_hub_what_it_had_sent_and_starts_nothing_itself() {
    run(async {
        let world = World::new();
        let stopped = async |link: Link, slug: &str| {
            world.mini.link.set(link);
            let balancer = world.balancer(full());
            let cut = Duration::from_millis(1500);
            let slug = [("slug", json!(slug))];
            let started = tokio::time::timeout(cut, start(&balancer, &slug)).await;
            assert!(started.is_err(), "the hub stops first");
        };
        stopped(Link::HangStart, "lost").await;
        assert_eq!(
            (world.threads(), world.open()),
            ((0, 0), vec![DispatchState::Sent])
        );

        let gate = fleet::daemon::tasks::spawn_tracked(std::future::pending());
        world.mini.env.panes.start_gate.replace(Some(gate));
        stopped(Link::Up, "there").await;
        assert_eq!(world.threads(), (0, 1));

        let again = world.balancer(Balancer::default());
        world.mini.link.set(Link::Down);
        again.settle().await.unwrap();
        assert_eq!(
            world.open(),
            [DispatchState::Sent; 2],
            "no answer, no change"
        );
        world.mini.link.set(Link::Up);
        again.settle().await.unwrap();
        assert_eq!(world.open(), [DispatchState::Started]);
        assert_eq!(world.failed(), ["no machine started it"]);
        assert_eq!(world.threads(), (0, 1));

        let there = world.hub.storage.open_dispatches().unwrap()[0]
            .thread
            .clone();
        let fields = ThreadFields::default();
        world
            .mini
            .env
            .storage
            .set_thread_state(&there.unwrap(), ThreadState::Resolved, &fields)
            .unwrap();
        again.settle().await.unwrap();
        assert_eq!(world.open(), []);
        start(&again, &[("slug", json!("there"))]).await.unwrap();
        assert_eq!(
            world.threads(),
            (1, 0),
            "its slug is free, and starts stay here"
        );
    });
}

// it: counts a start still on its way, even one that lands during the next reading
#[test]
fn counts_a_start_still_on_its_way_even_one_that_lands_during_the_next_reading() {
    run(async {
        for race in [false, true] {
            let world = World::new();
            if race {
                let hub = Rc::clone(&world.hub.storage);
                world.mini.race.replace(Some(hub));
            }
            let balancer = world.balancer(with_room(1));
            let slug = |name: &str| [("slug", json!(name))];
            let (first, second) = (slug("first"), slug("second"));
            let (first, second) = tokio::join!(start(&balancer, &first), start(&balancer, &second));
            first.unwrap();
            second.unwrap();
            assert_eq!(world.threads(), (1, 1), "{race}");
        }
    });
}

// it: relays a call of the owner alone, and sends nothing that its client would not wait for
#[test]
fn relays_a_call_of_the_owner_alone_and_sends_nothing_that_its_client_would_not_wait_for() {
    run(async {
        let world = World::new();
        let balancer = world.balancer(full());
        start(&balancer, &[]).await.unwrap();
        let mut methods = Methods::new();
        for name in ["thread-steer", "thread-stop"] {
            let method = Method {
                access: Access::Owner,
                handler: Rc::new(|_, _| Box::pin(async { Ok(json!("here")) })),
            };
            methods.insert(name.into(), method);
        }
        relay_methods(&mut methods, &world.hub.storage, &balancer);
        let call = async |method: &str, thread: &str, caller: Caller, late: u64| {
            let context = CallContext {
                caller: Rc::new(move || caller.clone()),
                signal: Rc::default(),
                late: false,
                since: Instant::now() - Duration::from_secs(late),
            };
            let asked = json!({ "id": thread, "request": "Go on." });
            (methods[method].handler)(Some(asked), context).await
        };
        let asked = || world.mini.asked.borrow().len();
        let before = asked();
        let unknown = Caller::Unknown { reason: "".into() };
        for (method, thread, caller) in [
            ("thread-steer", "fix-login", as_session("chief")),
            ("thread-steer", "fix-login", unknown),
            ("thread-steer", "other", owner()),
            ("thread-stop", "fix-login", owner()),
        ] {
            let answer = call(method, thread, caller, 0).await;
            assert_eq!(answer.unwrap(), "here", "{method} {thread}");
        }
        let slow = why(call("thread-steer", "fix-login", owner(), 9).await);
        assert!(slow.contains("nothing was sent"), "{slow}");
        assert_eq!(asked(), before);
        let _ = call("thread-steer", "fix-login", owner(), 0).await;
        assert_eq!(asked(), before + 1);
        assert_eq!(world.mini.asked.borrow()[before], CALL);
    });
}

// it: sends an answer to the one machine whose thread asked, and nowhere when two did
#[test]
fn sends_an_answer_to_the_one_machine_whose_thread_asked_and_nowhere_when_two_did() {
    run(async {
        let world = World::new();
        let balancer = world.balancer(full());
        let mut methods = Methods::new();
        let method = Method {
            access: Access::Owner,
            handler: Rc::new(|_, _| Box::pin(async { Ok(json!("here")) })),
        };
        methods.insert("answer-question".into(), method);
        let (hub, there) = (&world.hub.storage, &world.mini.env.storage);
        relay_methods(&mut methods, hub, &balancer);
        let answer = async |id: &str, caller: Caller| {
            let context = CallContext {
                caller: Rc::new(move || caller.clone()),
                signal: Rc::default(),
                late: false,
                since: Instant::now(),
            };
            let asked = json!({ "id": id, "text": "the first" });
            (methods["answer-question"].handler)(Some(asked), context).await
        };
        let sent = |method: &str| {
            let asked = world.mini.asked.borrow();
            asked.iter().filter(|one| *one == method).count()
        };
        assert_eq!(answer("q-there", owner()).await.unwrap(), "here");
        let started = start(&balancer, &[]).await.unwrap();
        let id = started["thread"].as_str().unwrap();
        for (storage, question) in [(hub, "q-here"), (there, "q-there")] {
            escalated(storage, question, id);
        }
        assert_eq!(answer("q-here", owner()).await.unwrap(), "here");
        let agent = as_session("chief");
        assert_eq!(answer("q-there", agent).await.unwrap(), "here");
        assert_eq!((sent(VIEW), sent(CALL)), (0, 0));
        let _ = answer("q-there", owner()).await;
        assert_eq!((sent(VIEW), sent(CALL)), (1, 1), "never seen before");
        balancer.look(0).await.unwrap();
        let _ = answer("q-there", owner()).await;
        assert_eq!((sent(VIEW), sent(CALL)), (2, 2), "seen");
        balancer.look(1).await.unwrap();
        assert_eq!(sent(VIEW), 3, "read again after an answer that failed");
        balancer.look(2).await.unwrap();
        assert_eq!(sent(VIEW), 3);
        let nowhere = why(answer("q-nowhere", owner()).await);
        assert!(nowhere.contains("is not here"), "{nowhere}");
        assert_eq!((sent(VIEW), sent(CALL)), (4, 2), "asked, nothing sent");

        let twin = NewDispatch {
            id: "d2".into(),
            project: "p1".into(),
            slug: "twin".into(),
            kind: ThreadKind::Thread,
            machine: "other".into(),
            ssh: "other".into(),
            fleet: there.journal_epoch().unwrap(),
            repo: "acme/web".into(),
            branch: None,
        };
        hub.record_dispatch(&twin).unwrap();
        hub.dispatch_started("d2", id, ThreadState::Working, None)
            .unwrap();
        rusqlite::Connection::open(format!("{}/fleet.sqlite", world.mini.env.dir))
            .unwrap()
            .execute(
                "INSERT INTO dispatch_receipts VALUES ('d2', ?1, '2026-12-31')",
                [id],
            )
            .unwrap();
        let both = why(answer("q-there", owner()).await);
        assert!(!both.contains("is ambiguous"), "one was seen: {both}");
        balancer.look(20_000).await.unwrap();
        let both = why(answer("q-there", owner()).await);
        assert!(both.contains("is ambiguous"), "{both}");
        assert_eq!(sent(CALL), 3, "nothing more");
    });
}

// it: says that a thread is on another machine rather than unknown, or an older one of that name
#[test]
fn says_that_a_thread_is_on_another_machine_rather_than_unknown_or_an_older_one_of_that_name() {
    run(async {
        let world = World::new();
        let hub = &world.hub.threads;
        let asked = params(&[("discussion", json!(true))]);
        let old = hub.start(&owner(), Some(&asked)).await.unwrap();
        let fields = ThreadFields::default();
        world
            .hub
            .storage
            .set_thread_state(&old.thread, ThreadState::Resolved, &fields)
            .unwrap();
        let started = start(&world.balancer(full()), &[]).await.unwrap();
        let id = started["thread"].as_str().unwrap();
        for reference in [id, "fix-login", "p1/fix-login"] {
            let asked = json!({ "id": reference });
            let there = "p1/fix-login is on another machine";
            let sleep = hub.sleep_owner(Some(&asked)).await.unwrap_err();
            assert!(sleep.message().starts_with(there), "{sleep}");
            let resolve = hub.resolve_for(&owner(), Some(&asked)).await.unwrap_err();
            assert!(resolve.message().starts_with(there), "{resolve}");
            let any = thread_of_ref(&world.hub.storage, reference).unwrap_err();
            assert!(any.message().starts_with(there), "{any}");
        }
        let cost = Cost {
            storage: Rc::clone(&world.hub.storage),
            homes: Homes {
                claude: world.hub.dir.clone(),
                pi: world.hub.dir.clone(),
                codex: world.hub.dir.clone(),
            },
            lock: Rc::default(),
            budget: Budget::default(),
        };
        let cost = cost.call(&owner(), Some(&json!({ "id": id }))).await;
        assert!(why(cost).contains("is on another machine"));
        assert_eq!(
            thread_of_ref(&world.hub.storage, &old.thread).unwrap().id,
            old.thread
        );
        let none = thread_of_ref(&world.hub.storage, "p1/other").unwrap_err();
        assert_eq!(none.message(), "unknown thread p1/other");
        assert_eq!(world.threads(), (0, 1));

        let same_name = [("slug", json!(old.thread))];
        start(&world.balancer(full()), &same_name).await.unwrap();
        assert_eq!(world.threads(), (0, 2));
        let by_id = thread_of_ref(&world.hub.storage, &old.thread).unwrap();
        assert_eq!(by_id.project, "p1");
        world
            .hub
            .storage
            .record_thread(&NewThread {
                id: "t2".into(),
                project: "p2".into(),
                slug: "fix-login".into(),
                dir: "/tmp".into(),
                task: "Fix it".into(),
                created_by: "owner".into(),
                repo: None,
                kind: None,
                parent: None,
                model: None,
                effort: None,
                harness: None,
                profile: None,
                done_when: None,
            })
            .unwrap();
        let both = thread_of_ref(&world.hub.storage, "fix-login").unwrap_err();
        assert_eq!(
            both.message(),
            "thread fix-login is ambiguous: p2/fix-login (t2), p1/fix-login on another machine"
        );
        let here = thread_of_ref(&world.hub.storage, "p2/fix-login").unwrap();
        assert_eq!(here.id, "t2");
    });
}

// it: shows the owner alone what a thread elsewhere says, read at its pace and kept while its machine is silent
#[test]
fn shows_the_owner_alone_what_a_thread_elsewhere_says_read_at_its_pace_and_kept_while_silent() {
    run(async {
        let world = World::new();
        let balancer = world.balancer(full());
        let started = start(&balancer, &[]).await.unwrap();
        let id = started["thread"].as_str().unwrap().to_string();
        let (hub, there) = (&world.hub.storage, &world.mini.env.storage);
        let asked = || {
            let asked = world.mini.asked.borrow();
            asked.iter().filter(|method| *method == VIEW).count()
        };
        let board = |hub: &Dispatcher, caller: &Caller, at: i64| {
            let row = |slug: &str| json!({ "thread": id, "project": "p1", "slug": slug });
            let mut board = json!({ "elsewhere": [row("fix-login"), row("same-id")] });
            hub.show(caller, &mut board, at);
            assert_ne!(board["elsewhere"][1]["view"]["is"], "shown");
            board
        };
        let view = |at: i64| board(&balancer, &owner(), at)["elsewhere"][0]["view"].clone();
        assert_eq!(view(0), json!({ "is": "unread" }));

        balancer.look(0).await.unwrap();
        let seen = view(0);
        assert_eq!(seen["is"], "shown");
        assert_eq!(seen["thread"]["state"], "working");
        assert_eq!(seen["thread"]["note"], Value::Null);
        there
            .set_thread_note(&id, Some(("MARK", "2026-12-31T00:00:00.000Z")))
            .unwrap();
        balancer.look(9_999).await.unwrap();
        assert_eq!(asked(), 1, "not before ten seconds");
        balancer.look(10_000).await.unwrap();
        assert_eq!((asked(), &view(0)["thread"]["note"]), (2, &json!("MARK")));
        let agent = board(&balancer, &as_session("s1"), 10_000).to_string();
        assert!(
            !agent.contains("view") && !agent.contains("MARK"),
            "{agent}"
        );

        for broken in [Link::Down, Link::Garble, Link::Old] {
            world.mini.link.set(broken);
            let fresh = world.balancer(full());
            fresh.look(0).await.unwrap();
            let unread = board(&fresh, &owner(), 0);
            assert_eq!(unread["elsewhere"][0]["view"], json!({ "is": "unread" }));
            let slept = ThreadFields::default();
            there
                .set_thread_state(&id, ThreadState::Sleeping, &slept)
                .unwrap();
            fresh.settle().await.unwrap();
            let read = hub.open_dispatches().unwrap()[0].thread_state;
            let settled = (broken == Link::Old).then_some(ThreadState::Sleeping);
            assert_eq!(read, settled.or(Some(ThreadState::Working)));
        }
        world.mini.link.set(Link::Down);
        for at in [20_000, 30_000] {
            balancer.look(at).await.unwrap();
        }
        let failed = world.hub.log();
        let failed = failed.iter().filter(|line| line.contains("cannot view"));
        assert_eq!(failed.count(), 4, "once for each hub");
        assert_eq!(view(99_999)["stale"], false);
        assert_eq!(view(100_000)["stale"], true);
        assert_eq!(view(9_999)["stale"], true, "the clock was set back");
        assert_eq!(view(100_000)["thread"]["note"], "MARK");

        start(&balancer, &[("slug", json!("outage"))])
            .await
            .unwrap();
        assert_eq!(world.threads(), (1, 1));
        assert_eq!(world.open(), [DispatchState::Started]);
        world.mini.link.set(Link::Up);
        let fields = ThreadFields::default();
        there
            .set_thread_state(&id, ThreadState::Resolved, &fields)
            .unwrap();
        there.set_thread_kept(&id, Some("not pushed")).unwrap();
        balancer.settle().await.unwrap();
        balancer.look(110_000).await.unwrap();
        assert_eq!(view(110_000)["thread"]["kept"], "not pushed");
        assert_eq!(
            hub.open_dispatches().unwrap()[0].thread_state,
            Some(ThreadState::Resolved)
        );
        assert_eq!(world.threads(), (1, 1));
        let before = asked();
        balancer.look(139_999).await.unwrap();
        assert_eq!(asked(), before, "a kept worktree is read less");
        let (closing, open) = (Rc::clone(hub), hub.open_dispatches().unwrap()[0].id.clone());
        *world.mini.on_view.borrow_mut() = Some(Box::new(move || {
            assert!(closing.close_dispatch(&open).unwrap());
        }));
        balancer.look(140_000).await.unwrap();
        *world.mini.on_view.borrow_mut() = None;
        assert_eq!(asked(), before + 1);
        assert_eq!(view(140_000), json!({ "is": "unread" }), "it was over");
    });
}

/// A proposal of `agent` that waits for the owner in this database.
fn proposed(raw: &rusqlite::Connection, id: &str, agent: &str, status: &str) {
    let added = raw.execute(
        "INSERT INTO proposals (id, agent, project, chain, digest, session_id, tool, args, summary, preconditions, status, created_at, expires_at, decider_at)
         SELECT ?1, ?2, project, ?1, ?1, session_id, 'gh.comment', '{}', 'Say ' || ?1, '[]', ?3, created_at, '2099-01-01T00:00:00.000Z', created_at FROM threads LIMIT 1",
        [id, agent, status],
    );
    assert_eq!(added.unwrap(), 1);
}

// it: lists the proposals that wait elsewhere, once their thread is over too
#[test]
fn lists_the_proposals_that_wait_elsewhere_once_their_thread_is_over_too() {
    run(async {
        let world = World::new();
        let balancer = world.balancer(full());
        let started = start(&balancer, &[]).await.unwrap();
        let id = started["thread"].as_str().unwrap();
        let there = &world.mini.env.storage;
        let waiting = |at: i64| {
            let mut board = json!({});
            balancer.show(&owner(), &mut board, at);
            assert_eq!(board.get("elsewhere"), None);
            board.get("proposalsElsewhere").cloned()
        };
        balancer.look(0).await.unwrap();
        assert_eq!(waiting(0), None);

        there
            .set_thread_state(id, ThreadState::Resolved, &ThreadFields::default())
            .unwrap();
        let raw =
            rusqlite::Connection::open(format!("{}/fleet.sqlite", world.mini.env.dir)).unwrap();
        proposed(&raw, "p", id, "pending");
        balancer.settle().await.unwrap();
        assert_eq!(world.open(), []);
        world.mini.link.set(Link::Down);
        balancer.look(500).await.unwrap();
        let unread = json!({ "items": [], "count": 0, "stale": 0, "unread": true });
        assert_eq!(waiting(500), Some(unread), "it may have left one");
        world.mini.link.set(Link::Up);
        balancer.look(30_499).await.unwrap();
        assert_eq!(waiting(30_499).unwrap()["unread"], true);
        balancer.look(30_500).await.unwrap();
        assert_eq!(waiting(30_500).unwrap()["count"], 1);
        balancer.look(1_000).await.unwrap();
        let dispatch = there.placed_by(id).unwrap();
        let one = |stale: bool| {
            let row = json!({
                "id": "p", "agent": id, "project": "p1", "tool": "gh.comment", "args": "{}",
                "summary": "Say p", "expiresAt": "2099-01-01T00:00:00.000Z",
                "dispatch": dispatch, "status": "pending",
            });
            Some(json!({ "items": [row], "count": 1, "stale": u8::from(stale), "unread": false }))
        };
        assert_eq!(waiting(1_000), one(false), "read again once it is over");
        assert_eq!(waiting(91_000), one(true));
        assert_eq!(waiting(999), one(true), "the clock was set back");
        let mut agent = json!({});
        balancer.show(&as_session("s1"), &mut agent, 1_000);
        assert_eq!(agent, json!({}));

        let fresh = world.balancer(full());
        let after = |at: i64| {
            let mut board = json!({});
            fresh.show(&owner(), &mut board, at);
            board["proposalsElsewhere"].clone()
        };
        assert_eq!(after(0), Value::Null, "not asked yet");
        world.mini.link.set(Link::Down);
        fresh.look(0).await.unwrap();
        let unread = json!({ "items": [], "count": 0, "stale": 0, "unread": true });
        assert_eq!(after(0), unread, "a proposal may wait there");
        world.mini.link.set(Link::Up);
        fresh.look(29_999).await.unwrap();
        assert_eq!(after(29_999), unread);
        fresh.look(30_000).await.unwrap();
        assert_eq!(Some(after(30_000)), one(false), "after a restart");

        raw.execute("UPDATE proposals SET status = 'done'", [])
            .unwrap();
        balancer.look(30_999).await.unwrap();
        assert_eq!(waiting(30_999), one(false));
        balancer.look(31_000).await.unwrap();
        assert_eq!(waiting(31_000), None);
        let asked = || world.mini.asked.borrow().len();
        let before = asked();
        balancer.look(330_999).await.unwrap();
        assert_eq!(asked(), before, "nothing waits there any more");
        balancer.look(331_000).await.unwrap();
        assert_eq!(asked(), before + 1);

        raw.execute("UPDATE proposals SET status = 'pending'", [])
            .unwrap();
        let twin = NewDispatch {
            id: "d2".into(),
            project: "p1".into(),
            slug: "twin".into(),
            kind: ThreadKind::Thread,
            machine: "mini-by-vpn".into(),
            ssh: "mini-by-vpn".into(),
            fleet: there.journal_epoch().unwrap(),
            repo: "acme/web".into(),
            branch: None,
        };
        let hub = &world.hub.storage;
        hub.record_dispatch(&twin).unwrap();
        hub.dispatch_started("d2", "t2", ThreadState::Working, None)
            .unwrap();
        balancer.look(700_000).await.unwrap();
        assert_eq!(asked(), before + 3);
        assert_eq!(waiting(700_000), one(false), "one Fleet by two names");
        raw.execute("UPDATE proposals SET status = 'done'", [])
            .unwrap();
        balancer.look(800_000).await.unwrap();
        assert_eq!(waiting(800_000), None);
        raw.execute("UPDATE proposals SET status = 'pending'", [])
            .unwrap();
        let script = fs::read_to_string(&world.mini.ssh).unwrap();
        let cut = "#!/bin/sh\ncase \"$*\" in *mini-by-vpn*) exit 255;; esac\n";
        fs::write(&world.mini.ssh, script.replace("#!/bin/sh\n", cut)).unwrap();
        balancer.look(100_000).await.unwrap();
        for at in [100_000, 129_999, 800_000] {
            let read = waiting(at).map(|seen| seen["count"].clone());
            assert_eq!(read, Some(json!(1)), "the clock was set back: {at}");
        }

        rusqlite::Connection::open(format!("{}/fleet.sqlite", world.hub.dir))
            .unwrap()
            .execute("UPDATE dispatches SET fleet = 'gone', state = 'closed'", [])
            .unwrap();
        let before = asked();
        for at in [900_000, 1_199_999] {
            fresh.look(at).await.unwrap();
            assert_eq!(asked(), before + 1, "asked once");
            assert_eq!(after(at), Value::Null, "its database was replaced");
        }

        let no = json!({ "ok": false, "code": "refused", "error": "this is not the Fleet that was read" });
        let real = there.journal_epoch().unwrap();
        for (rows, stand_in, count, unread) in [
            (
                "UPDATE dispatches SET ssh = 'mini-by-vpn' WHERE id = 'd2'",
                format!(
                    "case \"$*\" in *mini-by-vpn*) echo ready; read -r asked; echo '{no}'; exit 0;; esac"
                ),
                1,
                false,
            ),
            (
                "UPDATE dispatches SET fleet = 'gone' WHERE id = 'd2'",
                format!(
                    "echo ready; read -r asked; case \"$asked\" in *gone*) echo '{no}';; esac; exit 0"
                ),
                0,
                true,
            ),
        ] {
            let raw =
                rusqlite::Connection::open(format!("{}/fleet.sqlite", world.hub.dir)).unwrap();
            raw.execute(
                "UPDATE dispatches SET state = 'closed', ssh = 'mini-alias', fleet = ?1",
                [&real],
            )
            .unwrap();
            raw.execute(rows, []).unwrap();
            let text = script.replace("#!/bin/sh\n", &format!("#!/bin/sh\n{stand_in}\n"));
            fs::write(&world.mini.ssh, text).unwrap();
            let mut settings = full();
            let mut other = settings.machines[0].clone();
            other.ssh = "mini-by-vpn".into();
            settings.machines.push(other);
            let hub = world.balancer(settings);
            hub.look(0).await.unwrap();
            let mut board = json!({});
            hub.show(&owner(), &mut board, 0);
            let seen = &board["proposalsElsewhere"];
            assert_eq!(
                (&seen["count"], &seen["unread"]),
                (&json!(count), &json!(unread)),
                "{rows}"
            );
        }
    });
}

// it: forgets the proposals of a replaced database, though a thread placed there is still open here
#[test]
fn forgets_the_proposals_of_a_replaced_database_though_a_thread_placed_there_is_still_open_here() {
    run(async {
        let world = World::new();
        let balancer = world.balancer(full());
        let started = start(&balancer, &[]).await.unwrap();
        let raw =
            rusqlite::Connection::open(format!("{}/fleet.sqlite", world.mini.env.dir)).unwrap();
        proposed(&raw, "p", started["thread"].as_str().unwrap(), "pending");
        let waiting = |at: i64| {
            let mut board = json!({});
            balancer.show(&owner(), &mut board, at);
            board["proposalsElsewhere"]["count"].clone()
        };
        balancer.look(0).await.unwrap();
        assert_eq!(waiting(0), 1);
        let no = json!({ "ok": false, "code": "refused", "error": "this is not the Fleet that was read" });
        let replaced = format!("#!/bin/sh\necho ready; read -r asked; echo '{no}'\n");
        fs::write(&world.mini.ssh, replaced).unwrap();
        balancer.look(400_000).await.unwrap();
        assert_eq!(world.open(), [DispatchState::Started]);
        assert_eq!(waiting(400_000), Value::Null);
    });
}

/// A hub and the machine `mini`, each with a real daemon to start. The
/// stand-in for ssh notes each request, and obeys the files `off`, `lose` and `say`.
#[cfg(target_os = "linux")]
struct Pair {
    root: tempfile::TempDir,
    _herdrs: [platform::FakeHerdr; 2],
    hub: common::support::Setup,
    mini: common::support::Setup,
}

#[cfg(target_os = "linux")]
impl Pair {
    fn new() -> Self {
        let root = temp_dir();
        let herdrs = [platform::fake_herdr(), platform::fake_herdr()];
        let [here, there] = ["here", "there"].map(|name| root.path().join(name));
        let balancer = "[balancer]\nenabled = true\nthreads = 1\nmin-memory-gb = 1\nmin-disk-gb = 1\n[[balancer.machines]]\nname = \"mini\"\nssh = \"mini\"\nthreads = 4\ncode = true\n";
        let hub = installed(&here, &herdrs[0], balancer, &web().0.repos[0]);
        let mini = installed(&there, &herdrs[1], "", &web().0.repos[0]);
        Self {
            root,
            _herdrs: herdrs,
            hub,
            mini,
        }
    }

    fn file(&self, name: &str) -> PathBuf {
        self.root.path().join(name)
    }

    /// The daemon of `mini`, then the hub that reaches it.
    async fn start(&self) -> [fleet::daemon::daemon::Daemon; 2] {
        self.start_with("", |_| {}).await
    }

    async fn start_with(
        &self,
        ssh_setup: &str,
        configure: impl FnOnce(&mut fleet::daemon::daemon::DaemonOptions),
    ) -> [fleet::daemon::daemon::Daemon; 2] {
        use fleet::daemon::daemon::start_daemon;
        let mut options = self.mini.options();
        options.proc = Some(machines::proc(&self.file("there")));
        let there = start_daemon(options).await.unwrap();
        let script = format!(
            "#!/bin/sh\n[ \"$2\" = -V ] && exit 0\n{ssh_setup}\n[ -e '{}' ] && exit 255\nexport FLEET_SOCKET='{}'\n[ -e '{}' ] && {{ head -n 1 | tee -a '{asked}' | '{fleet}' machine serve 2>/dev/null | head -n 1; exit 0; }}\n[ -e '{say}' ] && {{ echo ready; head -n 1 >> '{asked}'; cat '{say}'; exit 0; }}\nhead -n 1 | tee -a '{asked}' | '{fleet}' machine serve\n",
            self.file("off").display(),
            there.socket_path.display(),
            self.file("lose").display(),
            say = self.file("say").display(),
            asked = self.file("asked").display(),
            fleet = env!("CARGO_BIN_EXE_fleet"),
        );
        fs::write(self.file("ssh"), script).unwrap();
        fs::set_permissions(self.file("ssh"), fs::Permissions::from_mode(0o755)).unwrap();
        let mut options = self.hub.options();
        options.ssh = Some(self.file("ssh"));
        options.proc = Some(machines::proc(&self.file("here")));
        configure(&mut options);
        [there, start_daemon(options).await.unwrap()]
    }

    /// The requests that reached the link, but for those that come on their own.
    fn calls(&self) -> usize {
        let asked = fs::read_to_string(self.file("asked")).unwrap_or_default();
        let own = [r#""method":"machine-view""#, r#""method":"machine-settle""#];
        let sent = |line: &&str| !own.iter().any(|method| line.contains(method));
        asked.lines().filter(sent).count()
    }

    fn storage(setup: &common::support::Setup) -> Storage {
        common::database::open_storage(setup.data_dir().join("fleet.sqlite")).unwrap()
    }
}

#[cfg(target_os = "linux")]
#[test]
fn skips_a_silent_kept_login_until_a_placement_probe_answers() {
    run(async {
        let pair = Pair::new();
        let login = pair.file("login");
        let master = format!(
            r#"case " $* " in
    *" -M "*)
        until [ "$1" = -S ]; do shift; done
        until [ -e '{}' ]; do sleep 0.05; done
        exec '{}' -e 'require("net").createServer().listen(process.argv[1])' "$2"
        ;;
esac"#,
            login.display(),
            platform::node_path().display(),
        );
        let lines = Rc::new(RefCell::new(Vec::new()));
        let [there, here] = pair
            .start_with(&master, |options| {
                options.keep_injected_ssh = true;
                let lines = Rc::clone(&lines);
                options.log = Some(Rc::new(move |line| {
                    lines.borrow_mut().push(line.to_owned())
                }));
            })
            .await;

        for slug in ["first", "second"] {
            let reply = request(
                &here.socket_path,
                "thread-start",
                json!({ "project": "p1", "slug": slug, "task": "Do it." }),
            )
            .await;
            assert_eq!(reply["ok"], true, "{reply}");
        }
        assert!(
            Pair::storage(&pair.hub)
                .open_dispatches()
                .unwrap()
                .is_empty()
        );
        let misses = lines
            .borrow()
            .iter()
            .filter(|line| line.ends_with("mini takes nothing: SSH login still in progress"))
            .count();
        assert_eq!(misses, 1, "the second start skips the silent login");

        fs::write(login, "").unwrap();
        tokio::time::timeout(Duration::from_secs(16), async {
            while !lines
                .borrow()
                .iter()
                .any(|line| line.ends_with("mini answers placement reads for p1 again"))
            {
                sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("a probe clears the login miss");
        let reply = request(
            &here.socket_path,
            "thread-start",
            json!({ "project": "p1", "slug": "third", "task": "Do it." }),
        )
        .await;
        assert_eq!(reply["ok"], true, "{reply}");
        assert_eq!(
            Pair::storage(&pair.mini)
                .live_threads(None, 9)
                .unwrap()
                .items[0]
                .slug,
            "third"
        );
        here.stop().await.unwrap();
        there.stop().await.unwrap();
    });
}

/// Starts `one` here, then `two`, which leaves for `mini`.
#[cfg(target_os = "linux")]
async fn start_one_here_and_one_there(hub: &std::path::Path) {
    let stays = params(&[("slug", json!("one")), ("plan", json!(true))]);
    let leaves = params(&[("slug", json!("two"))]);
    for start in [stays, leaves] {
        let reply = request(hub, "thread-start", start).await;
        assert_eq!(reply["ok"], true, "{reply}");
    }
}

// it: places a start between two daemons, and finds it again after both restart
#[cfg(target_os = "linux")]
#[test]
fn places_a_start_between_two_daemons_and_finds_it_again_after_both_restart() {
    run(async {
        let pair = Pair::new();
        let [there, here] = pair.start().await;
        start_one_here_and_one_there(&here.socket_path).await;
        here.stop().await.unwrap();
        there.stop().await.unwrap();

        let [there, here] = pair.start().await;
        let slugs = |setup: &common::support::Setup| {
            let live = Pair::storage(setup).live_threads(None, 9).unwrap().items;
            live.into_iter()
                .map(|thread| thread.slug)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            (slugs(&pair.hub), slugs(&pair.mini)),
            (vec!["one".into()], vec!["two".into()])
        );
        let board = request(&here.socket_path, "board", json!({})).await;
        assert_eq!(board["ok"], true, "{board}");
        let board = &board["result"];
        assert_eq!(board["elsewhere"][0]["slug"], "two", "{board}");
        assert_eq!(board["elsewhere"][0]["stale"], false);
        assert_eq!(board.get("lostStarts"), None);
        let mini = Pair::storage(&pair.mini);
        let id = mini.live_threads(None, 9).unwrap().items[0].id.clone();
        let end = Instant::now() + Duration::from_secs(20);
        loop {
            let board = request(&here.socket_path, "board", json!({})).await;
            let view = &board["result"]["elsewhere"][0]["view"];
            if view["is"] == "shown" {
                assert_eq!(view["thread"]["id"], json!(id));
                break;
            }
            assert!(Instant::now() < end, "{board}");
            sleep(Duration::from_millis(50)).await;
        }
        here.stop().await.unwrap();
        there.stop().await.unwrap();
    });
}

// it: shows and answers a question of a thread on another machine as one of here
#[cfg(target_os = "linux")]
#[test]
fn shows_and_answers_a_question_of_a_thread_on_another_machine_as_one_of_here() {
    run(async {
        let pair = Pair::new();
        let [there, here] = pair.start().await;
        start_one_here_and_one_there(&here.socket_path).await;
        let mini = Pair::storage(&pair.mini);
        let id = mini.live_threads(None, 9).unwrap().items[0].id.clone();
        for question in ["q-first", "q-second"] {
            escalated(&mini, question, &id);
        }
        let cli = async |socket: &std::path::Path, args: &[&str]| {
            let output = tokio::process::Command::new(env!("CARGO_BIN_EXE_fleet"))
                .args(args)
                .env("FLEET_SOCKET", socket)
                .env_remove("FLEET_SESSION_ID")
                .output()
                .await
                .unwrap();
            let said = String::from_utf8([output.stdout, output.stderr].concat()).unwrap();
            assert!(!said.contains("mini"), "names no machine: {said}");
            (output.status.success(), said)
        };
        let socket = here.socket_path.clone();
        let end = Instant::now() + Duration::from_secs(20);
        let said = loop {
            let (ok, said) = cli(&socket, &["topo"]).await;
            assert!(ok, "{said}");
            if said.contains("q-second") {
                break said;
            }
            assert!(Instant::now() < end, "{said}");
            sleep(Duration::from_millis(50)).await;
        };
        assert_eq!(said.matches("\nquestion q-first: ").count(), 1, "{said}");
        assert!(!said.contains("on another machine"), "{said}");

        let (ok, said) = cli(&socket, &["context", "--question", "q-first"]).await;
        assert!(ok && said.contains("Which one for q-first?"), "{said}");
        let answer = |id: &'static str| ["answer-question", id, "--text", "the first"];
        let seen = async || {
            let item = request(&socket, "item", json!({ "id": "q-first" })).await;
            let seen = item["result"]["question"]["seen"].as_str();
            seen.unwrap_or_else(|| panic!("{item}")).to_string()
        };
        let older = seen().await;
        rusqlite::Connection::open(pair.mini.data_dir().join("fleet.sqlite"))
            .unwrap()
            .execute(
                "UPDATE questions SET escalation = 'Which one now?' WHERE id = 'q-first'",
                [],
            )
            .unwrap();
        let newer = seen().await;
        for (seen, shows, why) in [
            (
                &older,
                "Which one for q-first?",
                "changed since you opened it",
            ),
            (&newer, "Another one?", "--shows does not match"),
        ] {
            let mut asked = answer("q-first").to_vec();
            asked.extend(["--seen", seen, "--shows", shows]);
            let (ok, said) = cli(&socket, &asked).await;
            assert!(!ok && said.contains(why), "{said}");
        }
        let given = |id: &str| mini.question(id).unwrap().unwrap().answer;
        assert_eq!(given("q-first"), None);
        let mut asked = answer("q-first").to_vec();
        asked.extend(["--seen", &newer, "--shows", "Which one for q-first?"]);
        let (ok, said) = cli(&socket, &asked).await;
        assert!(ok, "{said}");
        assert_eq!(given("q-first").unwrap().text.as_deref(), Some("the first"));
        let (_, said) = cli(&socket, &["topo"]).await;
        assert!(
            !said.contains("q-first") && said.contains("q-second"),
            "{said}"
        );
        let (ok, said) = cli(&socket, &answer("q-first")).await;
        assert!(!ok && !said.contains("is not here"), "{said}");
        let (ok, said) = cli(&socket, &answer("q-nowhere")).await;
        assert!(!ok && said.contains("q-nowhere is not here"), "{said}");
        here.stop().await.unwrap();
        there.stop().await.unwrap();

        fs::write(pair.file("off"), "").unwrap();
        let [there, here] = pair.start().await;
        let socket = here.socket_path.clone();
        let (ok, said) = cli(&socket, &answer("q-second")).await;
        assert!(!ok && said.contains("does not answer"), "{said}");
        fs::remove_file(pair.file("off")).unwrap();
        let (ok, said) = cli(&socket, &answer("q-second")).await;
        assert!(ok, "never seen by this daemon: {said}");
        assert!(given("q-second").is_some());
        here.stop().await.unwrap();
        there.stop().await.unwrap();
    });
}

// it: decides a proposal of a thread on another machine as one of here, once, its thread over or not
#[cfg(target_os = "linux")]
#[test]
fn decides_a_proposal_of_a_thread_on_another_machine_as_one_of_here_once_its_thread_over_or_not() {
    run(async {
        let pair = Pair::new();
        let [there, here] = pair.start().await;
        start_one_here_and_one_there(&here.socket_path).await;
        let mini = Pair::storage(&pair.mini);
        let id = mini.live_threads(None, 9).unwrap().items[0].id.clone();
        let raw = rusqlite::Connection::open(pair.mini.data_dir().join("fleet.sqlite")).unwrap();
        for (proposal, agent, status) in [
            ("p-yes", id.as_str(), "pending"),
            ("p-no", &id, "pending"),
            ("p-lost", &id, "pending"),
            ("p-after", &id, "pending"),
            ("p-line", &id, "pending"),
            ("p-effect", &id, "unknown"),
            ("p-local", "publisher", "pending"),
        ] {
            proposed(&raw, proposal, agent, status);
        }
        let args = json!({ "scope": "project", "owner": "p1", "text": "Tests run on SQLite." })
            .to_string();
        raw.execute(
            "UPDATE proposals SET tool = 'fleet.remember', args = ?1 WHERE id = 'p-line'",
            [args],
        )
        .unwrap();
        let cli = async |socket: &std::path::Path, args: &[&str]| {
            let output = tokio::process::Command::new(env!("CARGO_BIN_EXE_fleet"))
                .args(args)
                .env("FLEET_SOCKET", socket)
                .env_remove("FLEET_SESSION_ID")
                .output()
                .await
                .unwrap();
            let said = String::from_utf8([output.stdout, output.stderr].concat()).unwrap();
            assert!(!said.contains("mini"), "names no machine: {said}");
            (output.status.success(), said)
        };
        let socket = here.socket_path.clone();
        let end = Instant::now() + Duration::from_secs(20);
        let said = loop {
            let (ok, said) = cli(&socket, &["topo"]).await;
            assert!(ok, "{said}");
            if said.contains("p-effect") {
                break said;
            }
            assert!(Instant::now() < end, "{said}");
            sleep(Duration::from_millis(50)).await;
        };
        for waits in ["p-yes", "p-no", "p-lost", "p-after"] {
            assert!(said.contains(waits), "{waits}: {said}");
        }
        assert!(!said.contains("p-local"), "{said}");
        assert!(!said.contains("on another machine"), "{said}");

        let status = |id: &str| mini.proposal(id).unwrap().unwrap();
        let (ok, said) = cli(&socket, &["context", "--proposal", "p-yes"]).await;
        assert!(ok && said.contains("Say p-yes"), "{said}");
        let line = "remember for project p1: Tests run on SQLite.";
        for (shows, taken) in [("remember for project p1: No.", false), (line, true)] {
            let (ok, said) = cli(&socket, &["approve", "p-line", "--shows", shows]).await;
            assert_eq!(ok, taken, "{said}");
            assert!(taken || said.contains("--shows does not match"), "{said}");
            assert_eq!(status("p-line").decision.is_some(), taken);
        }
        let (ok, said) = cli(&socket, &["approve", "p-yes"]).await;
        assert!(ok, "{said}");
        assert!(status("p-yes").decision.unwrap().reason.is_none());
        let (_, said) = cli(&socket, &["topo"]).await;
        assert!(!said.contains("p-yes") && said.contains("p-no"), "{said}");
        let no = ["reject", "p-no", "--reason", "style", "--note", "Not now."];
        let (ok, said) = cli(&socket, &no).await;
        assert!(ok, "{said}");
        let told = status("p-no").decision.unwrap().note;
        assert_eq!(told.as_deref(), Some("Not now."));
        let (ok, said) = cli(&socket, &["settle", "p-effect", "done"]).await;
        assert!(ok, "{said}");
        assert_eq!(status("p-effect").status.as_str(), "done");
        let before = pair.calls();
        for other in ["p-local", "p-nowhere"] {
            let (ok, said) = cli(&socket, &["approve", other]).await;
            assert!(!ok && said.contains("is not here"), "{said}");
        }
        assert!(status("p-local").decision.is_none());
        assert_eq!(pair.calls(), before);

        fs::write(pair.file("lose"), "").unwrap();
        let before = pair.calls();
        let (ok, said) = cli(&socket, &["approve", "p-lost"]).await;
        assert_eq!(pair.calls(), before + 1, "sent once");
        let read = "not confirmed; read it with `fleet context --proposal p-lost`";
        assert!(!ok && said.contains(read), "{said}");
        fs::remove_file(pair.file("lose")).unwrap();
        let first = status("p-lost").decision;
        assert!(first.is_some());
        let end = Instant::now() + Duration::from_secs(20);
        loop {
            let (ok, said) = cli(&socket, &["topo"]).await;
            assert!(ok && Instant::now() < end, "{said}");
            if !said.contains("p-lost") {
                break;
            }
            sleep(Duration::from_millis(50)).await;
        }
        let (ok, said) = cli(&socket, &["approve", "p-lost"]).await;
        assert!(!ok && said.contains("proposal p-lost is "), "{said}");
        assert_eq!(status("p-lost").decision, first);

        for how in ["--no-report", "--discard"] {
            let (ok, said) = cli(&socket, &["thread", "resolve", "two", how]).await;
            assert!(ok, "{said}");
        }
        assert_eq!(Pair::storage(&pair.hub).open_dispatches().unwrap(), []);
        here.stop().await.unwrap();
        there.stop().await.unwrap();
        let [there, here] = pair.start().await;
        let (ok, said) = cli(&here.socket_path, &["approve", "p-after"]).await;
        assert!(ok, "never seen by this daemon: {said}");
        assert!(status("p-after").decision.is_some());
        here.stop().await.unwrap();
        there.stop().await.unwrap();
    });
}

// it: drives a thread on another machine from the command line as one of here
#[cfg(target_os = "linux")]
#[test]
fn drives_a_thread_on_another_machine_from_the_command_line_as_one_of_here() {
    run(async {
        let pair = Pair::new();
        let [there, here] = pair.start().await;
        start_one_here_and_one_there(&here.socket_path).await;
        let (hub, mini) = (Pair::storage(&pair.hub), Pair::storage(&pair.mini));
        let id = mini.live_threads(None, 9).unwrap().items[0].id.clone();
        let cli = async |args: &[&str]| {
            let output = tokio::process::Command::new(env!("CARGO_BIN_EXE_fleet"))
                .args(args)
                .env("FLEET_SOCKET", &here.socket_path)
                .env_remove("FLEET_SESSION_ID")
                .output()
                .await
                .unwrap();
            let said = [output.stdout, output.stderr].concat();
            let said = String::from_utf8(said).unwrap();
            assert!(!said.contains("mini"), "names no machine: {said}");
            (output.status.success(), said)
        };
        let events = |storage: &Storage| storage.recent_source_events(20).unwrap().len();
        let steer =
            async |thread: &str| cli(&["thread", "steer", thread, "--request", "Go on."]).await;

        let before = pair.calls();
        assert!(steer("one").await.0);
        assert!(cli(&["context", "--thread", "one"]).await.0);
        assert_eq!(pair.calls(), before, "a thread of here asks nobody");
        assert_eq!((events(&hub), events(&mini)), (1, 0));

        for (at, name) in [id.as_str(), "two", "p1/two"].into_iter().enumerate() {
            let (ok, said) = steer(name).await;
            assert!(ok, "{said}");
            assert_eq!((events(&hub), events(&mini)), (1, at + 1));
        }
        let (ok, said) = cli(&["context", "--thread", "two"]).await;
        assert!(ok && said.contains(&id), "{said}");
        let (ok, said) = cli(&["thread", "cost", &id]).await;
        assert!(ok, "{said}");
        assert_eq!(pair.calls(), before + 5, "one call for each");

        fs::write(pair.file("off"), "").unwrap();
        let (ok, said) = steer("two").await;
        assert!(!ok && said.contains("nothing was sent"), "{said}");
        fs::remove_file(pair.file("off")).unwrap();
        assert_eq!((events(&hub), events(&mini)), (1, 3));

        fs::write(pair.file("lose"), "").unwrap();
        let (ok, said) = steer("two").await;
        assert!(!ok && said.contains("not confirmed"), "{said}");
        fs::remove_file(pair.file("lose")).unwrap();
        assert_eq!((events(&hub), events(&mini)), (1, 4), "sent once");

        let before = pair.calls();
        for (at, (code, told)) in [
            ("unavailable", "nothing was done"),
            ("storage", "the disk is full"),
            ("refused", "the disk is full"),
        ]
        .into_iter()
        .enumerate()
        {
            let error = json!({ "ok": false, "code": code, "error": "the disk is full" });
            fs::write(pair.file("say"), format!("{error}\n")).unwrap();
            let (ok, said) = steer("two").await;
            assert!(!ok && said.contains(told), "{code}: {said}");
            assert_eq!(pair.calls(), before + at + 1, "{code}: asked once");
        }
        fs::remove_file(pair.file("say")).unwrap();
        assert_eq!((events(&hub), events(&mini)), (1, 4));

        let asks = pair.mini.data_dir().join("fleet.sqlite");
        let asks = rusqlite::Connection::open(asks).unwrap();
        let end = Instant::now() + Duration::from_secs(20);
        loop {
            let (ok, said) = cli(&["thread", "sleep", "two"]).await;
            if ok {
                break;
            }
            let waits = said.contains("is busy") || said.contains("just given an ask");
            assert!(waits && Instant::now() < end, "{said}");
            let long_ago =
                "UPDATE asks SET typed_at = '2026-01-01T00:00:00.000Z' WHERE typed_at > ''";
            asks.execute(long_ago, []).unwrap();
            sleep(Duration::from_millis(100)).await;
        }
        let slept = mini.thread(&id).unwrap().unwrap().state;
        assert_eq!(slept, ThreadState::Sleeping);

        let work = mini.thread(&id).unwrap().unwrap().dir;
        git(&work, &["commit", "--allow-empty", "-m", "not pushed"]);
        let (ok, said) = cli(&["thread", "resolve", "two", "--no-report"]).await;
        assert!(ok, "{said}");
        let over = mini.thread(&id).unwrap().unwrap();
        assert_eq!(over.state, ThreadState::Resolved);
        assert!(over.kept.is_some(), "its commit is not pushed");
        assert_eq!(hub.open_dispatches().unwrap().len(), 1, "its slug is held");
        let again = params(&[("slug", json!("two"))]);
        let again = request(&here.socket_path, "thread-start", again).await;
        assert_eq!(again["ok"], false, "{again}");
        let (ok, said) = cli(&["thread", "resolve", "two", "--discard"]).await;
        assert!(ok, "{said}");
        assert_eq!(mini.thread(&id).unwrap().unwrap().kept, None);
        assert_eq!(hub.open_dispatches().unwrap(), [], "its slug is free");

        let (ok, said) = steer(&id).await;
        assert!(!ok && said.contains("is over on another machine"), "{said}");
        assert_eq!((events(&hub), events(&mini)), (1, 4));
        assert_eq!(hub.live_threads(None, 9).unwrap().total, 1);
        here.stop().await.unwrap();
        there.stop().await.unwrap();
    });
}
