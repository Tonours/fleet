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

use common::support::run;
#[cfg(target_os = "linux")]
use common::temp_dir;
use fleet::config::schema::{Balancer, Machine as Declared, ProjectSpec};
use fleet::daemon::asks::thread_of_ref;
use fleet::daemon::dispatch::{Dispatcher, DispatcherDeps, Pace};
use fleet::daemon::machine::{Machine, READ, SETTLE, START};
use fleet::daemon::socket::CallResult;
use fleet::daemon::threads::cost::Cost;
use fleet::harness::transcripts::{Budget, Homes};
use fleet::storage::db::{DispatchState, NewThread, Storage, ThreadFields, ThreadState};
use machines::{machine, web};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::fs;
use std::os::unix::fs::PermissionsExt;
#[cfg(target_os = "linux")]
use std::path::Path;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;
use support::{Env, as_session, owner, params, project_with, setup};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};
use tokio::time::sleep;

/// What happens to a request on its way to the machine.
#[derive(Clone, Copy, PartialEq)]
enum Link {
    Up,
    Down,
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
}

/// The machine `mini`, served on a socket.
struct Mini {
    env: Env,
    link: Cell<Link>,
    here: Machine,
    /// The starts that wait on their way.
    lost: RefCell<Vec<Value>>,
    cpus: Cell<u64>,
    asked: RefCell<Vec<String>>,
    on_start: RefCell<Option<Box<dyn Fn()>>>,
    on_read: RefCell<Option<Box<dyn Fn()>>>,
    /// A hub whose second reading comes back only once its first start is
    /// recorded, and whose first start runs only once that reading was taken.
    race: RefCell<Option<Rc<Storage>>>,
    ssh: PathBuf,
}

fn mini(project: ProjectSpec) -> Rc<Mini> {
    let env = setup(vec![project.clone()]);
    let dir = PathBuf::from(&env.dir);
    let socket = dir.join("mini.sock");
    let ssh = dir.join("ssh");
    let script = format!(
        "#!/bin/sh\nFLEET_SOCKET='{}' exec '{}' machine serve\n",
        socket.display(),
        env!("CARGO_BIN_EXE_fleet"),
    );
    fs::write(&ssh, script).unwrap();
    fs::set_permissions(&ssh, fs::Permissions::from_mode(0o755)).unwrap();
    let here = machine(&env, vec![project]);
    let listener = UnixListener::bind(socket).unwrap();
    let mini = Rc::new(Mini {
        env,
        link: Cell::new(Link::Up),
        here,
        lost: RefCell::default(),
        cpus: Cell::new(4),
        asked: RefCell::default(),
        on_start: RefCell::default(),
        on_read: RefCell::default(),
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
            let answer = mini.here.start(Some(params)).await;
            if link == Link::LoseReply {
                return;
            }
            answer
        }
        READ => {
            if let Some(hook) = mini.on_read.borrow().as_ref() {
                hook();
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
        _ => mini.here.settle(Some(params)),
    };
    let answer = answer.map(|mut answer| {
        if link == Link::Garble && method == START {
            answer["refused"] = json!("no room");
        } else if link == Link::Garble && method == SETTLE {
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
        }],
    }
}

fn hub_with(
    env: &Env,
    project: ProjectSpec,
    mini: &Mini,
    settings: Balancer,
    pace: Pace,
) -> Rc<Dispatcher> {
    let log = Rc::clone(&env.log);
    Dispatcher::new(DispatcherDeps {
        settings,
        threads: Rc::clone(&env.threads),
        storage: Rc::clone(&env.storage),
        projects: vec![project.clone()].into(),
        git: common::git_path().into(),
        here: Rc::new(machine(env, vec![project])),
        log: Rc::new(move |line: &str| log.borrow_mut().push(line.to_string())),
        ssh: Some(mini.ssh.clone()),
        pace,
    })
}

struct World {
    hub: Env,
    project: ProjectSpec,
    mini: Rc<Mini>,
    /// The clone of the repo on `mini`.
    checkout: String,
}

impl World {
    fn new() -> Self {
        let ((project, _), (there, _)) = (web(), web());
        Self {
            hub: setup(vec![project.clone()]),
            project,
            checkout: there.repos[0].clone(),
            mini: mini(there),
        }
    }

    fn balancer(&self, settings: Balancer) -> Rc<Dispatcher> {
        hub_with(&self.hub, self.project.clone(), &self.mini, settings, FAST)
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
        let done = [("slug", json!("done")), ("done", json!("the login works"))];
        start(&balancer, &done).await.unwrap();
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
        assert_eq!(world.threads(), (3, 0));

        let queued = project_with(|project| {
            project.repos = world.project.repos.clone();
            project.queue = Some("one".into());
        });
        let env = setup(vec![queued.clone()]);
        let balancer = hub_with(&env, queued, &world.mini, full(), FAST);
        let answer = start(&balancer, &[]).await.unwrap();
        assert_eq!(answer["queue"], "one", "{answer}");
        assert_eq!(*world.mini.asked.borrow(), [""; 0]);
        assert_eq!(world.open(), []);
        assert_eq!(env.storage.open_dispatches().unwrap(), []);
    });
}

// it: starts here when the machine is down, paused or full, and says nothing of it
#[test]
fn starts_here_when_the_machine_is_down_paused_or_full_and_says_nothing_of_it() {
    run(async {
        let world = World::new();
        let balancer = world.balancer(full());
        let at = |slug: &str| [("slug", json!(slug))];
        world.mini.link.set(Link::Down);
        start(&balancer, &at("down")).await.unwrap();
        world.mini.link.set(Link::Up);
        world.mini.env.storage.set_paused(true).unwrap();
        start(&balancer, &at("paused")).await.unwrap();
        world.mini.env.storage.set_paused(false).unwrap();
        assert_eq!(world.threads(), (2, 0));
        for slug in ["one", "two", "three"] {
            start(&balancer, &at(slug)).await.unwrap();
        }
        assert_eq!(world.threads(), (3, 2), "two at once on mini");
        fs::remove_file(format!("{}/proc/meminfo", world.hub.dir)).unwrap();
        start(&balancer, &at("unread")).await.unwrap();
        let why = "nothing leaves this machine: ";
        assert!(world.hub.log().iter().any(|line| line.contains(why)));
        assert_eq!(world.failed(), [""; 0]);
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

        world.mini.env.panes.start_with.set("failed");
        let failed = why(start(&balancer, &[("slug", json!("failed"))]).await);
        assert!(failed.contains("herdr server is not running"), "{failed}");
        assert_eq!(world.threads(), (0, 2));

        world.mini.env.panes.start_with.set("started");
        let gate = fleet::daemon::tasks::spawn_tracked(std::future::pending());
        world.mini.env.panes.start_gate.replace(Some(gate));
        let pace = Pace {
            start: Duration::from_millis(500),
            ..FAST
        };
        let hub = hub_with(
            &world.hub,
            world.project.clone(),
            &world.mini,
            with_room(9),
            pace,
        );
        let slow = start(&hub, &[("slug", json!("slow"))]).await.unwrap();
        assert_eq!(slow["outcome"], "pending", "{slow}");
        assert_eq!(world.threads(), (0, 3));
        assert_eq!(world.open(), [DispatchState::Started; 3]);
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

        let stranger = self::mini(web().0);
        rusqlite::Connection::open(format!("{}/fleet.sqlite", stranger.env.dir))
            .unwrap()
            .execute("UPDATE journal_meta SET epoch = 'other'", [])
            .unwrap();
        let moved = hub_with(&world.hub, world.project.clone(), &stranger, full(), FAST);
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

/// A project `p1` and a real daemon's configuration, on its own fake herdr.
#[cfg(target_os = "linux")]
fn installed(
    root: &Path,
    herdr: &platform::FakeHerdr,
    more: &str,
    repo: &str,
) -> common::support::Setup {
    use common::{FleetFixture, files, project_file_default, write_fleet};
    let project = root.join("p1");
    fs::create_dir_all(&project).unwrap();
    common::support::Setup::with_fleet(write_fleet(FleetFixture {
        toml: Some(format!(
            "timezone = \"Europe/Paris\"\n[binaries]\nnode = {:?}\nherdr = {:?}\nclaude = {:?}\n{more}",
            platform::node_path(),
            fixtures::bound_herdr(&herdr.binary, &herdr.dir),
            platform::install_fake_harness(root),
        )),
        agents: None,
        projects: files(&[(
            "p1.md",
            &project_file_default(&format!(
                "goal: First\ndir: {}\nrepos:\n  - {repo}\nthreadHarness:\n  kind: claude",
                project.display()
            )),
        )]),
    }))
}

// it: places a start between two daemons, and finds it again after both restart
#[cfg(target_os = "linux")]
#[test]
fn places_a_start_between_two_daemons_and_finds_it_again_after_both_restart() {
    use fleet::daemon::daemon::start_daemon;
    run(async {
        let (hub_root, mini_root) = (temp_dir(), temp_dir());
        let (hub_herdr, mini_herdr) = (platform::fake_herdr(), platform::fake_herdr());
        let ((here_project, _), (there_project, _)) = (web(), web());
        let mini = installed(mini_root.path(), &mini_herdr, "", &there_project.repos[0]);
        let hub = installed(
            hub_root.path(),
            &hub_herdr,
            "[balancer]\nenabled = true\nthreads = 1\nmin-memory-gb = 1\nmin-disk-gb = 1\n[[balancer.machines]]\nname = \"mini\"\nssh = \"mini\"\nthreads = 4\ncode = true\n",
            &here_project.repos[0],
        );
        let mini_options = || {
            let mut options = mini.options();
            options.proc = Some(machines::proc(mini_root.path()));
            options
        };
        let there = start_daemon(mini_options()).await.unwrap();
        let ssh = mini_root.path().join("ssh");
        let script = format!(
            "#!/bin/sh\nFLEET_SOCKET='{}' exec '{}' machine serve\n",
            there.socket_path.display(),
            env!("CARGO_BIN_EXE_fleet"),
        );
        fs::write(&ssh, script).unwrap();
        fs::set_permissions(&ssh, fs::Permissions::from_mode(0o755)).unwrap();
        let options = || {
            let mut options = hub.options();
            options.ssh = Some(ssh.clone());
            options.proc = Some(machines::proc(hub_root.path()));
            options
        };
        let ask = async |socket: PathBuf, method: &str, params: Value| {
            let body = json!({ "method": method, "params": params });
            let reply =
                tokio::task::spawn_blocking(move || fleet::client::request(&socket, &body, 30_000));
            let reply = reply.await.unwrap().unwrap();
            assert_eq!(reply["ok"], true, "{reply}");
            reply["result"].clone()
        };
        let here = start_daemon(options()).await.unwrap();
        let stays = params(&[("slug", json!("one")), ("done", json!("it works"))]);
        let leaves = params(&[("slug", json!("two"))]);
        for start in [stays, leaves] {
            ask(here.socket_path.clone(), "thread-start", start).await;
        }
        here.stop().await.unwrap();
        there.stop().await.unwrap();

        let there = start_daemon(mini_options()).await.unwrap();
        let here = start_daemon(options()).await.unwrap();
        let slugs = |setup: &common::support::Setup| {
            let path = setup.data_dir().join("fleet.sqlite");
            let live = common::database::open_storage(path).unwrap();
            let live = live.live_threads(None, 9).unwrap().items;
            live.into_iter()
                .map(|thread| thread.slug)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            (slugs(&hub), slugs(&mini)),
            (vec!["one".into()], vec!["two".into()])
        );
        let board = ask(here.socket_path.clone(), "board", json!({})).await;
        assert_eq!(board["elsewhere"][0]["slug"], "two", "{board}");
        assert_eq!(board["elsewhere"][0]["stale"], false);
        assert_eq!(board.get("lostStarts"), None);
        here.stop().await.unwrap();
        there.stop().await.unwrap();
    });
}
