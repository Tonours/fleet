//! Port of `test/board.test.ts`.
//!
//! Differences: the snapshot and its pieces are JSON values built in the TS
//! shape and read through `Snapshot::from_value`; the daemon reads panes one
//! after the other, so the pane-state double of the first snapshot test does
//! not wait for a later pane.

#[path = "common/board_io.rs"]
mod board_io;
mod common;
#[path = "common/platform.rs"]
mod platform;

use common::database::open_storage;
use common::support::{Setup, call, run};
use common::{FleetFixture, agent_file, files, project_file, temp_dir, write_fleet};
use fleet::board::json::{board_json, feed_json};
use fleet::board::model::Snapshot;
use fleet::board::render::{ScreenOptions, board_screen};
use fleet::board::render::{render_board, render_line, render_topo, topic_names};
use fleet::board::run::FetchError;
use fleet::board::style::{Part, Tone, plain};
use fleet::config::load::load_config_dir;
use fleet::config::schema::{FleetSpec, HarnessKind, HarnessProfile, ProjectSpec, Rules};
use fleet::daemon::board::{BoardDeps, board_for, board_snapshot, withhold_arguments};
use fleet::daemon::daemon::start_daemon;
use fleet::daemon::exchange::INTERLOCUTOR;
use fleet::daemon::panes::{PaneRequest, PaneStartResult, PaneStateFn, PaneStatus};
use fleet::daemon::pr_overview::{PrFeed, PrRead, PrSlot};
use fleet::daemon::prs::parse_search;
use fleet::daemon::slack::topo_blocks;
use fleet::daemon::socket::{CallError, CallResult};
use fleet::peer::caller::Caller;
use fleet::runtime::AgentStatus;
use fleet::storage::db::{
    AskStatus, BriefStatus, NewAsk, NewBrief, NewProposal, NewQuestion, NewThread, NewTick,
    NewTicket, PaneFields, ProposalDecision, ProposalStatus, ProposalStatus as Status,
    QuestionAnswer, QuestionFrom, Resolved, SessionEnd, SessionOutcome, Storage, ThreadFields,
    ThreadResolution, ThreadState, TickOutcome, TicketPatch, TicketState,
};
use fleet::time::{iso_string, now_ms, parse_ms};
use platform::{install_fake_harness, node_path};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::rc::Rc;
use std::time::Duration;
use tempfile::TempDir;

const MINUTE: i64 = 60_000;

thread_local! {
    static HELD: RefCell<Vec<TempDir>> = const { RefCell::new(Vec::new()) };
}

/// A directory that lives until the test's thread ends.
fn held(dir: TempDir) -> PathBuf {
    let path = dir.path().to_path_buf();
    HELD.with(|held| held.borrow_mut().push(dir));
    path
}

fn now() -> i64 {
    parse_ms("2026-10-17T10:00:00.000Z").expect("valid date")
}

fn iso(ms: i64) -> String {
    iso_string(ms)
}

fn fleet_dir() -> common::Fleet {
    fleet_dir_with(&node_path())
}

fn fleet_dir_with(herdr: &Path) -> common::Fleet {
    let harness = install_fake_harness(&held(temp_dir()));
    let project_dir = held(temp_dir());
    write_fleet(FleetFixture {
        toml: Some(format!(
            "timezone = \"Europe/Paris\"\n[binaries]\nnode = \"{}\"\nherdr = \"{}\"\nclaude = \"{}\"\n",
            node_path().display(),
            herdr.display(),
            harness.display()
        )),
        agents: files(&[
            (
                "alpha.md",
                &agent_file("harness:\n  kind: claude\nproject: p1", "reply done"),
            ),
            (
                "beta.md",
                &agent_file("harness:\n  kind: claude", "reply done"),
            ),
        ]),
        projects: files(&[(
            "p1.md",
            &project_file(
                &format!(
                    "goal: First\ndir: {}\nthreadHarness:\n  kind: claude",
                    project_dir.display()
                ),
                "Be careful.",
            ),
        )]),
    })
}

fn spec_of(fleet: &common::Fleet) -> FleetSpec {
    match load_config_dir(&fleet.config_dir()) {
        Ok(config) => FleetSpec {
            timezone: config.timezone,
            agents: config.agents,
            projects: config.projects.into(),
        },
        Err(errors) => panic!("{}", errors.join("\n")),
    }
}

fn proposal(id: &str) -> NewProposal {
    NewProposal {
        id: id.to_string(),
        agent: "alpha".into(),
        project: None,
        chain: id.to_string(),
        digest: id.to_string(),
        session_id: "shot".into(),
        tool: "fake.post".into(),
        args: json!({}),
        summary: format!("post {id}"),
        preconditions: Vec::new(),
        status: ProposalStatus::Pending,
        created_at: iso(now() - MINUTE),
        expires_at: iso(now() + 30 * MINUTE),
        decision: None,
    }
}

struct Seeded {
    storage: Rc<Storage>,
    run: i64,
    _dir: TempDir,
}

fn pane(name: &str, cwd: &str) -> PaneFields {
    PaneFields {
        agent_name: name.into(),
        cwd: cwd.into(),
        thread: None,
    }
}

fn seeded() -> Seeded {
    let dir = temp_dir();
    let storage = open_storage(dir.path().join("fleet.sqlite")).expect("open storage");
    let (run, _) = storage.begin_run(1).expect("begin run");
    let run = run.id;
    let session = |id: &str, harness: &str, fields: Option<PaneFields>, agent: &str| {
        storage
            .begin_session(id, run, harness, fields.as_ref(), Some(agent), None, None)
            .expect("begin session");
    };
    session("shot", "claude", None, "alpha");
    session("t1", "claude", None, "alpha");
    storage
        .end_session(
            "t1",
            &SessionEnd {
                outcome: SessionOutcome::Error,
                exit_code: Some(3),
                tokens: None,
            },
        )
        .expect("end session");
    session("p1", "claude", Some(pane("ex", "/w/ex")), "alpha");
    session("p2", "codex", Some(pane("talk", "/w/talk")), "beta");
    Seeded {
        storage: Rc::new(storage),
        run,
        _dir: dir,
    }
}

fn tick(
    storage: &Storage,
    id: &str,
    minutes: i64,
    outcome: Option<TickOutcome>,
    session: Option<&str>,
) {
    let at = iso(now() + minutes * MINUTE);
    storage
        .advance_schedule(
            "alpha",
            "brief",
            &at,
            Some(&NewTick {
                id: id.into(),
                agent: "alpha".into(),
                trigger: "brief".into(),
                slot: at[..16].to_string(),
                admitted_at: at.clone(),
            }),
        )
        .expect("advance schedule");
    if let Some(outcome) = outcome {
        storage
            .end_tick(id, outcome, session, &at)
            .expect("end tick");
    }
}

type PaneRead = Box<dyn Fn(&str) -> CallResult<PaneStatus>>;

fn pane_fn(read: PaneRead) -> PaneStateFn {
    Rc::new(move |id| {
        let result = read(id);
        Box::pin(async move { result }) as Pin<Box<dyn Future<Output = CallResult<PaneStatus>>>>
    })
}

fn deps(storage: &Rc<Storage>, fleet: FleetSpec, pane_state: PaneStateFn) -> BoardDeps {
    BoardDeps {
        github_orgs: vec![],
        storage: Rc::clone(storage),
        worker: None,
        fleet,
        pane_state,
        blocked_since: Rc::new(|_| None),
        pending: None,
        untrusted: None,
        reviews: None,
        pr_reviews: None,
        routines: None,
        recap_at: Vec::new(),
        prs: None,
        homes: None,
        turns: Default::default(),
        pid: 1,
        started_at: iso(now()),
        rss_bytes: Rc::new(|| 0),
        now: None,
        mode: None,
    }
}

fn project(slug: &str, kind: HarnessKind, repos: &[&str]) -> ProjectSpec {
    ProjectSpec {
        slug: slug.into(),
        goal: "g".into(),
        dir: "/d".into(),
        repos: repos.iter().map(|repo| (*repo).to_string()).collect(),
        instructions: String::new(),
        thread_harness: HarnessProfile {
            kind,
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

fn snapshot_of(deps: &BoardDeps) -> Value {
    run(async { board_snapshot(deps).await }).expect("snapshot")
}

// it: shows for a day a start that no machine ran, and one unconfirmed after a minute, by its topic
#[test]
fn shows_for_a_day_a_start_that_no_machine_ran_and_one_unconfirmed_after_a_minute() {
    let Seeded { storage, _dir, .. } = seeded();
    let send = |id: &str, slug: &str| {
        storage
            .record_dispatch(&fleet::storage::db::NewDispatch {
                id: id.into(),
                project: "p1".into(),
                slug: slug.into(),
                kind: fleet::storage::db::ThreadKind::Discussion,
                machine: "mini".into(),
                ssh: "mini".into(),
                fleet: "f1".into(),
                repo: "acme/web".into(),
                branch: None,
            })
            .unwrap();
    };
    send("d1", "lost");
    send("d2", "late");
    storage.fail_dispatch("d1", "the fleet\nis paused").unwrap();
    let fleet = fleet_dir();
    let at = |later: i64| {
        let mut board = deps(
            &storage,
            spec_of(&fleet),
            Rc::new(|_| Box::pin(async { Ok(PaneStatus::Gone) })),
        );
        board.now = Some(Rc::new(move || fleet::time::now_ms() + later));
        snapshot_of(&board)
    };
    let printed = |value: Value| {
        let lines = fleet::board::render::topo_text(value, None, 120, None)
            .unwrap()
            .unwrap();
        lines
            .into_iter()
            .filter(|line| line.starts_with("p1/"))
            .collect::<Vec<_>>()
    };
    let lost = "p1/lost never started, start it again: the fleet is paused";
    assert_eq!(printed(at(0)), [lost]);
    let late = "p1/late: its start is not confirmed yet";
    assert_eq!(printed(at(MINUTE)), [lost, late]);
    assert_eq!(printed(at(25 * 60 * MINUTE)), [late]);
    let json = board_json(&snap(&at(0)), None).unwrap();
    assert_eq!(json["lostStarts"].as_array().unwrap().len(), 1);
    assert_eq!(json["lostStarts"][0]["machine"], "mini");

    storage
        .dispatch_started("d2", "t8", ThreadState::Resolved, None)
        .unwrap();
    storage.close_dispatch("d2").unwrap();
    send("d3", "lost");
    storage
        .dispatch_started("d3", "t9", ThreadState::Working, None)
        .unwrap();
    let there = "p1/lost on another machine, working";
    assert_eq!(printed(at(0)), [there], "started again since");
    let stale = format!("{there}, not read since");
    assert_eq!(printed(at(2 * MINUTE)), [stale.as_str()]);
    let json = board_json(&snap(&at(0)), None).unwrap();
    assert_eq!(json.get("lostStarts"), None);
    assert_eq!(json["elsewhere"][0]["machine"], "mini");
    assert_eq!(json["elsewhere"][0]["stale"], false);
    let topo =
        |wanted: &str| fleet::board::render::topo_text(at(0), Some(wanted), 120, None).unwrap();
    assert_eq!(topo("Lost"), Some(vec![there.to_string()]));
    assert_eq!(topo("nothing"), None);

    let shown = |view: Value| {
        let mut board = at(0);
        board["elsewhere"][0]["view"] = view;
        board
    };
    let question = json!({
        "id": "q9", "from": { "thread": "t9" }, "text": "Which one?",
        "options": [], "status": "open", "createdAt": iso(now()), "escalatedAt": iso(now()),
        "answer": null, "asker": "lost", "seen": "s9",
    });
    let thread = |more: Value| {
        let mut thread = json!({
            "id": "t9", "state": "working", "open": true, "error": null, "resolution": null,
            "kept": null, "pr": null, "note": null, "noteAt": null, "wake": null, "checks": null,
            "review": null, "questions": [],
        });
        let more = more.as_object().unwrap().clone();
        thread.as_object_mut().unwrap().extend(more);
        json!({ "is": "shown", "at": iso(now()), "stale": false, "thread": thread })
    };
    let lines = |board: Value| {
        let lines = fleet::board::render::topo_text(board, None, 120, None).unwrap();
        lines.unwrap().join("\n")
    };
    let needs = |board: Value| {
        let lines = fleet::board::render::needs_text(board).unwrap();
        let asked = lines.iter().filter(|line| line.contains("q9"));
        asked.count()
    };
    let pr = json!({ "number": 7, "url": "https://github.com/a/b/pull/7", "state": "OPEN", "waiting": "checks failed" });
    for (more, fact) in [
        (json!({}), "Working"),
        (json!({ "pane": "working" }), "Working"),
        (json!({ "pane": "idle" }), "Idle"),
        (json!({ "pane": "blocked" }), "Pane blocked"),
        (json!({ "pane": "gone" }), "No agent running"),
        (json!({ "open": false }), "No agent running"),
        (json!({ "pr": pr }), "Checks failed"),
        (
            json!({ "state": "resolved", "kept": "not pushed" }),
            "Saved work: not pushed",
        ),
    ] {
        let board = shown(thread(more));
        assert_eq!(needs(board.clone()), 0);
        let said = lines(board);
        assert!(said.contains(fact), "{fact}: {said}");
        assert!(
            !said.contains("another machine") && !said.contains("mini"),
            "{said}"
        );
    }
    let since = iso(now() - 2 * MINUTE);
    let blocked = shown(thread(json!({ "state": "starting", "blocked": since })));
    let json = board_json(&snap(&blocked), None).unwrap();
    assert_eq!(json["need"], 1);
    let said = lines(blocked);
    assert!(
        said.contains("Pane blocked") && !said.contains("Starting"),
        "{said}"
    );
    let asking = shown(thread(json!({ "questions": [question] })));
    assert_eq!(needs(asking.clone()), 1);
    assert_eq!(board_json(&snap(&asking), None).unwrap()["need"], 1);
    let said = lines(asking);
    assert_eq!(said.matches("Answer question").count(), 1, "{said}");
    assert!(!said.contains("Working"), "{said}");
    let mut old = shown(thread(json!({})));
    old["elsewhere"][0]["view"]["stale"] = json!(true);
    assert!(lines(old.clone()).contains(&stale));
    let json = board_json(&snap(&old), None).unwrap();
    assert_eq!(json["elsewhere"][0]["stale"], true);
    let one = |wanted: &str| {
        let board = shown(thread(json!({})));
        fleet::board::render::topo_text(board, Some(wanted), 120, None).unwrap()
    };
    assert!(one("p1/Lost").is_some() && one("p1/other").is_none());
    assert!(lines(old).contains("Working"));
    for unread in [
        thread(json!({ "id": 5 })),
        thread(json!({ "questions": [{}] })),
    ] {
        let said = lines(shown(unread));
        assert!(said.contains(there) && !said.contains("Working"), "{said}");
    }
    let mut taken = shown(thread(json!({})));
    let twin = taken["elsewhere"][0].clone();
    taken["elsewhere"].as_array_mut().unwrap().push(twin);
    assert_eq!(printed(taken), [there], "one id for two threads");
    let mut ended = shown(thread(json!({})));
    let mut other = ended["elsewhere"][0]["view"]["thread"].clone();
    for (key, value) in [("project", "p1"), ("slug", "ended"), ("kind", "thread")] {
        other[key] = json!(value);
    }
    other["state"] = json!("resolved");
    ended["recent"] = json!({ "items": [other], "more": 0 });
    assert_eq!(
        printed(ended),
        [there],
        "the id of a thread that ended here"
    );
    let cut = shown(json!({ "is": "cut", "stale": false, "thread": null }));
    assert_eq!(printed(cut), [format!("{there}, too large to show")]);
    let mut waiting = at(0);
    let proposal = |id: &str, status: &str| {
        json!({
            "id": id, "agent": "t9", "project": "p1", "tool": "gh.comment", "args": "{}",
            "summary": format!("Say {id}"), "expiresAt": iso(now() + 1000), "status": status,
            "dispatch": "d3",
        })
    };
    let items = [
        proposal("p-lost", "unknown"),
        proposal("p-new", "pending"),
        proposal("p-new", "pending"),
        json!({ "id": 5 }),
    ];
    waiting["proposalsElsewhere"] =
        json!({ "items": items, "count": 5, "stale": 0, "unread": false });
    let needs = snap(&waiting).needs_you;
    for (list, id, more) in [(needs.unknown, "p-lost", 0), (needs.proposals, "p-new", 3)] {
        assert_eq!((list.items.len(), list.more), (1, more), "{id}");
        assert_eq!(list.items[0].id, id);
    }
    let said = lines(waiting.clone());
    assert!(
        said.contains("Approve proposal")
            && said.contains("5 need you")
            && !said.contains("on another machine, not"),
        "{said}"
    );
    waiting["proposalsElsewhere"]["stale"] = json!(2);
    let told = board_json(&snap(&waiting), None).unwrap();
    assert_eq!(
        told["proposalsElsewhere"],
        json!({ "count": 5, "stale": 2, "unread": false })
    );
    let said = lines(waiting);
    assert!(
        said.contains("\n2 proposals on another machine, not read since"),
        "{said}"
    );
    let unread = "another machine cannot be read";
    assert!(!said.contains(unread), "{said}");
    let mut blind = at(0);
    blind["proposalsElsewhere"] = json!({ "items": [], "count": 0, "stale": 0, "unread": true });
    assert!(lines(blind).contains(unread));

    storage
        .dispatch_started("d3", "t9", ThreadState::Failed, Some("no login"))
        .unwrap();
    assert_eq!(
        printed(at(0)),
        ["p1/lost on another machine, failed: no login"]
    );
    storage.close_dispatch("d3").unwrap();
    assert_eq!(
        board_json(&snap(&at(0)), None).unwrap().get("elsewhere"),
        None
    );
}

fn board_health(storage: &Storage) -> Value {
    storage.metrics(&iso(now()), &iso(now() + 1)).unwrap().0["health"]["board"].clone()
}

fn record_board_health(storage: &Storage) {
    storage
        .set_health_recorder(fleet::health::Recorder::new(Rc::new(|_| {}), Rc::new(now)))
        .unwrap();
}

#[test]
fn board_phases_record_each_completed_stage_once() {
    let Seeded { storage, _dir, .. } = seeded();
    record_board_health(&storage);
    let fleet = fleet_dir();
    let board = deps(
        &storage,
        spec_of(&fleet),
        Rc::new(|_| {
            Box::pin(async {
                tokio::time::sleep(Duration::from_millis(15)).await;
                Ok(PaneStatus::Agent(AgentStatus::Idle))
            })
        }),
    );
    let snapshot = snapshot_of(&board);
    assert_eq!(snapshot["panes"].as_array().unwrap().len(), 2);
    assert!(snapshot.get("health").is_none());
    let health = board_health(&storage);
    let keys: Vec<_> = health
        .as_object()
        .expect("board phase metrics")
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        keys,
        [
            "activity_signals",
            "pane_states",
            "progress",
            "rest",
            "sessions",
            "threads"
        ]
    );
    for key in keys {
        assert_eq!(health[key]["calls"], 1, "{key}");
        assert_eq!(health[key]["ok"], 1, "{key}");
        assert_eq!(health[key]["failed"], 0, "{key}");
        assert_eq!(health[key]["cancelled"], 0, "{key}");
        assert!(health[key]["totalDurationMs"].as_f64().unwrap() >= 0.0);
    }
    assert!(health["pane_states"]["maxMs"].as_f64().unwrap() >= 10.0);
    assert_eq!(
        board_health(&storage),
        health,
        "query does not count another snapshot"
    );
}

#[test]
fn board_phases_keep_the_failed_stage_and_original_storage_error() {
    let Seeded { storage, _dir, .. } = seeded();
    record_board_health(&storage);
    let fleet = fleet_dir();
    let failed_storage = open_storage(_dir.path().join("failed.sqlite")).unwrap();
    failed_storage.close().unwrap();
    let failure = failed_storage.paused().unwrap_err();
    let message = failure.to_string();
    let board = deps(
        &storage,
        spec_of(&fleet),
        pane_fn(Box::new(move |_| Err(CallError::Storage(failure.clone())))),
    );
    let error = run(async { board_snapshot(&board).await }).unwrap_err();
    assert_eq!(error.to_string(), message);
    let health = board_health(&storage);
    assert_eq!(health["sessions"]["ok"], 1);
    assert_eq!(health["pane_states"]["failed"], 1);
    assert_eq!(health["pane_states"]["cancelled"], 0);
    assert!(health.get("threads").is_none());
}

#[test]
fn board_phases_record_cancellation_without_finishing_later_stages() {
    let Seeded { storage, _dir, .. } = seeded();
    record_board_health(&storage);
    let fleet = fleet_dir();
    let board = deps(
        &storage,
        spec_of(&fleet),
        Rc::new(|_| Box::pin(std::future::pending())),
    );
    assert!(
        run(async {
            tokio::time::timeout(Duration::from_millis(15), board_snapshot(&board)).await
        })
        .is_err()
    );
    let health = board_health(&storage);
    assert_eq!(health["sessions"]["ok"], 1);
    assert_eq!(health["pane_states"]["calls"], 1);
    assert_eq!(health["pane_states"]["cancelled"], 1);
    assert_eq!(health["pane_states"]["ok"], 0);
    assert!(health.get("rest").is_none());
}

#[test]
fn board_observation_deadline_is_shared_across_zero_eight_and_forty_panes() {
    for count in [0, 8, 40] {
        let dir = temp_dir();
        let storage = Rc::new(open_storage(dir.path().join("fleet.sqlite")).unwrap());
        let (record, _) = storage.begin_run(1).unwrap();
        for index in 0..count {
            storage
                .begin_session(
                    &format!("pane-{index}"),
                    record.id,
                    "claude",
                    Some(&pane("observer", "/work")),
                    Some("alpha"),
                    None,
                    None,
                )
                .unwrap();
        }
        let fleet = fleet_dir();
        let board = deps(
            &storage,
            spec_of(&fleet),
            Rc::new(|_| Box::pin(std::future::pending())),
        );
        let started = std::time::Instant::now();
        let snapshot = run(async {
            tokio::time::timeout(Duration::from_millis(1200), board_snapshot(&board)).await
        })
        .expect("the pane deadline must finish the snapshot")
        .unwrap();
        assert!(
            started.elapsed() < Duration::from_millis(1000),
            "{count} panes"
        );
        let panes = snapshot["panes"].as_array().unwrap();
        assert_eq!(panes.len(), count);
        assert!(panes.iter().all(|pane| pane["state"] == "unreadable"));
    }
}

#[test]
fn board_observation_deadline_keeps_completed_results_and_allows_recovery() {
    let Seeded { storage, _dir, .. } = seeded();
    let recovered = Rc::new(Cell::new(false));
    let ready = Rc::clone(&recovered);
    let fleet = fleet_dir();
    let board = deps(
        &storage,
        spec_of(&fleet),
        Rc::new(move |id| {
            let ready = id == "p1" || ready.get();
            Box::pin(async move {
                if ready {
                    Ok(PaneStatus::Agent(AgentStatus::Working))
                } else {
                    std::future::pending().await
                }
            })
        }),
    );
    let snapshot = run(async {
        tokio::time::timeout(Duration::from_millis(1200), board_snapshot(&board)).await
    })
    .expect("the slow pane must not hold the ready pane")
    .unwrap();
    assert_eq!(snapshot["panes"][0]["state"], "working");
    assert_eq!(snapshot["panes"][1]["state"], "unreadable");
    recovered.set(true);
    let snapshot = snapshot_of(&board);
    assert!(
        snapshot["panes"]
            .as_array()
            .unwrap()
            .iter()
            .all(|pane| pane["state"] == "working")
    );
}

// it: lists only escalated questions in Needs you, with their rephrasing and recommendation, and the last day's decisions not made by the owner
#[test]
fn lists_only_escalated_questions_and_the_decisions_made_for_the_owner() {
    let Seeded { storage, _dir, .. } = seeded();
    let fleet = fleet_dir();
    let spec = spec_of(&fleet);
    let question = |id: &str, text: &str| NewQuestion {
        id: id.into(),
        from: QuestionFrom::Agent("beta".into()),
        project: None,
        chain: id.into(),
        digest: id.into(),
        session_id: None,
        text: text.into(),
        options: Vec::new(),
        created_at: iso(now() - 5 * MINUTE),
    };
    for (id, text) in [
        ("QHIDDEN", "not yet"),
        ("QSHOWN", "original"),
        ("QCHIEF", "decided"),
        ("QOWNER", "by hand"),
        ("QOLD", "long ago"),
    ] {
        storage
            .record_question(&question(id, text))
            .expect("record");
    }
    storage
        .escalate_question("QSHOWN", "rephrased", None, &iso(now()))
        .expect("escalate");
    for (id, by, at) in [
        ("QCHIEF", "interlocutor", now() - MINUTE),
        ("QOWNER", "owner", now() - MINUTE),
        ("QOLD", "interlocutor", now() - 30 * 60 * MINUTE),
    ] {
        storage
            .answer_question_by(
                id,
                &QuestionAnswer {
                    key: None,
                    text: Some("go".into()),
                    at: iso(at),
                },
                by,
            )
            .expect("answer");
    }
    let mut board = deps(&storage, spec, pane_fn(Box::new(|_| Ok(PaneStatus::Gone))));
    board.now = Some(Rc::new(now));
    let snapshot = snapshot_of(&board);
    let questions = &snapshot["needsYou"]["questions"];
    assert_eq!(questions["items"].as_array().map(Vec::len), Some(1));
    assert_eq!(questions["items"][0]["id"], "QSHOWN");
    assert_eq!(questions["items"][0]["text"], "rephrased");
    assert_eq!(snapshot["decided"].as_array().map(Vec::len), Some(1));
    assert_eq!(snapshot["decided"][0]["by"], "interlocutor");
    assert_eq!(snapshot["decided"][0]["what"], "decided");
    assert_eq!(snapshot["decided"][0]["answer"], "go");
    assert_eq!(snapshot["decided"][0]["kind"], "question");
    assert_eq!(snapshot["decided"][0]["from"], "beta");
    assert_eq!(snapshot["decided"][0].get("project"), None);
}

#[test]
fn board_worker_reads_live_wal_and_preserves_proposal_expiration() {
    run(async {
        let seeded = seeded();
        let expired = NewProposal {
            expires_at: iso(now() - MINUTE),
            ..proposal("expired")
        };
        seeded
            .storage
            .record_proposal(&expired)
            .expect("record expired");
        seeded
            .storage
            .record_proposal(&proposal("live"))
            .expect("record live");
        seeded
            .storage
            .mark_decider(&[], &["expired".into(), "live".into()], &[], &iso(now()))
            .expect("mark both proposals for the owner queue");
        let mut board = deps(
            &seeded.storage,
            spec_of(&fleet_dir()),
            pane_fn(Box::new(|_| Ok(PaneStatus::Gone))),
        );
        board.now = Some(Rc::new(now));
        board.worker = Some(fleet::daemon::board::BoardWorker::new(
            seeded._dir.path().join("fleet.sqlite"),
            seeded._dir.path().join("trust.json"),
            false,
        ));
        let daemon_thread = std::thread::current().id();
        board.routines = Some(std::sync::Arc::new(move || {
            assert_ne!(std::thread::current().id(), daemon_thread);
            Some(fleet::sources::routines::Routines::Failed {
                dir: "/r".into(),
                error: "unreadable".into(),
            })
        }));
        let writer = rusqlite::Connection::open(seeded._dir.path().join("fleet.sqlite")).unwrap();
        writer.execute_batch("BEGIN IMMEDIATE").unwrap();
        let snapshot = board_snapshot(&board);
        tokio::pin!(snapshot);
        tokio::select! {
            biased;
            received = &mut snapshot => panic!("snapshot completed while the writer held its lock: {received:?}"),
            _ = tokio::time::sleep(Duration::from_millis(20)) => {},
        }
        writer.execute_batch("COMMIT").unwrap();
        let view = snapshot.await.expect("worker board");
        assert_eq!(view["needsYou"]["proposals"]["items"][0]["id"], "live");
        assert_eq!(view["routines"]["error"], "unreadable");
        assert_eq!(
            seeded.storage.proposal("expired").unwrap().unwrap().status,
            ProposalStatus::Expired
        );
        writer.execute_batch("BEGIN IMMEDIATE").unwrap();
        let idle = tokio::time::timeout(Duration::from_secs(1), board_snapshot(&board))
            .await
            .expect("idle reads must not wait for another writer")
            .unwrap();
        assert_eq!(idle["needsYou"]["proposals"]["items"][0]["id"], "live");
        writer.execute_batch("ROLLBACK").unwrap();
    });
}

// it: lists what needs the owner oldest or soonest first with the rest counted, every pane with its state read in parallel, and each agent's last tick, last error and open asks
#[test]
fn lists_what_needs_the_owner() {
    let Seeded {
        storage,
        run: run_id,
        _dir,
    } = seeded();
    let fleet = fleet_dir();
    let spec = spec_of(&fleet);
    let late = NewProposal {
        expires_at: iso(now() + 50 * MINUTE),
        ..proposal("LATE")
    };
    storage.record_proposal(&late).expect("record");
    let soon = NewProposal {
        expires_at: iso(now() + 10 * MINUTE),
        ..proposal("SOON")
    };
    storage.record_proposal(&soon).expect("record");
    let gone = NewProposal {
        expires_at: iso(now() - MINUTE),
        ..proposal("GONE")
    };
    storage.record_proposal(&gone).expect("record");
    let unsure = NewProposal {
        status: Status::Approved,
        decision: Some(ProposalDecision {
            at: iso(now()),
            via: "cli".into(),
            reason: None,
            note: None,
        }),
        ..proposal("UNSURE")
    };
    storage.record_proposal(&unsure).expect("record");
    storage.begin_effect("UNSURE").expect("begin effect");
    storage
        .end_effect(
            "UNSURE",
            fleet::storage::db::EffectEnd::Unknown,
            &fleet::storage::db::EffectFields {
                external_ref: None,
                failure: None,
            },
            &iso(now()),
        )
        .expect("end effect");
    storage
        .mark_decider(
            &[],
            &["LATE".into(), "SOON".into(), "GONE".into(), "UNSURE".into()],
            &[],
            &iso(now()),
        )
        .expect("mark decider");
    for index in 0..102 {
        storage
            .record_question(&NewQuestion {
                id: format!("Q{index:03}"),
                from: QuestionFrom::Agent("beta".into()),
                project: None,
                chain: format!("q{index}"),
                digest: format!("q{index}"),
                session_id: None,
                text: format!("which {index}?"),
                options: Vec::new(),
                created_at: iso(now() - (200 - index) * MINUTE),
            })
            .expect("record question");
        storage
            .escalate_question(
                &format!("Q{index:03}"),
                &format!("which {index}?"),
                None,
                &iso(now()),
            )
            .expect("escalate");
    }
    for (id, request, created, deadline) in [
        ("A1", "look", now(), now() + 60 * MINUTE),
        ("A2", "late", now() - 120 * MINUTE, now() - MINUTE),
    ] {
        storage
            .record_ask(&NewAsk {
                id: id.into(),
                from: "beta".into(),
                to: "alpha".into(),
                chain: id.into(),
                stack: vec!["beta".into()],
                request: request.into(),
                session_id: "shot".into(),
                created_at: iso(created),
                deadline_at: iso(deadline),
            })
            .expect("record ask");
    }
    tick(&storage, "T1", -30, Some(TickOutcome::Error), Some("t1"));
    tick(&storage, "T2", -20, Some(TickOutcome::Error), None);
    tick(&storage, "T3", -10, Some(TickOutcome::Ok), None);
    tick(&storage, "T4", -1, None, None);
    storage.set_paused(true).expect("pause");
    storage
        .begin_session(
            "p3",
            run_id,
            "pi",
            Some(&pane("old", "/w/old")),
            Some("beta"),
            None,
            None,
        )
        .expect("begin session");
    let mut board = deps(
        &storage,
        spec,
        pane_fn(Box::new(|id| match id {
            "p2" => Err(CallError::Other("herdr timed out".into())),
            "p3" => Err(CallError::Range("no open pane session p3".into())),
            _ => Ok(PaneStatus::Agent(AgentStatus::Blocked)),
        })),
    );
    board.blocked_since = Rc::new(|id| (id == "p1").then(|| now() - 6 * MINUTE));
    board.pending = Some(Rc::new(|id| {
        (id == "p2").then(|| "cold (idle 6 min); input seen 3 s ago".to_string())
    }));
    board.pid = 42;
    board.started_at = iso(now() - 60 * MINUTE);
    board.rss_bytes = Rc::new(|| 64 * 1024 * 1024);
    board.now = Some(Rc::new(now));
    let snapshot = snapshot_of(&board);
    assert_eq!(snapshot["at"], json!(iso(now())));
    assert_eq!(snapshot["timezone"], json!("Europe/Paris"));
    assert_eq!(snapshot["paused"], json!(true));
    assert_eq!(snapshot["daemon"]["pid"], json!(42));
    assert_eq!(snapshot["daemon"]["rssBytes"], json!(64 * 1024 * 1024));
    assert_eq!(snapshot["brief"], Value::Null);
    assert_eq!(snapshot["needsYou"]["unknown"]["more"], json!(0));
    assert_eq!(
        snapshot["needsYou"]["unknown"]["items"][0]["id"],
        json!("UNSURE")
    );
    assert_eq!(
        snapshot["needsYou"]["unknown"]["items"]
            .as_array()
            .map(Vec::len),
        Some(1)
    );
    let ids: Vec<&str> = snapshot["needsYou"]["proposals"]["items"]
        .as_array()
        .expect("items")
        .iter()
        .filter_map(|item| item["id"].as_str())
        .collect();
    assert_eq!(ids, ["SOON", "LATE"]);
    assert_eq!(
        snapshot["needsYou"]["proposals"]["items"][0],
        json!({
            "id": "SOON",
            "agent": "alpha",
            "project": null,
            "tool": "fake.post",
            "args": "{}",
            "summary": "post SOON",
            "expiresAt": iso(now() + 10 * MINUTE),
        })
    );
    let questions = &snapshot["needsYou"]["questions"];
    let item = fleet::daemon::board::board_item(&storage, Some(&json!({ "id": "Q000" })), None)
        .expect("item");
    assert_eq!(questions["items"][0]["seen"], item["question"]["seen"]);
    assert!(item["question"]["seen"].is_string());
    assert_eq!(questions["items"].as_array().map(Vec::len), Some(100));
    assert_eq!(questions["items"][0]["id"], json!("Q000"));
    assert_eq!(questions["more"], json!(2));
    assert_eq!(
        snapshot["needsYou"]["blocked"],
        json!({
            "items": [{
                "session": "p1",
                "name": "ex",
                "agent": "alpha",
                "since": iso(now() - 6 * MINUTE),
            }],
            "more": 0,
        })
    );
    assert_eq!(
        snapshot["panes"],
        json!([
            {
                "session": "p1",
                "name": "ex",
                "agent": "alpha",
                "harness": "claude",
                "cwd": "/w/ex",
                "state": "blocked",
            },
            {
                "session": "p2",
                "name": "talk",
                "agent": "beta",
                "harness": "codex",
                "cwd": "/w/talk",
                "state": "unreadable",
                "pending": "cold (idle 6 min); input seen 3 s ago",
            },
            {
                "session": "p3",
                "name": "old",
                "agent": "beta",
                "harness": "pi",
                "cwd": "/w/old",
                "state": "gone",
            },
        ])
    );
    let alpha = &snapshot["agents"][0];
    assert_eq!(alpha["name"], json!("alpha"));
    assert_eq!(alpha["project"], json!("p1"));
    assert_eq!(alpha["lastTick"]["id"], json!("T4"));
    assert_eq!(alpha["lastTick"]["outcome"], Value::Null);
    assert_eq!(
        alpha["lastError"],
        json!({
            "id": "T2",
            "trigger": "brief",
            "admittedAt": iso(now() - 20 * MINUTE),
            "outcome": "error",
            "exitCode": null,
            "endedAt": iso(now() - 20 * MINUTE),
        })
    );
    assert_eq!(alpha["openAsks"], json!(1));
    let shot = storage.last_one_shot("alpha").expect("last").expect("one");
    assert_eq!(
        alpha["lastRun"],
        json!({ "kind": "one-shot", "at": shot.started_at, "outcome": "error" }),
        "the one-shot started after T4"
    );
    assert_eq!(
        snapshot["agents"][1],
        json!({
            "name": "beta",
            "project": null,
            "lastRun": null,
            "lastTick": null,
            "lastError": null,
            "openAsks": 0,
        })
    );
    let after = (parse_ms(&shot.started_at).expect("started") - now()) / MINUTE + 5;
    tick(&storage, "T5", after, Some(TickOutcome::Ok), None);
    assert_eq!(
        snapshot_of(&board)["agents"][0]["lastRun"],
        json!({ "kind": "tick", "at": iso(now() + after * MINUTE), "outcome": "ok" }),
        "a tick after the one-shot"
    );
    storage
        .begin_session("asked", run_id, "claude", None, Some("beta"), None, None)
        .expect("begin session");
    let asked = storage.last_one_shot("beta").expect("last").expect("one");
    assert_eq!(
        snapshot_of(&board)["agents"][1]["lastRun"],
        json!({ "kind": "one-shot", "at": asked.started_at, "outcome": null }),
        "an agent with no tick ran its one-shot"
    );
    assert_eq!(
        storage
            .proposal("GONE")
            .expect("read")
            .map(|found| found.status),
        Some(Status::Expired)
    );
    assert_eq!(
        storage.ask("A2").expect("read").map(|found| found.status),
        Some(AskStatus::Expired)
    );
}

// it: takes the exit code of the failed tick's session and caps blocked panes at 100
#[test]
fn takes_the_exit_code_of_the_failed_ticks_session() {
    let Seeded {
        storage,
        run: run_id,
        _dir,
    } = seeded();
    for index in 0..101 {
        storage
            .begin_session(
                &format!("b{index:03}"),
                run_id,
                "claude",
                Some(&pane(&format!("b{index}"), "/w")),
                Some("alpha"),
                None,
                None,
            )
            .expect("begin session");
    }
    tick(&storage, "T1", -30, Some(TickOutcome::Error), Some("t1"));
    let fleet = fleet_dir();
    let board = deps(
        &storage,
        spec_of(&fleet),
        pane_fn(Box::new(|_| Ok(PaneStatus::Agent(AgentStatus::Blocked)))),
    );
    let snapshot = snapshot_of(&board);
    assert_eq!(snapshot["agents"][0]["lastError"]["exitCode"], json!(3));
    assert_eq!(
        snapshot["needsYou"]["blocked"]["items"]
            .as_array()
            .map(Vec::len),
        Some(100)
    );
    assert_eq!(snapshot["needsYou"]["blocked"]["more"], json!(3));
    assert_eq!(
        snapshot["needsYou"]["blocked"]["items"][0]["since"],
        Value::Null
    );
}

type Asked = Rc<RefCell<Vec<Vec<String>>>>;

fn untrusted_board(
    storage: &Rc<Storage>,
    projects: Vec<ProjectSpec>,
    asked: &Asked,
    untrusted: impl Fn(&[String]) -> Vec<String> + 'static,
) -> BoardDeps {
    let mut board = deps(
        storage,
        FleetSpec {
            timezone: "Europe/Paris".into(),
            agents: Vec::new(),
            projects: projects.into(),
        },
        pane_fn(Box::new(|_| Ok(PaneStatus::Agent(AgentStatus::Idle)))),
    );
    let asked = Rc::clone(asked);
    board.untrusted = Some(Rc::new(move |repos: &[String]| {
        asked.borrow_mut().push(repos.to_vec());
        untrusted(repos)
    }));
    board
}

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| (*item).to_string()).collect()
}

// it: lists each repository of a Claude Code project that Claude Code has not trusted yet
#[test]
fn lists_each_untrusted_repository() {
    let Seeded { storage, _dir, .. } = seeded();
    let asked: Asked = Rc::default();
    let board = untrusted_board(
        &storage,
        vec![
            project("p1", HarnessKind::Claude, &["/r/a", "/r/b"]),
            project("p2", HarnessKind::Codex, &["/r/c"]),
            project("p3", HarnessKind::Claude, &[]),
        ],
        &asked,
        |repos| {
            repos
                .iter()
                .filter(|repo| *repo != "/r/a")
                .cloned()
                .collect()
        },
    );
    let snapshot = snapshot_of(&board);
    assert_eq!(*asked.borrow(), vec![strings(&["/r/a", "/r/b"])]);
    assert_eq!(
        snapshot["needsYou"]["trust"],
        json!({ "items": [{ "project": "p1", "repo": "/r/b" }], "more": 0 })
    );

    let board = untrusted_board(
        &storage,
        vec![project("p2", HarnessKind::Codex, &["/r/c"])],
        &asked,
        |repos| repos.to_vec(),
    );
    let none = snapshot_of(&board);
    assert_eq!(asked.borrow().len(), 1);
    assert_eq!(none["needsYou"]["trust"], json!({ "items": [], "more": 0 }));
}

// it: lists a repository two Claude Code projects share once, under the first
#[test]
fn lists_a_shared_repository_once() {
    let Seeded { storage, _dir, .. } = seeded();
    let asked: Asked = Rc::default();
    let board = untrusted_board(
        &storage,
        vec![
            project("p1", HarnessKind::Claude, &["/r/a", "/r/b"]),
            project("p2", HarnessKind::Claude, &["/r/b", "/r/c"]),
        ],
        &asked,
        |repos| repos.to_vec(),
    );
    let snapshot = snapshot_of(&board);
    assert_eq!(*asked.borrow(), vec![strings(&["/r/a", "/r/b", "/r/c"])]);
    assert_eq!(
        snapshot["needsYou"]["trust"],
        json!({
            "items": [
                { "project": "p1", "repo": "/r/a" },
                { "project": "p1", "repo": "/r/b" },
                { "project": "p2", "repo": "/r/c" },
            ],
            "more": 0,
        })
    );
}

// it: carries the latest brief, whatever its age
#[test]
fn carries_the_latest_brief() {
    let Seeded { storage, _dir, .. } = seeded();
    let day = 24 * 60 * MINUTE;
    let brief = |id: &str, created: i64| NewBrief {
        id: id.into(),
        since: iso(now() - 30 * day),
        until: iso(created),
        created_at: iso(created),
        changes: vec![format!("{id}: 1 ticks (1 ok)")],
        status: BriefStatus::Pending,
        note: "synthesis pending".into(),
        seen_at: iso(created),
    };
    storage
        .record_brief(&brief("old", now() - 20 * day))
        .expect("record brief");
    storage
        .record_brief(&brief("new", now() - 10 * day))
        .expect("record brief");
    let fleet = fleet_dir();
    let board = deps(
        &storage,
        spec_of(&fleet),
        pane_fn(Box::new(|_| Ok(PaneStatus::Agent(AgentStatus::Idle)))),
    );
    let snapshot = snapshot_of(&board);
    assert_eq!(
        snapshot["brief"],
        json!({
            "id": "new",
            "since": iso(now() - 30 * day),
            "until": iso(now() - 10 * day),
            "createdAt": iso(now() - 10 * day),
            "synthesis": null,
            "note": "synthesis pending",
            "changes": ["new: 1 ticks (1 ok)"],
        })
    );
}

// it: passes a storage error from a pane state on
#[test]
fn passes_a_storage_error_on() {
    let Seeded { storage, _dir, .. } = seeded();
    let broken_dir = temp_dir();
    let broken = open_storage(broken_dir.path().join("x.sqlite")).expect("open");
    broken.close().expect("close");
    let error = broken.proposal("x").expect_err("closed storage fails");
    let fleet = fleet_dir();
    let failure = error.clone();
    let board = deps(
        &storage,
        spec_of(&fleet),
        pane_fn(Box::new(move |_| Err(CallError::Storage(failure.clone())))),
    );
    let result = run(async { board_snapshot(&board).await });
    assert!(matches!(result, Err(CallError::Storage(found)) if found == error));
}

/// `{ ...base, ...over }`.
fn with(base: &Value, over: Value) -> Value {
    let mut merged = base.clone();
    if let (Some(target), Some(source)) = (merged.as_object_mut(), over.as_object()) {
        for (key, value) in source {
            target.insert(key.clone(), value.clone());
        }
    }
    merged
}

fn empty() -> Value {
    json!({
        "at": iso(now()),
        "timezone": "Europe/Paris",
        "paused": false,
        "daemon": { "pid": 1, "rssBytes": 48 * 1024 * 1024, "startedAt": iso(now()) },
        "needsYou": {
            "unknown": { "items": [], "more": 0 },
            "proposals": { "items": [], "more": 0 },
            "questions": { "items": [], "more": 0 },
            "blocked": { "items": [], "more": 0 },
            "kept": { "items": [], "more": 0 },
            "trust": { "items": [], "more": 0 },
        },
        "panes": [],
        "threads": { "items": [], "more": 0 },
        "agents": [],
        "brief": null,
        "reviews": null,
        "prReviews": null,
    })
}

fn empty_with(over: Value) -> Value {
    with(&empty(), over)
}

fn needs_with(over: Value) -> Value {
    json!({ "needsYou": with(&empty()["needsYou"], over) })
}

fn snap(value: &Value) -> Snapshot {
    Snapshot::from_value(value.clone()).expect("snapshot shape")
}

fn queued(id: &str, summary: &str) -> Value {
    json!({
        "id": id,
        "agent": "alpha",
        "tool": "fake.post",
        "summary": summary,
        "expiresAt": iso(now() + 30 * MINUTE),
    })
}

fn queued_default(id: &str) -> Value {
    queued(id, &format!("post {id}"))
}

fn agents_named(count: usize) -> Value {
    Value::Array(
        (0..count)
            .map(|index| {
                json!({
                    "name": format!("agent-{:02}", index + 1),
                    "project": null,
                    "lastTick": null,
                    "lastError": null,
                    "openAsks": 0,
                })
            })
            .collect(),
    )
}

fn idle_pane_in(session: &str, name: &str, harness: &str) -> Value {
    json!({
        "session": session,
        "name": name,
        "agent": null,
        "harness": harness,
        "cwd": "/w",
        "state": "idle",
    })
}

fn idle_pane(session: &str, name: &str) -> Value {
    idle_pane_in(session, name, "claude")
}

fn open_question(id: &str, from: Value, text: &str, options: Value) -> Value {
    json!({
        "id": id,
        "from": from,
        "project": null,
        "text": text,
        "options": options,
        "status": "open",
        "createdAt": iso(now()),
        "answer": null,
    })
}

fn working() -> Value {
    json!({
        "id": "t1",
        "project": "p1",
        "slug": "login",
        "kind": "thread",
        "state": "working",
        "dir": "/p/threads/t1",
        "branch": null,
        "base": null,
        "error": null,
        "session": null,
        "pr": null,
        "resolution": null,
        "kept": null,
        "parent": null,
        "createdAt": iso(now()),
    })
}

// it: counts what needs the owner, shown or not, and says paused
#[test]
fn counts_what_needs_the_owner_on_the_tab_bar() {
    assert_eq!(render_line(&snap(&empty())), "fleet");
    assert_eq!(
        render_line(&snap(&empty_with(json!({ "paused": true })))),
        "fleet · paused"
    );
    let mut busy = empty_with(needs_with(json!({
        "unknown": { "items": [queued_default("U1")], "more": 0 },
        "questions": { "items": [], "more": 2 },
        "blocked": {
            "items": [{ "session": "p1", "name": "ex", "agent": null, "since": null }],
            "more": 0,
        },
    })));
    busy["paused"] = json!(true);
    assert_eq!(render_line(&snap(&busy)), "fleet · 4 need you · paused");
}

fn panel_snapshot() -> Value {
    let mut first = open_question(
        "Q1",
        json!({ "thread": "t1" }),
        "Merge now,\nor wait for the freeze?",
        json!([{ "key": "a", "label": "Merge now" }, { "key": "b", "label": "Wait" }]),
    );
    first["recommended"] = json!("b");
    let second = open_question("Q2", json!({ "thread": "t1" }), "Which base?", json!([]));
    let mut value = empty_with(needs_with(json!({
        "proposals": { "items": [queued("P1", "merge #87")], "more": 0 },
        "questions": { "items": [first, second], "more": 1 },
    })));
    let mut thread = working();
    thread["branch"] = json!("feat/login");
    thread["pr"] = json!({ "number": 87, "title": "Log in\nwith a key", "state": "open", "waiting": null, "url": "https://github.com/o/r/pull/87" });
    thread["ticket"] = json!({ "identifier": "ENG-12", "title": "Log\nin" });
    value["threads"] = json!({ "items": [thread], "more": 0 });
    value["panes"] = json!([idle_pane("s9", "scratch")]);
    value["agents"] = agents_named(1);
    value["agents"][0]["lastTick"] = json!({
        "id": 1, "trigger": "timer", "slot": null, "admittedAt": iso(now() - 3 * MINUTE),
        "endedAt": iso(now() - 2 * MINUTE), "outcome": "ok", "exitCode": 0,
    });
    value["decided"] = json!([
        { "at": iso(now() - MINUTE), "by": "interlocutor", "what": "Pick a scope", "answer": "go", "kind": "question", "project": "web", "from": "product/eng-12", "note": "only the api" },
    ]);
    value["prReviews"] = json!([
        { "repo": "o/r", "number": 3, "head": "abcdef12", "state": "reviewed", "note": null, "verdict": null },
    ]);
    value["reviews"] = json!({
        "dir": "/state", "off": false, "watched": 3, "more": 2,
        "prs": [{
            "repo": "o/a", "number": 1, "state": "waiting", "sha": null, "mode": null,
            "attempt": null, "exitCode": null, "updatedAt": null, "approvalPending": false,
            "clean": false, "tooBig": null, "report": null,
        }],
    });
    value
}

// it: leaves a question's options to the board when the panel cannot show them as they are: characters that draw as nothing or else, collapsed blanks, or two options that look the same once joiners and variation selectors are gone; keeps NBSP, emoji joiners and variation selectors
#[test]
fn leaves_options_the_panel_cannot_show_faithfully_to_the_board() {
    let decision_of = |text: &str, options: Value| {
        let question = open_question("Q1", json!({ "thread": "t1" }), text, options);
        let value = empty_with(needs_with(json!({
            "questions": { "items": [question], "more": 0 },
        })));
        let json = board_json(&snap(&value), None).expect("json");
        json["stages"][0]["topics"][0]["decisions"][0].clone()
    };
    let options_of = |text: &str, options: Value| decision_of(text, options)["options"].clone();
    let plain = json!([{ "key": "a", "label": "Merge now" }, { "key": "b", "label": "Wait" }]);
    assert_eq!(options_of("Merge?", plain.clone()), plain);
    assert_eq!(options_of("Merge\u{200b}?", plain.clone()), json!([]));
    assert_eq!(
        options_of(
            "Pick",
            json!([{ "key": "a", "label": "a  b" }, { "key": "b", "label": "a b" }])
        ),
        json!([])
    );
    assert_eq!(
        options_of(
            "Pick",
            json!([{ "key": "a", "label": "same" }, { "key": "b", "label": "same" }])
        ),
        json!([])
    );
    assert_eq!(
        options_of("Pick", json!([{ "key": "a\u{7}", "label": "go" }])),
        json!([])
    );
    let kept =
        |label: &str| json!([{ "key": "a", "label": label }, { "key": "b", "label": "Wait" }]);
    for label in [
        "Merge\u{a0}now",
        "Merge\u{202f}now",
        "Cafe\u{301}",
        "\u{928}\u{92e}\u{938}\u{94d}\u{924}\u{947}",
        "Ship \u{1f469}\u{200d}\u{1f4bb}",
        "Go \u{2764}\u{fe0f}",
    ] {
        assert_eq!(options_of("Merge?", kept(label)), kept(label), "{label:?}");
    }
    assert_eq!(options_of("Line one\nline\ttwo?", plain.clone()), plain);
    for label in [
        "Wa\u{1b}it",
        "Wa\u{600}it",
        "Wa\u{200e}it",
        "Wait\u{e0100}",
        "Wait\u{2800}",
        "Wait\u{3164}",
        "Wait\u{e000}",
        "Wait\u{378}",
        "Wa\u{2028}it",
        "Wa\u{2029}it",
        "Wait\u{180e}",
        "Wa\nit",
        "Wa\tit",
    ] {
        assert_eq!(options_of("Pick", kept(label)), json!([]), "{label:?}");
    }
    for twin in ["Wait\u{200d}", "Wait\u{fe0f}", "Wait\u{a0}", "\u{200d}"] {
        assert_eq!(options_of("Pick", kept(twin)), json!([]), "{twin:?}");
    }
    assert_eq!(
        options_of("Pick", json!([{ "key": "a\u{2800}", "label": "go" }])),
        json!([])
    );
    assert_eq!(options_of("Pick\u{3164}?", plain.clone()), json!([]));
    assert_eq!(options_of("Pick\u{1b}[2J?", plain.clone()), json!([]));
    for (one, other) in [
        ("Caf\u{e9}", "Cafe\u{301}"),
        ("\u{c5}", "\u{212b}"),
        ("\u{ac00}", "\u{1100}\u{1161}"),
    ] {
        let twins = json!([{ "key": "a", "label": one }, { "key": "b", "label": other }]);
        assert_eq!(options_of("Pick", twins), json!([]), "{other:?}");
    }
    let emoji = decision_of(
        "Keep  the \u{1f469}\u{200d}\u{1f4bb}\u{a0}emoji?",
        plain.clone(),
    );
    assert_eq!(
        (&emoji["text"], &emoji["options"]),
        (&json!("Keep the \u{1f469}\u{200d}\u{1f4bb} emoji?"), &plain)
    );
}

// it: exposes a member's session only while its pane is in the snapshot
#[test]
fn exposes_only_live_member_sessions_in_json() {
    for (session, panes, expected) in [
        (None, vec![idle_pane("s1", "login")], Value::Null),
        (Some("s1"), vec![], Value::Null),
        (Some("s1"), vec![idle_pane("other", "scratch")], Value::Null),
        (Some("s1"), vec![idle_pane("s1", "login")], json!("s1")),
    ] {
        let mut value = panel_snapshot();
        value["threads"]["items"][0]["session"] = json!(session);
        value["panes"] = json!(panes);
        let board = board_json(&snap(&value), None).expect("json");
        let member = board["stages"]
            .as_array()
            .expect("stages")
            .iter()
            .flat_map(|stage| stage["topics"].as_array().expect("topics"))
            .flat_map(|topic| topic["members"].as_array().expect("members"))
            .find(|member| member["id"] == "t1")
            .expect("member");
        assert_eq!(member.get("session"), Some(&expected), "{session:?}");
        if expected.is_null() {
            assert!(member["pane"].is_null());
        } else {
            assert_eq!(member["pane"]["state"], "idle");
            assert_eq!(member["pane"]["harness"], "claude");
        }
    }
}

// it: shows the activity signals of a thread row in the text board, the topo for Slack and the JSON
#[test]
fn thread_rows_carry_activity_signals() {
    let mut value = panel_snapshot();
    value["needsYou"]["questions"] = json!({ "items": [], "more": 0 });
    let thread = &mut value["threads"]["items"][0];
    thread["activity"] = json!({
        "tool": "Bash", "running": true, "toolAt": iso(now() - 12 * MINUTE),
        "at": iso(now() - 12 * MINUTE), "stalled": true,
    });
    thread["wake"] = json!("review by alice");
    thread["checks"] = json!("failed");
    let board = board_json(&snap(&value), None).expect("json");
    let member = board["stages"]
        .as_array()
        .expect("stages")
        .iter()
        .flat_map(|stage| stage["topics"].as_array().expect("topics"))
        .flat_map(|topic| topic["members"].as_array().expect("members"))
        .find(|member| member["id"] == "t1")
        .expect("member");
    assert_eq!(member["activity"]["stalled"], json!(true));
    assert_eq!(member["activity"]["tool"], json!("Bash"));
    assert_eq!(member["activity"]["minutes"], json!(12));
    assert_eq!(member["wake"], json!("review by alice"));
    assert_eq!(member["checks"], json!("failed"));
    assert_eq!(member["review"], Value::Null);
    let note = "stalled 12 min · last tool Bash";
    assert!(member["fact"].as_str().expect("fact").contains(note));
    let lines = render_topo(&snap(&value), Some("login"), 200, None)
        .expect("render")
        .expect("match");
    assert!(lines.iter().any(|line| line.contains(note)), "{lines:#?}");
    let (_, text) = slack_topo(&value, Some("login")).expect("slack");
    for signals in [note, "wake pending: review by alice", "checks failed"] {
        assert!(member["fact"].as_str().expect("fact").contains(signals));
        assert!(
            lines.iter().any(|line| line.contains(signals)),
            "{lines:#?}"
        );
        assert!(text.contains(signals), "{text}");
    }
    // The PR's single waiting state is checks or review, never both.
    value["threads"]["items"][0]["checks"] = Value::Null;
    value["threads"]["items"][0]["review"] = json!("changes-requested");
    let lines = render_topo(&snap(&value), Some("login"), 200, None)
        .expect("render")
        .expect("match");
    assert!(
        lines
            .iter()
            .any(|line| line.contains("review changes-requested")),
        "{lines:#?}"
    );
    // A pending state the fact already says is not repeated.
    value["threads"]["items"][0]["pr"]["waiting"] = json!("changes requested");
    let board = board_json(&snap(&value), None).expect("json");
    let fact = board["stages"]
        .as_array()
        .expect("stages")
        .iter()
        .flat_map(|stage| stage["topics"].as_array().expect("topics"))
        .flat_map(|topic| topic["members"].as_array().expect("members"))
        .find(|member| member["id"] == "t1")
        .expect("member")["fact"]
        .as_str()
        .expect("fact")
        .to_string();
    assert!(fact.contains("Changes requested"), "{fact}");
    assert!(!fact.contains("review changes-requested"), "{fact}");
    // A thread that still moves shows when its last tool ran.
    value["threads"]["items"][0]["activity"] = json!({
        "tool": "Bash", "running": false, "at": iso(now() - MINUTE), "toolAt": iso(now() - 3 * MINUTE), "stalled": false,
    });
    let lines = render_topo(&snap(&value), Some("login"), 200, None)
        .expect("render")
        .expect("match");
    assert!(
        lines
            .iter()
            .any(|line| line.contains("last tool Bash 3m ago")),
        "{lines:#?}"
    );
}

// it: shows the progress note and its age in the JSON and `fleet topo`, one line and bounded, never in Slack `topo`
#[test]
fn thread_rows_carry_the_progress_note() {
    let mut value = panel_snapshot();
    value["needsYou"]["questions"] = json!({ "items": [], "more": 0 });
    let thread = &mut value["threads"]["items"][0];
    thread["note"] = json!("review\n round   1");
    thread["noteAt"] = json!(iso(now() - 4 * MINUTE));
    let board = board_json(&snap(&value), None).expect("json");
    let member = board["stages"]
        .as_array()
        .expect("stages")
        .iter()
        .flat_map(|stage| stage["topics"].as_array().expect("topics"))
        .flat_map(|topic| topic["members"].as_array().expect("members"))
        .find(|member| member["id"] == "t1")
        .expect("member");
    assert_eq!(member["note"], json!("review round 1"));
    // The present fact is also sent alone, without the note and its signals.
    assert_eq!(member["base"], json!("#87 · Status unavailable"));
    assert_eq!(member["noteAt"], thread_note_at(&value));
    assert_eq!(member["kept"], json!(false));
    let signal = "note: review round 1 (4m ago)";
    assert!(member["fact"].as_str().expect("fact").contains(signal));
    let lines = render_topo(&snap(&value), Some("login"), 200, None)
        .expect("render")
        .expect("match");
    assert!(lines.iter().any(|line| line.contains(signal)), "{lines:#?}");
    // The note is agent-written: it stays off Slack, the row does not.
    let (_, text) = slack_topo(&value, Some("login")).expect("slack");
    assert!(text.contains("ENG-12 Log in"), "{text}");
    assert!(!text.contains("review round"), "{text}");
    // A row without a note says nothing of one.
    value["threads"]["items"][0]["note"] = Value::Null;
    let lines = render_topo(&snap(&value), Some("login"), 200, None)
        .expect("render")
        .expect("match");
    assert!(
        lines.iter().all(|line| !line.contains("note:")),
        "{lines:#?}"
    );
}

fn thread_note_at(value: &Value) -> Value {
    value["threads"]["items"][0]["noteAt"].clone()
}

fn facts_of(board: &Value) -> Vec<String> {
    board["stages"]
        .as_array()
        .expect("stages")
        .iter()
        .flat_map(|stage| stage["topics"].as_array().expect("topics"))
        .flat_map(|topic| {
            let mut facts = vec![topic["fact"].as_str().expect("fact").to_string()];
            facts.extend(
                topic["members"]
                    .as_array()
                    .expect("members")
                    .iter()
                    .map(|member| member["fact"].as_str().expect("fact").to_string()),
            );
            facts
        })
        .collect()
}

// it: a session with no tool call yet keeps the board readable and says no tool
#[test]
fn a_thread_without_a_tool_call_keeps_the_board_working() {
    let mut value = panel_snapshot();
    value["needsYou"]["questions"] = json!({ "items": [], "more": 0 });
    value["threads"]["items"][0]["activity"] = json!({
        "tool": null, "running": false, "at": iso(now() - MINUTE), "toolAt": null, "stalled": false,
    });
    let board = board_json(&snap(&value), None).expect("json");
    assert!(
        facts_of(&board)
            .iter()
            .all(|fact| !fact.contains("last tool"))
    );
    assert!(render_topo(&snap(&value), Some("login"), 200, None).is_ok());
}

// it: counts the stalled members of a family and keeps their shared status
#[test]
fn a_family_keeps_its_shared_status_and_counts_the_stalled_members() {
    let tag = ticket_tag("ENG-1790", "Restrict old agent tokens");
    let activity = |tool: &str, stalled: bool| json!({ "tool": tool, "running": false, "at": iso(now()), "toolAt": iso(now()), "stalled": stalled });
    let mut value = empty();
    value["threads"] = json!({ "items": [
        thread_of("c2", "coord", "working", json!({ "ticket": tag })),
        thread_of("w1", "w1-slug", "working", json!({ "parent": "c2", "ticket": tag, "activity": activity("Read", true) })),
        thread_of("w2", "w2-slug", "working", json!({ "parent": "c2", "ticket": tag, "activity": activity("Bash", false) })),
    ], "more": 0 });
    let board = board_json(&snap(&value), None).expect("json");
    let facts = facts_of(&board);
    assert!(
        facts
            .iter()
            .any(|fact| fact == "2 threads · No agent running · 1 stalled"),
        "{facts:#?}"
    );
}

#[test]
fn review_requests_are_bounded_pending_first_and_never_export_unverified_approval_or_private_data()
{
    use fleet::storage::db::{NewSlackPost, SlackKind, SlackReview, SlackReviewExecutor};
    let Seeded { storage, _dir, .. } = seeded();
    let request = |id: &str| SlackReview {
        thread: id.into(),
        channel: "C-private-channel".into(),
        root_ts: format!("root-{id}"),
        request_ts: format!("request-{id}"),
        repo: "o/r".into(),
        number: 7,
        head: "a".repeat(40),
        reviewer: "private-reviewer".into(),
        own: false,
        baseline_review: 0,
        executor: SlackReviewExecutor::Watcher,
        receipt: None,
        created_at: iso(now() - 2 * 24 * 60 * MINUTE),
        verify_started_at: None,
        result: None,
        reaction: "pending".into(),
        reacted_at: None,
    };
    for id in ["pending", "reported", "posted", "old"] {
        storage.insert_slack_review(&request(id)).unwrap();
    }
    let approved = json!({"verdict":"approved","summary":"PRIVATE-DIAGNOSTIC xoxb-private-secret","review_url":null}).to_string();
    for id in ["reported", "posted"] {
        storage.set_slack_review_result(id, &approved).unwrap();
    }
    storage
        .insert_slack_post(&NewSlackPost {
            channel: "C-private-channel".into(),
            ts: "private-post".into(),
            kind: SlackKind::Review,
            item: "posted".into(),
            thread: Some("posted".into()),
            generation: String::new(),
            posted_at: iso(now()),
        })
        .unwrap();
    storage
        .finish_slack_review_reaction("old", false, &iso(now() - 2 * 24 * 60 * MINUTE), 0)
        .unwrap();
    for n in 0..101 {
        let id = format!("finished-{n:03}");
        storage.insert_slack_review(&request(&id)).unwrap();
        storage
            .set_slack_review_result(
                &id,
                &json!({"verdict":"inconclusive","summary":"PRIVATE-DIAGNOSTIC","review_url":null})
                    .to_string(),
            )
            .unwrap();
        storage
            .finish_slack_review_reaction(&id, false, &iso(now()), 0)
            .unwrap();
    }
    storage
        .set_slack_review_receipt("pending", &format!("accepted\t{}", "a".repeat(40)))
        .unwrap();
    let bounded = storage
        .recent_slack_reviews(&iso(now() - 24 * 60 * MINUTE), 1_000)
        .unwrap();
    assert_eq!(bounded.items.len(), 100, "storage clamps excessive limits");
    assert_eq!(bounded.total, 104);
    let fleet = fleet_dir();
    let mut board = deps(
        &storage,
        spec_of(&fleet),
        pane_fn(Box::new(|_| Ok(PaneStatus::Gone))),
    );
    board.now = Some(Rc::new(now));
    let raw = snapshot_of(&board);
    let page = &raw["reviewRequests"];
    assert_eq!(page["items"].as_array().unwrap().len(), 100);
    assert_eq!(page["more"], 4);
    let rows = page["items"].as_array().unwrap();
    assert!(rows[..3].iter().all(|row| row["delivery"] == "pending"));
    assert_eq!(
        rows.iter().find(|row| row["id"] == "pending").unwrap()["intake"],
        "accepted"
    );
    let reported = rows.iter().find(|row| row["id"] == "reported").unwrap();
    assert_eq!(reported["verifying"], true);
    assert!(
        reported["verdict"].is_null(),
        "an unverified worker report is not GitHub approval"
    );
    let posted = rows.iter().find(|row| row["id"] == "posted").unwrap();
    assert_eq!(posted["verdict"], "approved");
    assert_eq!(
        posted["delivery"], "pending",
        "publication and reaction completion are distinct"
    );
    assert!(rows.iter().all(|row| row["id"] != "old"));
    for value in [&raw, &board_json(&snap(&raw), None).unwrap()] {
        let encoded = value.to_string();
        for private in [
            "PRIVATE-DIAGNOSTIC",
            "xoxb-private-secret",
            "C-private-channel",
            "private-reviewer",
            "root-pending",
            "request-pending",
        ] {
            assert!(!encoded.contains(private), "leaked {private}");
        }
    }
}

#[test]
fn exposes_review_service_evidence_without_joining_it_to_work_subjects() {
    let mut value = panel_snapshot();
    value["reviews"]["prs"][0]["mode"] = json!("verify");
    value["reviews"]["prs"][0]["seenSha"] = json!("a".repeat(40));
    value["reviews"]["prs"][0]["seenAt"] = json!("2026-11-13T10:00:00Z");
    let board = board_json(&snap(&value), None).expect("json");
    assert_eq!(board["reviewDetails"]["watched"][0]["mode"], "verify");
    assert_eq!(
        board["reviewDetails"]["watched"][0]["seenSha"],
        "a".repeat(40)
    );
    assert_eq!(
        board["reviewDetails"]["watched"][0]["seenAt"],
        "2026-11-13T10:00:00Z"
    );
    assert!(
        board["reviewDetails"]["requests"].is_null(),
        "legacy daemon coverage stays unknown"
    );
    assert_eq!(board["reviewDetails"]["off"], false);
    assert_eq!(board["reviewDetails"]["more"], 2);
    assert_eq!(board["reviewDetails"]["watched"][0]["repo"], "o/a");
    assert!(board["reviewDetails"]["watched"][0]["sha"].is_null());
    assert_eq!(board["reviewDetails"]["records"][0]["head"], "abcdef12");
    assert!(board["reviewDetails"]["records"][0]["verdict"].is_null());
    value["reviews"] = json!({ "error": "read\nfailed" });
    let failed = board_json(&snap(&value), None).expect("json");
    assert_eq!(failed["reviewDetails"]["error"], "read failed");
    assert!(failed["reviewDetails"]["off"].is_null());
    assert_eq!(failed["reviewDetails"]["watched"], json!([]));
    value["reviews"] = Value::Null;
    value["prReviews"] = Value::Null;
    let absent = board_json(&snap(&value), None).expect("json");
    assert!(absent["reviewDetails"]["off"].is_null());
    assert_eq!(absent["reviewDetails"]["records"], json!([]));
}

#[test]
fn keeps_work_identity_and_ticket_project_when_questions_attach() {
    let mut value = panel_snapshot();
    let subject = |value: &Value, work_id: &str| {
        board_json(&snap(value), None).expect("json")["stages"]
            .as_array()
            .expect("stages")
            .iter()
            .flat_map(|stage| stage["topics"].as_array().expect("topics"))
            .find(|topic| topic["workId"] == work_id)
            .expect("stable subject")
            .clone()
    };
    let asking = subject(&value, "thread:t1");
    assert_eq!(asking["id"], "Q1");
    value["needsYou"]["questions"]["items"] = json!([]);
    let working_subject = subject(&value, "thread:t1");
    assert_eq!(working_subject["id"], "t1");
    value["threads"]["items"] = json!([]);
    value["tickets"] = json!({ "items": [{
        "id": "i-5", "identifier": "ENG-5", "title": "A ticket", "project": "p1",
        "state": "asking", "thread": null, "question": "Q3",
    }], "more": 0 });
    value["needsYou"]["questions"]["items"] = json!([open_question(
        "Q3",
        json!({ "agent": "chief" }),
        "Scope?",
        json!([]),
    )]);
    let asking = subject(&value, "ticket:i-5");
    assert_eq!(asking["id"], "Q3");
    assert_eq!(asking["project"], "p1");
    value["needsYou"]["questions"]["items"] = json!([]);
    value["tickets"]["items"][0]["state"] = json!("started");
    let started = subject(&value, "ticket:i-5");
    assert_eq!(started["project"], "p1");
    value["threads"]["items"] = json!([working()]);
    value["tickets"]["items"][0]["thread"] = json!("t1");
    assert_eq!(subject(&value, "ticket:i-5")["members"][0]["id"], "t1");
}

// it: builds the panel's data from the same topics as the text board, or ok false with down or error
#[test]
fn builds_the_panel_data_as_json() {
    let print = |reply: Result<Value, FetchError>| {
        let fetched = reply.map_err(|error| match error {
            FetchError::Unreachable(cause) => ("down", cause),
            FetchError::Timeout(cause) => ("timeout", cause),
            FetchError::Failed(cause) => ("error", cause),
        });
        feed_json(fetched, Some("/w"))
    };
    let value = print(Ok(panel_snapshot()));
    assert_eq!(value["version"], 1);
    let mut partial = panel_snapshot();
    partial["threads"]["more"] = json!(3);
    partial["tickets"] = json!({"items":[], "more":2});
    partial["recent"] = json!({"items":[], "more":1});
    let printed = print(Ok(partial.clone()));
    assert_eq!(
        (&printed["moreWork"], &printed["moreLive"]),
        (&json!(6), &json!(5))
    );
    partial["threads"]["more"] = json!(0);
    partial["tickets"] = json!({"items":[], "more":0});
    let history = print(Ok(partial));
    assert_eq!(
        (&history["moreWork"], &history["moreLive"]),
        (&json!(1), &json!(0))
    );
    assert_eq!(
        (
            &value["ok"],
            &value["clock"],
            &value["need"],
            &value["hidden"],
            value.get("work")
        ),
        (&json!(true), &json!("12:00"), &json!(4), &json!(1), None)
    );
    assert_eq!(
        (
            &value["decided"],
            &value["reviews"],
            &value["daemonMb"],
            &value["brief"]
        ),
        (&json!(1), &json!(4), &json!(48), &Value::Null)
    );
    assert_eq!(
        value["decidedItems"],
        json!([{ "at": "11:59", "by": "interlocutor", "what": "Pick a scope", "answer": "go", "kind": "question", "project": "web", "from": "product/eng-12", "note": "only the api" }])
    );
    let needs = &value["stages"][0];
    assert_eq!(
        (&needs["stage"], &needs["title"], &needs["count"]),
        (&json!("needs"), &json!("Needs you"), &json!(2))
    );
    assert_eq!(value["stages"].as_array().map(Vec::len), Some(1));
    let proposal = &needs["topics"][0];
    assert_eq!(
        (&proposal["kind"], &proposal["id"], &proposal["excerpt"]),
        (&json!("proposal"), &json!("P1"), &json!("merge #87"))
    );
    let thread = &needs["topics"][1];
    assert_eq!(
        (&thread["kind"], &thread["id"], &thread["name"]),
        (&json!("question"), &json!("Q1"), &json!("ENG-12 Log in"))
    );
    assert_eq!(
        thread["decisions"],
        json!([
            {
                "kind": "question", "id": "Q1", "label": "Merge now, or wait for the freeze?",
                "text": "Merge now,\nor wait for the freeze?", "seen": null,
                "options": [{ "key": "a", "label": "Merge now" }, { "key": "b", "label": "Wait" }],
                "recommended": "b", "recommendedText": null,
            },
            {
                "kind": "question", "id": "Q2", "label": "Which base?", "text": "Which base?", "seen": null,
                "options": [], "recommended": null, "recommendedText": null,
            },
        ])
    );
    assert_eq!(
        thread["members"],
        json!([{
            "id": "t1", "project": "p1", "slug": "login", "state": "working", "stage": "progress",
            "fact": thread["members"][0]["fact"], "base": "Answer question",
            "branch": "feat/login", "session": null,
            "pane": null, "limitedUntil": null,
            "activity": null, "wake": null, "checks": null, "review": null, "note": null, "noteAt": null, "kept": false,
            "pr": { "number": 87, "title": "Log in with a key", "state": "open", "waiting": null, "url": "https://github.com/o/r/pull/87" },
            "ticket": { "identifier": "ENG-12", "title": "Log in", "url": null },
        }])
    );
    assert!(
        thread["members"][0]["fact"]
            .as_str()
            .is_some_and(|fact| !fact.is_empty())
    );
    assert_eq!(proposal["members"], json!([]));
    assert_eq!(thread["ticketState"], Value::Null);
    let mut ticketed = panel_snapshot();
    ticketed["tickets"] = json!({ "items": [{
        "id": "i-5", "identifier": "ENG-5", "title": "A ticket", "project": "p1",
        "state": "started", "thread": null, "question": null,
    }], "more": 0 });
    let ticketed = print(Ok(ticketed));
    let progress = ticketed["stages"]
        .as_array()
        .and_then(|stages| stages.iter().find(|stage| stage["stage"] == "progress"))
        .expect("progress");
    assert_eq!(progress["topics"][0]["project"], json!("p1"));
    assert_eq!(
        (
            &progress["topics"][0]["id"],
            &progress["topics"][0]["ticketState"]
        ),
        (&json!("ticket:i-5"), &json!("started"))
    );
    assert_eq!(
        value["others"],
        json!([{ "session": "s9", "name": "scratch", "state": "idle", "path": "~" }])
    );
    assert_eq!(
        value["agents"],
        json!([{ "name": "agent-01", "project": null, "state": "ok", "fact": "ran 3m ago · ok" }])
    );
    assert_eq!(
        print(Err(FetchError::Unreachable("connect ENOENT".into()))),
        json!({ "ok": false, "error": "down", "detail": "connect ENOENT" })
    );
    assert_eq!(
        print(Err(FetchError::Failed(format!(
            "no\n\u{200b}pe {}",
            "x".repeat(400)
        )))),
        json!({ "ok": false, "error": "error", "detail": format!("no pe {}", "x".repeat(294)) })
    );
    assert_eq!(
        print(Err(FetchError::Timeout("no answer within 2000 ms".into()))),
        json!({ "ok": false, "error": "timeout", "detail": "no answer within 2000 ms" })
    );
    let shapeless = print(Ok(json!({ "at": "x" })));
    assert_eq!(
        (&shapeless["ok"], &shapeless["error"]),
        (&json!(false), &json!("error"))
    );
    assert!(
        shapeless["detail"]
            .as_str()
            .is_some_and(|detail| detail.contains("missing field")),
        "{shapeless}"
    );
    let mut zoned = panel_snapshot();
    zoned["timezone"] = json!("Mars/Olympus");
    let zoned = print(Ok(zoned));
    assert_eq!(zoned["error"], json!("error"));
    assert!(
        zoned["detail"]
            .as_str()
            .is_some_and(|detail| detail.contains("Mars/Olympus")),
        "{zoned}"
    );
}

// it: draws on start, on r (repainting every cell), on its timer and on resize at the new width, never two requests at once, and restores the terminal on q

// it: shows why it cannot reach the daemon and keeps polling, marks a board older than 10 s stale, quits on Ctrl-C and stops on an output error or close

// it: takes an arrow split across two reads as one key, and a lone Esc as Esc once nothing follows it

// it: quits on a q and drops the keys after it in the same read

// it: takes an arrow cut after its bracket, or over three reads, as one key, so no part of it becomes answer text

// it: keeps a cut arrow whose end comes late out of the answer, types a paste with its newline as text, lets an unended paste go after a second, and quits on a Ctrl-C after a held sequence

// it: shows a snapshot it cannot read as an error it retries, keeps taking keys, and draws the next good one

// it: writes the control characters of a daemon error as \u{hex} on the board

// it: fills exactly its rows with the header first and the keys, a status or a daemon error last, follows the cursor, and pins the item footer to the bottom

// it: reaches every agent below a single pane on 24 rows with G, steps back with k, and shows the cursor again once back

// it: applies an intent once, after the first good read, and not after a stop

// it: opens the item --item names, not the first of its kind, once the first frame is drawn

// it: draws an item it cannot render as one error line, redraws the detail when the zone changes, and shows a malformed reply as a refusal

// it: shows a call that throws as a refusal, and draws nothing once stopped before a held reply lands

// it: sends a decision made while a poll is in flight once that poll lands, and nothing when the board stops first

// it: approves only once every line of the current layout has been drawn, keeps the read lines across a refresh, and starts over on a resize that rewraps the item

// it: reads every row of a long item back from the replayed screen in order, with the markdown and emoji arguments in their revealed form, and approves only after the last row was drawn

// it: credits no row of a detail frame when the terminal grows or shrinks while the frame is written, forgets the rows read on a resize event (the size may have gone and come back), and credits the rows drawn after

// it: refuses every decision while the item draws as an error or wider than the pane

// it: draws only the key line or the refusal on a pane too short for the footer, and reads no line of the item there

// it: draws the first rows of a refusal that wraps on a pane too narrow and too short to decide

// it: draws the footer lines and each decision's status unstyled, and after an approval selects the next item with the approved one gone

// it: keeps the scroll past the last entry across a refresh, and scrolls back to the selection once a refresh adds an entry after it

fn herdr_wrapper(fake: &platform::FakeHerdr) -> TempDir {
    let dir = temp_dir();
    let path = dir.path().join("herdr");
    std::fs::write(
        &path,
        format!(
            "#!/bin/sh\nFAKE_HERDR_DIR='{}' exec '{}' \"$@\"\n",
            fake.dir.display(),
            fake.binary.display()
        ),
    )
    .expect("write wrapper");
    std::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o755))
        .expect("chmod wrapper");
    dir
}

// it: lists the repositories the configured Claude Code home has not trusted
#[test]
fn lists_the_repositories_claude_code_has_not_trusted() {
    run(async {
        let fake = platform::fake_herdr();
        let wrapper = herdr_wrapper(&fake);
        let home = temp_dir();
        let repos = [temp_dir(), temp_dir()];
        let trusted = std::fs::canonicalize(repos[0].path()).expect("realpath");
        std::fs::write(
            home.path().join(".claude.json"),
            json!({ "projects": { trusted.to_string_lossy(): { "hasTrustDialogAccepted": true } } })
                .to_string(),
        )
        .expect("write claude.json");
        let harness = install_fake_harness(&held(temp_dir()));
        let project_dir = temp_dir();
        let fleet = write_fleet(FleetFixture {
            toml: Some(format!(
                "timezone = \"Europe/Paris\"\n[binaries]\nnode = \"{}\"\nherdr = \"{}\"\nclaude = \"{}\"\n[homes]\nclaude = \"{}\"\n",
                node_path().display(),
                wrapper.path().join("herdr").display(),
                harness.display(),
                home.path().display()
            )),
            agents: files(&[]),
            projects: files(&[(
                "p1.md",
                &project_file(
                    &format!(
                        "goal: First\ndir: {}\nrepos: [{}, {}]\nthreadHarness:\n  kind: claude",
                        project_dir.path().display(),
                        repos[0].path().display(),
                        repos[1].path().display()
                    ),
                    "Be careful.",
                ),
            )]),
        });
        let setup = Setup::with_fleet(fleet);
        let daemon = start_daemon(setup.options()).await.expect("start");
        let reply = call(&setup.socket(), json!({ "method": "board" })).await;
        assert_eq!(
            reply["result"]["needsYou"]["trust"],
            json!({
                "items": [{ "project": "p1", "repo": repos[1].path().to_string_lossy() }],
                "more": 0,
            })
        );
        daemon.stop().await.expect("stop");
    });
}

// it: answers the board method, shows a blocked pane and refuses params
#[test]
fn answers_the_board_method() {
    run(async {
        let fake = platform::fake_herdr();
        let wrapper = herdr_wrapper(&fake);
        let fleet = fleet_dir_with(&wrapper.path().join("herdr"));
        let setup = Setup::with_fleet(fleet);
        let daemon = start_daemon(setup.options()).await.expect("start");
        let cwd = temp_dir();
        let started = daemon
            .start_pane_session(PaneRequest {
                label: Default::default(),
                name: "ex".into(),
                harness: HarnessProfile {
                    kind: HarnessKind::Claude,
                    model: Some("m1".into()),
                    args: Some(Vec::new()),
                    context_limit: None,
                },
                cwd: cwd.path().to_string_lossy().into_owned(),
                timeout_ms: None,
                agent: None,
                thread: None,
            })
            .await
            .expect("start pane");
        let PaneStartResult::Started { session_id } = started else {
            panic!("no pane session");
        };
        daemon
            .prompt_pane_session(&session_id, "block", 5000, true)
            .await
            .expect("prompt");
        let socket = setup.socket();
        let reply = call(&socket, json!({ "method": "board" })).await;
        assert_eq!(reply["ok"], json!(true));
        assert_eq!(reply["result"]["timezone"], json!("Europe/Paris"));
        // The daemon runs in this process, as `process.pid` is in the TS.
        assert_eq!(reply["result"]["daemon"]["pid"], json!(std::process::id()));
        let pane = &reply["result"]["panes"][0];
        assert_eq!(pane["session"], json!(session_id));
        assert_eq!(pane["name"], json!("ex"));
        assert_eq!(pane["state"], json!("blocked"));
        assert_eq!(reply["result"]["panes"].as_array().map(Vec::len), Some(1));
        let blocked = &reply["result"]["needsYou"]["blocked"]["items"];
        assert_eq!(blocked.as_array().map(Vec::len), Some(1));
        assert_eq!(blocked[0]["session"], json!(session_id));
        assert_eq!(blocked[0]["name"], json!("ex"));
        for params in [json!({ "x": 1 }), json!("x")] {
            let refused = call(&socket, json!({ "method": "board", "params": params })).await;
            assert_eq!(refused["ok"], json!(false));
        }
        let empty_params = call(&socket, json!({ "method": "board", "params": {} })).await;
        assert_eq!(empty_params["ok"], json!(true));
        daemon
            .end_pane_session(&session_id)
            .await
            .expect("end pane");
        daemon.stop().await.expect("stop");
    });
}

// it: writes only the sync markers when a refresh brings an unchanged snapshot, and only the changed cells when a value changes

// it: writes none of the control and format characters of a daemon's fields (the row builders turn them into spaces)

// it: shows the control characters of a fetch error as escapes

// it: stops the board when the write of a frame fails: the screen is left, nothing more is drawn or decided

fn thread_of(id: &str, slug: &str, state: &str, over: Value) -> Value {
    with(
        &working(),
        with(&json!({ "id": id, "slug": slug, "state": state }), over),
    )
}

fn ticket_tag(identifier: &str, title: &str) -> Value {
    json!({ "identifier": identifier, "title": title })
}

fn pane_of(session: &str, name: &str, state: &str) -> Value {
    json!({
        "session": session, "name": name, "agent": null, "harness": "claude",
        "cwd": "/w", "state": state,
    })
}

fn family() -> Value {
    let tag = ticket_tag("ENG-1790", "Restrict old agent tokens");
    let asked = open_question(
        "Q1",
        json!({ "thread": "ask" }),
        "Should this also cover older tokens?",
        json!([]),
    );
    let kept = thread_of(
        "kept",
        "pr-10115-conflicts",
        "resolved",
        json!({ "resolution": "owner", "kept": "worktree kept: unpushed commits" }),
    );
    let merged = thread_of(
        "merged",
        "pr-10098",
        "resolved",
        json!({
            "resolution": "merged",
            "ticket": ticket_tag("ENG-1608", "Improve search results"),
            "pr": { "number": 10098, "state": "MERGED", "waiting": null },
        }),
    );
    let ticket = json!({
        "id": "i-2", "identifier": "ENG-1791", "title": "Reduce sidebar flicker",
        "project": "p1", "state": "queued", "thread": null, "question": null,
    });
    let threads = json!([
        thread_of(
            "ask",
            "ask-slug",
            "working",
            json!({ "ticket": ticket_tag("ENG-1789", "Restrict OAuth tokens") })
        ),
        thread_of("c2", "coord", "working", json!({ "ticket": tag })),
        thread_of(
            "w1",
            "w1-slug",
            "working",
            json!({ "parent": "c2", "session": "s-w1", "ticket": tag })
        ),
        thread_of(
            "w2",
            "w2-slug",
            "working",
            json!({ "parent": "c2", "session": "s-w2", "ticket": tag })
        ),
        thread_of("login", "login", "working", json!({ "session": "s-login" })),
        thread_of(
            "chk",
            "pr-10134",
            "working",
            json!({ "pr": { "number": 10134, "state": "OPEN", "waiting": "checks running" } })
        ),
        thread_of(
            "rev",
            "review-pr-10125",
            "working",
            json!({ "pr": { "number": 10125, "state": "OPEN", "waiting": "awaiting review" } })
        ),
    ]);
    empty_with(json!({
        "needsYou": with(&empty()["needsYou"], json!({
            "questions": { "items": [asked], "more": 0 },
            "kept": { "items": [kept], "more": 0 },
        })),
        "decided": [
            { "at": iso(now() - MINUTE), "by": "interlocutor", "what": "Pick a scope", "answer": "go" },
            { "at": iso(now() - 2 * MINUTE), "by": "interlocutor", "what": "Rebase?", "answer": "yes" },
        ],
        "tickets": { "items": [ticket], "more": 0 },
        "recent": { "items": [merged], "more": 0 },
        "panes": [
            pane_of("s-w1", "w1", "working"),
            pane_of("s-w2", "w2", "working"),
            pane_of("s-login", "login", "working"),
            pane_of("s-free", "scratch", "idle"),
        ],
        "threads": { "items": threads, "more": 0 },
        "agents": [{ "name": "triage", "project": null, "lastTick": null, "lastError": null, "openAsks": 0 }],
        "prReviews": [],
    }))
}

fn listing(value: &Value, width: i64) -> Vec<String> {
    render_board(&snap(value), width, None).expect("render")
}

fn section(lines: &[String], title: &str) -> Vec<String> {
    let start = lines
        .iter()
        .position(|line| line == title || line.starts_with(&format!("{title}  ")))
        .unwrap_or_else(|| panic!("no section {title} in {lines:#?}"));
    lines[start + 1..]
        .iter()
        .take_while(|line| !line.is_empty())
        .cloned()
        .collect()
}

fn headings(lines: &[String]) -> Vec<String> {
    lines
        .iter()
        .filter(|line| !line.is_empty() && !line.starts_with(' '))
        .map(|line| line.split("  ").next().unwrap_or("").to_string())
        .collect()
}

fn real_now() -> i64 {
    i64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_millis(),
    )
    .expect("fits")
}

fn new_thread(id: &str, slug: &str, parent: Option<&str>) -> NewThread {
    NewThread {
        id: id.into(),
        project: "p1".into(),
        slug: slug.into(),
        repo: None,
        dir: format!("/p/threads/{id}"),
        task: "Do it.".into(),
        created_by: "owner".into(),
        kind: None,
        parent: parent.map(str::to_string),
        model: None,
        effort: None,
        harness: None,
        profile: None,
        done_when: None,
    }
}

fn new_ticket(id: &str, identifier: &str, title: &str, state: TicketState, at: &str) -> NewTicket {
    NewTicket {
        id: id.into(),
        identifier: identifier.into(),
        team: "ENG".into(),
        team_id: "team-1".into(),
        project: "p1".into(),
        title: title.into(),
        url: format!("https://linear.app/t/issue/{identifier}"),
        state,
        seen_updated_at: at.into(),
        note: None,
        created_at: at.into(),
    }
}

fn live_board(storage: &Rc<Storage>) -> Value {
    let spec = spec_of(&fleet_dir());
    let board = deps(storage, spec, pane_fn(Box::new(|_| Ok(PaneStatus::Gone))));
    snapshot_of(&board)
}

/// A thread as a client of `topo --json` or of Desktop reads it.
fn member_json<'a>(board: &'a Value, id: &str) -> &'a Value {
    let list = |value: &'a Value| value.as_array().into_iter().flatten();
    list(&board["stages"])
        .flat_map(|stage| list(&stage["topics"]))
        .flat_map(|topic| list(&topic["members"]))
        .find(|member| member["id"] == id)
        .unwrap_or_else(|| panic!("member {id} missing"))
}

fn thread_json<'a>(snapshot: &'a Value, id: &str) -> &'a Value {
    snapshot["threads"]["items"]
        .as_array()
        .and_then(|items| items.iter().find(|thread| thread["id"] == id))
        .unwrap_or_else(|| panic!("thread {id} missing"))
}

fn ids_of(list: &Value) -> Vec<String> {
    let mut ids: Vec<String> = list["items"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item["id"].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    ids.sort();
    ids
}

#[test]
fn tags_a_coordinator_and_its_workers_with_their_ticket() {
    let Seeded { storage, _dir, .. } = seeded();
    for thread in [
        new_thread("coord", "restrict-tokens", None),
        new_thread("worker", "restrict-tokens-api", Some("coord")),
        new_thread("plain", "login", None),
    ] {
        storage.record_thread(&thread).expect("thread");
    }
    let at = iso(real_now());
    storage
        .record_ticket(&new_ticket(
            "i-1",
            "ENG-1789",
            "Restrict OAuth tokens",
            TicketState::Started,
            &at,
        ))
        .expect("ticket");
    storage
        .set_ticket(
            "i-1",
            &TicketPatch {
                thread: Some(Some("coord".into())),
                ..TicketPatch::default()
            },
            &at,
        )
        .expect("link");
    let snapshot = live_board(&storage);
    let tag = json!({ "identifier": "ENG-1789", "title": "Restrict OAuth tokens", "url": "https://linear.app/t/issue/ENG-1789" });
    assert_eq!(thread_json(&snapshot, "coord")["ticket"], tag);
    assert_eq!(thread_json(&snapshot, "worker")["ticket"], tag);
    assert!(thread_json(&snapshot, "plain").get("ticket").is_none());
    let view = fleet::daemon::asks::thread_view(
        &storage,
        &storage.thread("worker").expect("read").expect("worker"),
    )
    .expect("view");
    assert_eq!(view["ticket"], tag);
}

#[test]
fn shows_an_orphan_worker_as_a_top_level_topic_and_keeps_an_open_coordinators_worker_grouped() {
    let Seeded { storage, _dir, .. } = seeded();
    for (id, parent) in [
        ("co", None),
        ("ow", Some("co")),
        ("cx", None),
        ("wx", Some("cx")),
    ] {
        storage
            .record_thread(&new_thread(id, id, parent))
            .expect("thread");
    }
    storage
        .set_thread_state("co", ThreadState::Resolved, &ThreadFields::default())
        .expect("resolve");
    let snapshot = live_board(&storage);
    assert_eq!(thread_json(&snapshot, "ow")["parent"], Value::Null);
    assert_eq!(thread_json(&snapshot, "wx")["parent"], "cx");
    let topics = fleet::board::topic::topics(&snap(&snapshot));
    let ids: Vec<&str> = topics.list.iter().map(|topic| topic.id.as_str()).collect();
    assert!(ids.contains(&"ow"), "{ids:?}");
    assert!(!ids.contains(&"co"), "{ids:?}");
    assert!(ids.contains(&"cx"), "{ids:?}");
    let grouped = topics
        .list
        .iter()
        .find(|topic| topic.id == "cx")
        .expect("cx");
    assert_eq!(grouped.members.len(), 2);
}

#[test]
fn lists_the_open_and_recently_closed_tickets_and_the_threads_resolved_in_the_last_day() {
    let Seeded { storage, _dir, .. } = seeded();
    let moment = real_now();
    let created = iso(moment - 72 * 60 * MINUTE);
    let states = [
        ("open", "ENG-1", TicketState::Queued, 50),
        ("asking", "ENG-2", TicketState::Asking, 50),
        ("fresh", "ENG-3", TicketState::Done, 2),
        ("stale", "ENG-4", TicketState::Done, 30),
        ("freshfail", "ENG-5", TicketState::Failed, 3),
    ];
    for (id, identifier, state, hours) in states {
        storage
            .record_ticket(&new_ticket(
                id,
                identifier,
                &format!("Title {identifier}"),
                TicketState::Waiting,
                &created,
            ))
            .expect("ticket");
        storage
            .set_ticket(
                id,
                &TicketPatch {
                    state: Some(state),
                    thread: (id == "open").then(|| Some("coord".to_string())),
                    question: (id == "asking").then(|| Some("QA".to_string())),
                    ..TicketPatch::default()
                },
                &iso(moment - hours * 60 * MINUTE),
            )
            .expect("patch");
    }
    for thread in [
        new_thread("coord", "restrict-tokens", None),
        new_thread("w1", "api", Some("coord")),
        new_thread("w2", "ui", Some("coord")),
        new_thread("other", "login", None),
        new_thread("old", "ancient", None),
    ] {
        storage.record_thread(&thread).expect("thread");
    }
    let merged = Resolved {
        resolution: ThreadResolution::Merged,
        head: None,
        kept: None,
    };
    for id in ["coord", "w1", "w2", "other", "old"] {
        storage
            .set_thread_state(id, ThreadState::Working, &ThreadFields::default())
            .expect("state");
    }
    storage.resolve_thread("w1", &merged).expect("resolve");
    storage.resolve_thread("old", &merged).expect("resolve");
    let spec = spec_of(&fleet_dir());
    let mut board = deps(&storage, spec, pane_fn(Box::new(|_| Ok(PaneStatus::Gone))));
    board.now = Some(Rc::new(real_now));
    let snapshot = snapshot_of(&board);
    let tickets = snapshot["tickets"]["items"].as_array().expect("tickets");
    let found: Vec<&str> = tickets
        .iter()
        .filter_map(|ticket| ticket["id"].as_str())
        .collect();
    assert_eq!(found, ["open", "asking", "freshfail", "fresh"]);
    assert_eq!(
        tickets[0],
        json!({
            "id": "open", "identifier": "ENG-1", "title": "Title ENG-1", "project": "p1", "url":"https://linear.app/t/issue/ENG-1",
            "state": "queued", "thread": "coord", "question": null,
        })
    );
    assert_eq!(tickets[1]["question"], "QA");
    assert_eq!(tickets[1]["state"], "asking");
    assert_eq!(tickets[2]["state"], "failed");
    assert_eq!(tickets[3]["state"], "done");
    assert_eq!(snapshot["tickets"]["more"], 0);
    assert_eq!(ids_of(&snapshot["recent"]), ["coord", "old", "w1", "w2"]);
    assert_eq!(snapshot["recent"]["more"], 0);
    let later = Rc::new(|| real_now() + 25 * 60 * MINUTE);
    board.now = Some(later);
    let tomorrow = snapshot_of(&board);
    assert_eq!(ids_of(&tomorrow["recent"]), Vec::<String>::new());
    assert!(
        tomorrow["tickets"]["items"]
            .as_array()
            .is_some_and(|items| {
                items
                    .iter()
                    .all(|ticket| matches!(ticket["id"].as_str(), Some("open" | "asking")))
            })
    );
}

#[test]
fn a_worker_board_follows_each_commit_and_drops_what_the_clock_passed() {
    run(async {
        let seeded = seeded();
        let storage = &seeded.storage;
        let moment = real_now();
        let done_at = |id: &str, identifier: &str, hours: i64| {
            let at = iso(moment - hours * 60 * MINUTE);
            storage
                .record_ticket(&new_ticket(id, identifier, id, TicketState::Done, &at))
                .expect("ticket");
        };
        done_at("early", "ENG-1", 20);
        storage
            .record_thread(&new_thread("over", "over", None))
            .expect("thread");
        storage
            .set_thread_state("over", ThreadState::Working, &ThreadFields::default())
            .expect("state");
        let merged = Resolved {
            resolution: ThreadResolution::Merged,
            head: None,
            kept: None,
        };
        storage.resolve_thread("over", &merged).expect("resolve");
        let mut board = deps(
            storage,
            spec_of(&fleet_dir()),
            pane_fn(Box::new(|_| Ok(PaneStatus::Gone))),
        );
        let clock = Rc::new(std::cell::Cell::new(moment));
        let read = Rc::clone(&clock);
        board.now = Some(Rc::new(move || read.get()));
        board.worker = Some(fleet::daemon::board::BoardWorker::new(
            seeded._dir.path().join("fleet.sqlite"),
            seeded._dir.path().join("trust.json"),
            false,
        ));
        let shown = async || {
            let view = board_snapshot(&board).await.expect("worker board");
            (ids_of(&view["tickets"]), ids_of(&view["recent"]))
        };
        let over = || vec!["over".to_string()];
        assert_eq!(shown().await, (vec!["early".into()], over()));
        assert_eq!(shown().await, (vec!["early".into()], over()));
        done_at("late", "ENG-2", 1);
        assert_eq!(shown().await.0.len(), 2);
        clock.set(moment + 5 * 60 * MINUTE);
        assert_eq!(shown().await, (vec!["late".into()], over()));
        clock.set(moment + 25 * 60 * MINUTE);
        assert_eq!(shown().await, (vec![], vec![]));
        clock.set(moment);
        assert_eq!(shown().await.0.len(), 2);
    });
}

#[test]
fn shows_a_pending_proposal_in_needs_you_once_the_decider_left_it() {
    let Seeded { storage, _dir, .. } = seeded();
    storage.record_proposal(&proposal("P1")).expect("record");
    let mut unknown = proposal("U1");
    unknown.status = Status::Unknown;
    storage.record_proposal(&unknown).expect("record");
    let spec = spec_of(&fleet_dir());
    let mut board = deps(&storage, spec, pane_fn(Box::new(|_| Ok(PaneStatus::Gone))));
    board.now = Some(Rc::new(now));
    let hidden = snapshot_of(&board);
    assert_eq!(
        hidden["needsYou"]["proposals"],
        json!({ "items": [], "more": 0 })
    );
    assert_eq!(
        hidden["needsYou"]["unknown"],
        json!({ "items": [], "more": 0 })
    );
    assert_eq!(render_line(&snap(&hidden)), "fleet");
    storage
        .mark_decider(&[], &["P1".to_string(), "U1".to_string()], &[], &iso(now()))
        .expect("mark");
    let shown = snapshot_of(&board);
    assert_eq!(ids_of(&shown["needsYou"]["proposals"]), ["P1"]);
    assert_eq!(ids_of(&shown["needsYou"]["unknown"]), ["U1"]);
    assert_eq!(render_line(&snap(&shown)), "fleet · 2 need you");
    let lines = listing(&shown, 80);
    assert_eq!(
        section(&lines, "Needs you"),
        [
            // The seeded running one-shot ("alpha · run") is a row too and widens the column.
            "  ! fake.post    Check outcome",
            "  ? fake.post    Approve proposal"
        ]
    );
}

#[test]
fn reduces_a_coordinator_and_its_workers_to_one_row_named_by_the_ticket() {
    let board = family();
    let lines = listing(&board, 164);
    let rows: Vec<&String> = lines
        .iter()
        .filter(|line| line.contains("ENG-1790"))
        .collect();
    assert_eq!(rows.len(), 1);
    assert!(
        lines
            .iter()
            .all(|line| !line.contains("w1-slug") && !line.contains("coord"))
    );
    assert_eq!(
        section(&lines, "In progress"),
        [
            "  ● ENG-1790 Restrict old agent tokens  2 threads · Working",
            "  ● login                               Working",
        ]
    );
    let mut linked = family();
    linked["threads"]["items"] = json!([
        thread_of("c9", "slug-c9", "working", json!({})),
        thread_of("w9", "slug-w9", "working", json!({ "parent": "c9" })),
    ]);
    linked["tickets"]["items"] = json!([{
        "id": "i-9", "identifier": "ENG-9", "title": "Linked by the feed", "project": "p1",
        "state": "started", "thread": "c9", "question": null,
    }]);
    let lines = listing(&linked, 80);
    let rows = section(&lines, "In progress");
    assert_eq!(rows.len(), 1);
    assert!(rows[0].starts_with("  ● ENG-9 Linked by the feed"));
    assert!(lines.iter().all(|line| !line.contains("Triage")));
}

#[test]
fn names_a_ticket_without_a_thread_by_its_state() {
    let cases = [
        ("waiting", "Triage", "Waiting for triage"),
        ("triaging", "Triage", "Triaging"),
        ("shadowed", "Triage", "Preview only"),
        ("trust", "Triage", "Waits for folder trust"),
        ("asking", "Triage", "le chief décide"),
        ("starting", "In progress", "Starting"),
        ("started", "In progress", "Working"),
        ("done", "Done (24 h)", "Done"),
        ("failed", "Failed / stopped", "Failed"),
        ("skipped", "Done (24 h)", "Skipped"),
        ("stopped", "Done (24 h)", "Stopped"),
    ];
    for (state, title, fact) in cases {
        let board = empty_with(json!({ "tickets": { "items": [{
            "id": "i-1", "identifier": "ENG-5", "title": "A ticket", "project": "p1",
            "state": state, "thread": null, "question": null,
        }], "more": 0 } }));
        let lines = listing(&board, 80);
        let rows = section(&lines, title);
        assert_eq!(rows.len(), 1, "{state}");
        assert!(rows[0].starts_with("  "), "{state}");
        assert!(rows[0].contains("ENG-5 A ticket"), "{state}: {}", rows[0]);
        assert!(rows[0].ends_with(fact), "{state}: {}", rows[0]);
    }
}

#[test]
fn lists_a_kept_worktree_under_failed_in_plain_words_and_never_in_needs_you() {
    let board = family();
    let lines = listing(&board, 80);
    assert_eq!(
        section(&lines, "Failed / stopped"),
        ["  ! pr-10115-conflicts                  Saved work: unpushed commits"]
    );
    assert!(
        section(&lines, "Needs you")
            .iter()
            .all(|line| !line.contains("pr-10115") && !line.contains("kept"))
    );
    assert!(lines.iter().all(|line| !line.contains("worktree kept")));
    let alone = empty_with(needs_with(json!({
        "kept": { "items": [thread_of("kept", "pr-1", "resolved", json!({
            "resolution": "owner", "kept": "worktree kept: dirty tree",
        }))], "more": 0 },
    })));
    let lines = listing(&alone, 80);
    assert!(lines[0].starts_with("fleet · 12:00 · 1 work item  "));
    assert!(lines[0].ends_with("  daemon 48 MB"));
    assert!(!lines[0].contains("need you"));
    assert_eq!(section(&lines, "Needs you"), ["  Nothing needs you."]);
    assert_eq!(
        section(&lines, "Failed / stopped"),
        ["  ! pr-1  Saved work: dirty tree"]
    );
    assert_eq!(render_line(&snap(&alone)), "fleet");
}

#[test]
fn turns_the_state_of_a_thread_into_a_stage_and_a_plain_fact() {
    let pr = |waiting: Option<&str>, state: &str| json!({ "pr": { "number": 7, "state": state, "waiting": waiting } });
    let cases: Vec<(Value, bool, &str, &str, &str)> = vec![
        (
            with(&pr(Some("draft"), "OPEN"), json!({})),
            false,
            "In progress",
            "●",
            "Draft PR #7",
        ),
        (
            pr(Some("checks failed"), "OPEN"),
            false,
            "Checks",
            "○",
            "#7 · Checks failed",
        ),
        (
            pr(Some("changes requested"), "OPEN"),
            false,
            "In review",
            "○",
            "#7 · Changes requested",
        ),
        (
            pr(Some("approved, waiting for a merge"), "OPEN"),
            false,
            "In review",
            "○",
            "#7 · Ready to merge",
        ),
        (
            pr(None, "MERGED"),
            false,
            "In progress",
            "●",
            "Finishing after merge",
        ),
        (
            pr(None, "CLOSED"),
            false,
            "In progress",
            "●",
            "Finishing after close",
        ),
        (
            pr(None, "OPEN"),
            false,
            "In progress",
            "●",
            "#7 · Status unavailable",
        ),
        (
            json!({ "state": "failed", "error": "boom" }),
            false,
            "Failed / stopped",
            "!",
            "Failed: boom",
        ),
        (
            json!({ "state": "failed" }),
            false,
            "Failed / stopped",
            "!",
            "Failed",
        ),
        (
            json!({ "state": "sleeping" }),
            false,
            "In progress",
            "●",
            "Sleeping",
        ),
        (
            json!({ "state": "starting" }),
            false,
            "In progress",
            "●",
            "Starting",
        ),
        (
            json!({ "state": "blocked" }),
            false,
            "In progress",
            "●",
            "le chief décide",
        ),
        (
            json!({ "state": "blocked", "pr": { "number": 7, "state": "OPEN", "waiting": "checks running" } }),
            false,
            "Checks",
            "○",
            "le chief décide",
        ),
        (
            json!({ "state": "resolved", "resolution": "merged", "pr": { "number": 7, "state": "MERGED", "waiting": null } }),
            true,
            "Done (24 h)",
            "+",
            "#7 · Merged",
        ),
        (
            json!({ "state": "resolved", "resolution": "done", "kind": "discussion" }),
            true,
            "Done (24 h)",
            "+",
            "Report complete",
        ),
        (
            json!({ "state": "resolved", "resolution": "done" }),
            true,
            "Done (24 h)",
            "+",
            "Finished",
        ),
        (
            json!({ "state": "resolved", "resolution": "closed", "pr": { "number": 7, "state": "CLOSED", "waiting": null } }),
            true,
            "Done (24 h)",
            "+",
            "#7 · PR closed",
        ),
        (
            json!({ "state": "resolved", "resolution": "owner" }),
            true,
            "Done (24 h)",
            "+",
            "Stopped",
        ),
    ];
    for (over, recent, title, mark, fact) in cases {
        let thread = thread_of("x1", "x", "working", over);
        let list = json!({ "items": [thread], "more": 0 });
        let board = if recent {
            empty_with(json!({ "recent": list }))
        } else {
            empty_with(json!({ "threads": list }))
        };
        let lines = listing(&board, 80);
        assert_eq!(
            section(&lines, title),
            [format!("  {mark} x  {fact}")],
            "{fact}"
        );
    }
}

#[test]
fn lists_a_topic_that_ended_normally_under_done_and_a_failure_first() {
    let stopped = thread_of("co", "audit", "resolved", json!({ "resolution": "owner" }));
    let merged = thread_of(
        "w1",
        "fix",
        "resolved",
        json!({ "parent": "co", "resolution": "merged", "pr": { "number": 7, "state": "MERGED", "waiting": null } }),
    );
    let failed = thread_of("w2", "other", "failed", json!({ "parent": "co" }));
    let ended =
        empty_with(json!({ "recent": { "items": [stopped.clone(), merged.clone()], "more": 0 } }));
    let lines = listing(&ended, 80);
    assert_eq!(section(&lines, "Done (24 h)"), ["  + audit  2 threads"]);
    assert!(
        !lines
            .iter()
            .any(|line| line.starts_with("Failed / stopped"))
    );
    let failing = empty_with(json!({
        "recent": { "items": [stopped, merged], "more": 0 },
        "threads": { "items": [failed], "more": 0 },
    }));
    let lines = listing(&failing, 80);
    assert_eq!(section(&lines, "Failed / stopped"), ["  ! audit  Failed"]);
}

#[test]
fn keeps_a_thread_blocked_on_a_question_in_its_stage_unless_the_question_is_escalated() {
    let asked = open_question("Q1", json!({ "thread": "t1" }), "Which scope?", json!([]));
    let thread = thread_of("t1", "login", "blocked", json!({}));
    let quiet = empty_with(json!({ "threads": { "items": [thread.clone()], "more": 0 } }));
    let lines = listing(&quiet, 80);
    assert_eq!(
        section(&lines, "In progress"),
        ["  ● login  le chief décide"]
    );
    assert_eq!(section(&lines, "Needs you"), ["  Nothing needs you."]);
    let escalated = with(
        &quiet,
        needs_with(json!({ "questions": { "items": [asked], "more": 0 } })),
    );
    let lines = listing(&escalated, 80);
    let rows = section(&lines, "Needs you");
    assert_eq!(rows.len(), 1);
    assert!(rows[0].starts_with("  ? login"));
    assert!(rows[0].contains("Answer question"));
    assert!(lines.iter().all(|line| !line.starts_with("In progress")));
}

// it: tells a client which thread asks the owner: the fact of a blocked thread names the chief in every case
#[test]
fn the_base_of_a_thread_says_when_one_of_its_questions_waits_for_the_owner() {
    let asked = |id: &str| open_question(id, json!({ "thread": "t1" }), "Which scope?", json!([]));
    let mut value = empty_with(needs_with(json!({
        "questions": { "items": [asked("Q1"), asked("Q2")], "more": 0 },
    })));
    // The question of the second one waits for its coordinator.
    let worker = json!({
        "parent": "t1",
        "nextActor": { "actor": "coordinator", "label": "Coordinator t1", "reason": "Open question", "at": null },
    });
    value["threads"]["items"] = json!([
        thread_of("t1", "login", "blocked", json!({})),
        thread_of("t2", "logout", "blocked", worker),
    ]);
    let board = board_json(&snap(&value), None).expect("json");
    let members = &board["stages"][0]["topics"][0]["members"];
    let said = |index: usize| ["id", "fact", "base"].map(|key| members[index][key].clone());
    assert_eq!(said(0), ["t1", "le chief décide", "Answer question"]);
    assert_eq!(said(1), ["t2", "le chief décide", "le chief décide"]);
}

// it: (no TS counterpart) the page of questions stops at 100, and a thread asks the owner whatever the rank of its question
#[test]
fn a_thread_whose_question_is_beyond_the_page_still_asks_the_owner() {
    let Seeded { storage, _dir, .. } = seeded();
    storage
        .record_thread(&new_thread("last", "last", None))
        .unwrap();
    storage
        .set_thread_state("last", ThreadState::Blocked, &ThreadFields::default())
        .unwrap();
    for rank in 0..=100 {
        let id = format!("Q{rank:03}");
        let from = match rank {
            100 => QuestionFrom::Thread("last".into()),
            _ => QuestionFrom::Agent("alpha".into()),
        };
        storage
            .record_question(&NewQuestion {
                id: id.clone(),
                from,
                project: None,
                chain: id.clone(),
                digest: id.clone(),
                session_id: None,
                text: "Which scope?".into(),
                options: vec![],
                created_at: iso(now() + rank),
            })
            .unwrap();
        storage
            .escalate_question(&id, "Which scope?", None, &iso(now() + rank))
            .unwrap();
    }
    let raw = live_board(&storage);
    let page = &raw["needsYou"]["questions"];
    assert_eq!(
        (page["items"].as_array().map(Vec::len), &page["more"]),
        (Some(100), &json!(1))
    );
    assert!(!page["items"].to_string().contains("Q100"));
    let board = board_json(&snap(&raw), None).expect("json");
    let member = member_json(&board, "last");
    assert_eq!(
        (&member["fact"], &member["base"]),
        (&json!("le chief décide"), &json!("Answer question"))
    );
}

#[test]
fn puts_a_topic_whose_pane_waits_on_a_dialog_in_needs_you() {
    let blocked = json!({ "items": [{ "session": "p1", "name": "login", "agent": null, "since": iso(now() - 5 * MINUTE) }], "more": 0 });
    let starting = empty_with(json!({
        "threads": { "items": [thread_of("t1", "login", "starting", json!({ "session": "p1" }))], "more": 0 },
        "panes": [pane_of("p1", "login", "blocked")],
        "needsYou": with(&empty()["needsYou"], json!({ "blocked": blocked })),
    }));
    let lines = listing(&starting, 80);
    let rows = section(&lines, "Needs you");
    assert_eq!(rows.len(), 1, "{rows:#?}");
    assert!(rows[0].contains("login"), "{rows:#?}");
    assert!(rows[0].contains("Pane blocked"), "{rows:#?}");
    assert!(rows[0].ends_with("5m"), "{rows:#?}");
    assert!(lines.iter().all(|line| !line.starts_with("In progress")));
}

#[test]
fn cuts_a_name_to_its_column_with_an_ellipsis() {
    let long = "x".repeat(60);
    let board = empty_with(json!({
        "threads": { "items": [thread_of("t1", &long, "working", json!({}))], "more": 0 },
    }));
    let lines = listing(&board, 80);
    let rows = section(&lines, "In progress");
    assert_eq!(rows.len(), 1);
    assert!(rows[0].starts_with("  ● xxxxxxxx"), "{}", rows[0]);
    assert!(rows[0].ends_with("x…  No agent running"), "{}", rows[0]);
    assert!(fleet::board::style::width(&rows[0]) <= 80);
    let pane_board = empty_with(json!({
        "panes": [idle_pane("s1", &"n".repeat(50)), idle_pane("s2", "ex")],
    }));
    let lines = listing(&pane_board, 120);
    let rows = section(&lines, "Other panes");
    assert_eq!(
        rows[0],
        format!("  ○ {}…  idle  claude  /w", "n".repeat(29))
    );
    assert_eq!(
        rows[1],
        format!("  ○ ex{}  idle  claude  /w", " ".repeat(28))
    );
}

fn toned(board: &Value, width: i64, cursor: Option<usize>) -> Vec<Vec<Part>> {
    let options = ScreenOptions {
        width,
        cursor,
        ..ScreenOptions::default()
    };
    board_screen(&snap(board), &options).expect("screen").rows
}

fn tone_of_text(rows: &[Vec<Part>], text: &str) -> Option<Tone> {
    rows.iter().flatten().find_map(|part| match part {
        Part::Tone(tone, body) if body.contains(text) => Some(*tone),
        _ => None,
    })
}

#[test]
fn colors_the_section_holding_the_cursor_and_each_state() {
    let board = family();
    let none = toned(&board, 100, None);
    assert_eq!(tone_of_text(&none, "Needs you"), Some(Tone::Bold));
    assert_eq!(tone_of_text(&none, "In progress"), Some(Tone::Bold));
    assert_eq!(tone_of_text(&none, "▸"), None);
    let inside = toned(&board, 100, Some(3));
    assert_eq!(tone_of_text(&inside, "▸ In progress"), Some(Tone::Title));
    assert_eq!(tone_of_text(&inside, "Needs you"), Some(Tone::Bold));
    assert_eq!(tone_of_text(&inside, "▸ Needs you"), None);
    let marks = [
        ("?", Tone::Red),
        ("○", Tone::Dim),
        ("●", Tone::Yellow),
        ("+", Tone::Green),
        ("!", Tone::Red),
    ];
    for (glyph, color) in marks {
        assert_eq!(tone_of_text(&none, glyph), Some(color), "{glyph}");
    }
    assert_eq!(tone_of_text(&none, "Answer question"), Some(Tone::Yellow));
    assert_eq!(tone_of_text(&none, "Saved work"), Some(Tone::Red));
    assert_eq!(tone_of_text(&none, "Queued"), Some(Tone::Dim));
    assert_eq!(
        tone_of_text(&none, "#10134 · Checks running"),
        Some(Tone::Dim)
    );
    let checks = none
        .iter()
        .find(|row| plain(row).contains("pr-10134"))
        .expect("row");
    assert_eq!(checks[1], Part::Tone(Tone::Cyan, "○".to_string()));
    let selected = toned(&board, 100, Some(3));
    let row = selected
        .iter()
        .find(|row| plain(row).starts_with("> ● ENG-1790"))
        .expect("selected");
    assert!(
        row.iter()
            .all(|part| !matches!(part, Part::Tone(Tone::Dim, _)))
    );
    assert_eq!(row[1], Part::Tone(Tone::Yellow, "●".to_string()));
    assert!(
        row.iter()
            .any(|part| matches!(part, Part::Tone(Tone::Bold, _)))
    );
    let alert = empty_with(needs_with(
        json!({ "unknown": { "items": [queued_default("U1")], "more": 0 } }),
    ));
    assert_eq!(
        tone_of_text(&toned(&alert, 80, None), "!"),
        Some(Tone::Alert)
    );
}

#[test]
fn draws_each_pane_state_in_herdrs_colors() {
    let states = [
        ("working", "●", Tone::Yellow),
        ("blocked", "●", Tone::Red),
        ("done", "●", Tone::Cyan),
        ("idle", "○", Tone::Green),
        ("unreadable", "·", Tone::Red),
        ("gone", "·", Tone::Dim),
    ];
    for (state, glyph, color) in states {
        let board = empty_with(json!({ "panes": [pane_of("s1", "ex", state)] }));
        let rows = toned(&board, 80, None);
        let row = rows
            .iter()
            .find(|row| {
                plain(row).starts_with("  ") && plain(row).contains(&format!("ex  {state}"))
            })
            .unwrap_or_else(|| panic!("{state}: {rows:?}"));
        assert!(
            row.contains(&Part::Tone(color, glyph.to_string())),
            "{state}: {row:?}"
        );
    }
    let pending = with(&pane_of("s1", "ex", "idle"), json!({ "pending": "answer" }));
    let lines = listing(&empty_with(json!({ "panes": [pending] })), 120);
    assert_eq!(
        section(&lines, "Other panes"),
        ["  ○ ex  idle  claude  /w  ↻ pending (answer)"]
    );
}

#[test]
fn renders_the_agents_with_their_last_tick_and_error() {
    let tick = |outcome: Value| {
        json!({
            "id": "k", "trigger": "brief", "slot": "s", "admittedAt": iso(now() - 3 * MINUTE),
            "outcome": outcome, "endedAt": null,
        })
    };
    let agent = |name: &str, last: Value, error: Value, asks: i64| {
        json!({
            "name": name, "project": null, "lastTick": last, "lastError": error, "openAsks": asks,
        })
    };
    let mut agents = vec![
        agent("fresh", Value::Null, Value::Null, 0),
        agent("ok", tick(json!("ok")), Value::Null, 1),
        agent("busy", tick(Value::Null), Value::Null, 2),
        agent(
            "bad",
            tick(json!("error")),
            json!({
                "id": "e", "trigger": "brief", "admittedAt": iso(now() - 30 * MINUTE),
                "outcome": "error", "exitCode": 3, "endedAt": null,
            }),
            0,
        ),
    ];
    let run = |kind: &str, minutes: i64, outcome: Value| json!({ "kind": kind, "at": iso(now() - minutes * MINUTE), "outcome": outcome });
    let mut asked = agent("asked", Value::Null, Value::Null, 0);
    asked["lastRun"] = run("one-shot", 7, json!("ok"));
    let mut asking = agent("asking", tick(json!("ok")), Value::Null, 0);
    asking["lastRun"] = run("one-shot", 1, Value::Null);
    let mut ticked = agent("ticked", tick(json!("ok")), Value::Null, 0);
    ticked["lastRun"] = run("tick", 3, json!("error"));
    agents.extend([asked, asking, ticked]);
    let board = empty_with(json!({ "agents": agents }));
    let lines = listing(&board, 120);
    assert_eq!(
        section(&lines, "Agents"),
        [
            "  · fresh · never ran",
            "  ○ ok · ran 3m ago · ok · 1 open ask",
            "  ● busy · ran 3m ago · running · 2 open asks",
            "  ● bad · ran 3m ago · error · error 30m ago: error (exit 3)",
            "  ○ asked · ran 7m ago · ok · one-shot",
            "  ● asking · ran 1m ago · running · one-shot",
            "  ● ticked · ran 3m ago · error",
        ]
    );
    let rows = toned(&board, 120, None);
    for (name, glyph, color) in [
        ("ok", "○", Tone::Green),
        ("busy", "●", Tone::Yellow),
        ("bad", "●", Tone::Red),
        ("fresh", "·", Tone::Dim),
        ("asked", "○", Tone::Green),
        ("asking", "●", Tone::Yellow),
        ("ticked", "●", Tone::Red),
    ] {
        let row = rows
            .iter()
            .find(|row| plain(row).starts_with(&format!("  {glyph} {name} ·")))
            .unwrap_or_else(|| panic!("{name}"));
        assert!(
            row.contains(&Part::Tone(color, glyph.to_string())),
            "{name}"
        );
    }
}

#[test]
fn renders_the_brief_last() {
    let brief = json!({
        "id": "b1",
        "since": "2026-10-12T06:30:00.000Z",
        "until": "2026-10-17T10:00:00.000Z",
        "createdAt": "2026-10-17T10:00:00.000Z",
        "synthesis": ["One\tthing.", "Two.", "Three."],
        "note": null,
        "changes": ["alpha: 2 ticks (1 ok, 1 error)", "beta: answered — Ship\u{7}? → yes"],
    });
    let lines = listing(&empty_with(json!({ "brief": brief })), 80);
    assert_eq!(
        lines[4..],
        [
            "",
            "Brief",
            "  away 123 h, since 12 Oct, 08:30",
            "  One thing.",
            "  Two.",
            "  Three.",
            "  · alpha: 2 ticks (1 ok, 1 error)",
            "  · beta: answered — Ship ? → yes",
        ]
    );
    let note = with(
        &brief,
        json!({ "synthesis": null, "note": "synthesis pending" }),
    );
    let lines = listing(&empty_with(json!({ "brief": note })), 80);
    assert_eq!(
        lines[6..8],
        ["  away 123 h, since 12 Oct, 08:30", "  synthesis pending"]
    );
    let bare = with(&brief, json!({ "synthesis": null, "changes": [] }));
    let lines = listing(&empty_with(json!({ "brief": bare })), 80);
    assert_eq!(
        lines[4..],
        ["", "Brief", "  away 123 h, since 12 Oct, 08:30"]
    );
    assert_eq!(
        render_line(&snap(&empty_with(json!({ "brief": brief })))),
        "fleet"
    );
}

#[test]
fn shows_the_source_of_a_review_row_and_each_watchers_health() {
    let pr = json!({
        "repo": "o/a", "number": 1, "state": "running", "sha": "0123456789abcdef", "mode": null,
        "attempt": null, "exitCode": null, "updatedAt": null, "approvalPending": false,
        "clean": false, "tooBig": null, "report": null, "source": "watcher", "reason": null,
    });
    let watch = json!({
        "dir": "/state", "off": false, "watched": 2, "more": 0,
        "prs": [
            pr,
            with(&pr, json!({ "number": 2, "state": "skipped", "reason": "draft", "sha": null })),
        ],
        "watchers": [
            { "name": "watcher", "health": "stale", "lastTick": 1 },
        ],
    });
    let lines = listing(&empty_with(json!({ "reviews": watch })), 120);
    assert_eq!(
        section(&lines, "Reviews"),
        [
            "  review-watch  2 watched · watcher stale",
            "    o/a#1  running @01234567 · watcher",
            "    o/a#2  skipped draft · watcher",
        ]
    );
    let down = with(
        &watch,
        json!({ "watchers": [
        { "name": "watcher", "health": "ok", "lastTick": 1 },
    ], "prs": [] }),
    );
    let lines = listing(&empty_with(json!({ "reviews": down })), 120);
    assert_eq!(
        section(&lines, "Reviews"),
        ["  review-watch  2 watched · watcher ok"]
    );
}

#[test]
fn ends_the_list_with_the_review_watch_and_the_native_reviews() {
    let pr = json!({
        "repo": "o/a\u{7}", "number": 1, "state": "waiting", "sha": null, "mode": null,
        "attempt": null, "exitCode": null, "updatedAt": null, "approvalPending": false,
        "clean": false, "tooBig": null, "report": null,
    });
    let watch = json!({
        "dir": "/state", "off": true, "watched": 4, "more": 2,
        "prs": [
            with(&pr, json!({
                "number": 2, "state": "failed", "sha": "0123456789abcdef", "mode": "verify",
                "attempt": 3, "exitCode": 2, "approvalPending": true, "clean": true,
                "tooBig": "fedcba98",
            })),
            pr,
        ],
    });
    let lines = listing(&empty_with(json!({ "reviews": watch })), 120);
    assert_eq!(
        section(&lines, "Reviews"),
        [
            "  review-watch  4 watched · off",
            "    o/a#2  failed @01234567 verify attempt 3 exit 2 · approval pending · too big @fedcba98 · clean",
            "    o/a#1  waiting",
            "    +2 more",
        ]
    );
    let quiet = with(&watch, json!({ "off": false, "more": 0, "prs": [] }));
    let lines = listing(&empty_with(json!({ "reviews": quiet })), 80);
    assert_eq!(section(&lines, "Reviews"), ["  review-watch  4 watched"]);
    let broken = json!({ "dir": "/state", "error": "cannot read /state/state.json:\nENOENT" });
    let lines = listing(&empty_with(json!({ "reviews": broken })), 120);
    assert_eq!(
        section(&lines, "Reviews"),
        ["  review-watch  unreadable: cannot read /state/state.json: ENOENT"]
    );
    let row = json!({
        "id": "o/r#3@x", "repo": "o/r", "number": 3,
        "head": "0123456789abcdef0123456789abcdef01234567",
        "url": "https://github.com/o/r/pull/3", "title": "Fix it", "author": "alice",
        "state": "reviewed", "note": null, "attempts": 1, "sessionId": null,
        "report": "/d/o_r-3-01234567.md", "verdict": "approve",
        "seenAt": iso(now()), "startedAt": iso(now()), "endedAt": iso(now()),
    });
    let reviews = json!([
        row,
        with(
            &row,
            json!({
                "number": 4, "state": "skipped", "verdict": null, "note": "bot author\ndependabot[bot]",
            })
        ),
    ]);
    let lines = listing(&empty_with(json!({ "prReviews": reviews })), 120);
    assert_eq!(
        section(&lines, "Reviews"),
        [
            "  fleet  2 recent",
            "    o/r#3  reviewed  @01234567 approve",
            "    o/r#4  skipped  @01234567 · bot author dependabot[bot]",
        ]
    );
    assert_eq!(
        render_line(&snap(&empty_with(json!({ "reviews": watch })))),
        "fleet"
    );
}

fn review_request(id: &str, number: i64, over: Value) -> Value {
    with(
        &json!({
            "id": id, "repo": "o/r", "number": number,
            "head": "0123456789abcdef0123456789abcdef01234567",
            "executor": "watcher", "threadState": null, "intake": "accepted",
            "verifying": false, "verdict": null, "delivery": "pending",
            "createdAt": iso(now()), "completedAt": null,
        }),
        over,
    )
}

fn requests_board() -> Value {
    empty_with(json!({ "reviewRequests": { "items": [
        review_request("a", 7, json!({})),
        review_request("b", 8, json!({ "intake": "pending" })),
        review_request("c", 9, json!({ "executor": "thread", "threadState": "working" })),
        review_request("d", 10, json!({ "verdict": "inconclusive", "delivery": "done" })),
        review_request("e", 11, json!({ "verdict": "approved", "delivery": "done" })),
    ], "more": 0 } }))
}

#[test]
fn topo_lists_active_review_requests_with_their_stage() {
    let lines = render_topo(&snap(&requests_board()), None, 120, None)
        .expect("render")
        .expect("board");
    assert_eq!(
        section(&lines, "Reviews"),
        [
            "  slack requests  4 active",
            "    o/r#7  accepted  @01234567",
            "    o/r#8  awaiting watcher  @01234567",
            "    o/r#9  worker working  @01234567",
            "    o/r#10  inconclusive  @01234567",
        ]
    );
    let many: Vec<Value> = (0..17)
        .map(|n| review_request("m", 100 + n, json!({})))
        .collect();
    let board = empty_with(json!({ "reviewRequests": { "items": many, "more": 0 } }));
    let lines = render_topo(&snap(&board), None, 120, None)
        .unwrap()
        .unwrap();
    let rows = section(&lines, "Reviews");
    assert_eq!(rows.len(), 1 + 15 + 1, "{rows:#?}");
    assert_eq!(rows.last().unwrap(), "    +2 more");
    let done = empty_with(json!({ "reviewRequests": { "items": [
        review_request("e", 11, json!({ "verdict": "approved", "delivery": "done" })),
    ], "more": 0 } }));
    let lines = render_topo(&snap(&done), None, 120, None).unwrap().unwrap();
    assert!(
        !lines.iter().any(|line| line.starts_with("Reviews")),
        "{lines:#?}"
    );
}

#[test]
fn slack_topo_lists_review_requests_without_free_text() {
    let mut board = requests_board();
    board["reviewRequests"]["items"][0]["note"] = json!("PRIVATE colleague text");
    let (_, text) = slack_topo(&board, None).expect("all");
    assert!(text.contains("slack requests  4 active"), "{text}");
    assert!(
        text.contains("<https://github.com/o/r/pull/7|o/r#7>  accepted"),
        "{text}"
    );
    assert!(text.contains("o/r#8>  awaiting watcher"), "{text}");
    assert!(text.contains("o/r#10>  inconclusive"), "{text}");
    assert!(!text.contains("o/r#11"), "{text}");
    assert!(!text.contains("PRIVATE"), "{text}");
}

// it: review watcher rows and slack requests stay separate, and unloaded requests still open the section
#[test]
fn watcher_rows_and_slack_requests_stay_separate() {
    let mut board = requests_board();
    board["reviews"] = json!({
        "dir": "/state", "off": false, "watched": 1, "more": 0,
        "prs": [{
            "repo": "O/R", "number": 7, "state": "running", "source": "watcher",
            "sha": "0123456789ABCDEF0123456789abcdef01234567", "mode": null,
            "attempt": null, "exitCode": null, "updatedAt": null, "approvalPending": false,
            "clean": false, "tooBig": null, "report": null,
        }],
    });
    let lines = render_topo(&snap(&board), None, 120, None)
        .expect("render")
        .expect("board");
    let rows = section(&lines, "Reviews");
    assert!(
        rows.contains(&"  review-watch  1 watched".to_string()),
        "{rows:#?}"
    );
    assert!(
        rows.contains(&"  slack requests  4 active".to_string()),
        "{rows:#?}"
    );
    assert!(
        rows.iter().any(|row| row.contains("o/r#7  accepted")),
        "{rows:#?}"
    );
    // Only unloaded requests still open the section.
    let unloaded = empty_with(json!({ "reviewRequests": { "items": [], "more": 3 } }));
    let lines = render_topo(&snap(&unloaded), None, 120, None)
        .unwrap()
        .unwrap();
    assert!(
        section(&lines, "Reviews")
            .contains(&"  slack requests  0 active · 3 not loaded".to_string()),
        "{lines:#?}"
    );
}

#[test]
fn a_review_row_keeps_its_warning_and_its_delivery_failure() {
    let mut board = empty_with(json!({ "reviewRequests": { "items": [
        review_request("a", 7, json!({ "verifying": true })),
        review_request("b", 8, json!({ "verdict": "approved", "delivery": "unavailable" })),
        review_request("c", 9, json!({ "verdict": "approved", "delivery": "pending" })),
    ], "more": 0 } }));
    board["reviews"] = json!({
        "dir": "/state", "off": false, "watched": 1, "more": 0,
        "prs": [{
            "repo": "o/r", "number": 7, "state": "failed", "source": "watcher",
            "sha": "0123456789abcdef0123456789abcdef01234567", "mode": null,
            "attempt": null, "exitCode": null, "updatedAt": null, "approvalPending": false,
            "clean": false, "tooBig": null, "report": null,
        }],
    });
    let rows = toned(&board, 120, None);
    assert_eq!(tone_of_text(&rows, "failed"), Some(Tone::Red));
    assert_eq!(
        tone_of_text(&rows, "approved · reactions unavailable"),
        Some(Tone::Red)
    );
    assert_eq!(
        tone_of_text(&rows, "approved · reactions pending"),
        Some(Tone::Dim)
    );
    let (_, text) = slack_topo(&board, None).expect("all");
    assert!(text.contains("o/r#7>  failed"), "{text}");
    assert!(
        text.contains("o/r#8>  approved · reactions unavailable"),
        "{text}"
    );
    assert!(
        text.contains("o/r#9>  approved · reactions pending"),
        "{text}"
    );
}

fn slack_text(value: &Value, out: &mut String) {
    match value {
        Value::Object(map) => {
            match map.get("type").and_then(Value::as_str) {
                Some("emoji") => out.push_str(&format!(":{}:", map["name"].as_str().unwrap())),
                Some("link") => out.push_str(&format!(
                    "<{}|{}>",
                    map["url"].as_str().unwrap(),
                    map["text"].as_str().unwrap()
                )),
                Some("divider") => out.push_str("---\n"),
                _ => {
                    if let Some(text) = map.get("text").and_then(Value::as_str) {
                        out.push_str(text);
                    }
                }
            }
            if let Some(elements) = map.get("elements") {
                slack_text(elements, out);
                if map.get("type").and_then(Value::as_str) == Some("rich_text") {
                    out.push('\n');
                }
            }
        }
        Value::Array(items) => items.iter().for_each(|item| slack_text(item, out)),
        _ => {}
    }
}

fn slack_topo(board: &Value, filter: Option<&str>) -> Option<(Vec<Value>, String)> {
    let blocks = topo_blocks(&snap(board), filter, None).expect("render")?;
    let mut text = String::new();
    slack_text(&Value::Array(blocks.clone()), &mut text);
    Some((blocks, text))
}

#[test]
fn renders_the_topo_for_slack_as_rich_text() {
    let mut board = family();
    for thread in board["threads"]["items"].as_array_mut().unwrap() {
        if thread["pr"]["number"] == 10125 {
            thread["pr"]["url"] = json!("https://github.com/o/r/pull/10125");
        }
    }
    let (blocks, text) = slack_topo(&board, None).expect("all");
    assert!(blocks.len() <= 50);
    assert_eq!(blocks[1]["type"], "divider");
    assert!(
        blocks
            .iter()
            .all(|block| ["rich_text", "divider"].contains(&block["type"].as_str().unwrap()))
    );
    assert!(!serde_json::to_string(&blocks).unwrap().contains("mrkdwn"));
    assert!(text.starts_with("fleet · "), "{text}");
    assert!(text.contains(":raising_hand: 1 needs you"), "{text}");
    assert!(
        text.contains(":inbox_tray: ENG-1791 Reduce sidebar flicker  Queued"),
        "{text}"
    );
    assert!(
        text.contains("<https://github.com/o/r/pull/10125|"),
        "{text}"
    );
    let listed = listing(&board, 200);
    for stage in ["Needs you", "Triage", "In progress", "In review"] {
        assert_eq!(
            listed.iter().any(|line| line.starts_with(stage)),
            text.lines().any(|line| line.starts_with(stage)),
            "{stage}: {text}"
        );
    }
    let (blocks, text) = slack_topo(&board, Some("sidebar")).expect("match");
    assert_eq!(blocks.len(), 3, "{text}");
    assert!(text.contains("Triage  1\n:inbox_tray: ENG-1791"), "{text}");
    assert!(!text.contains("Agents"));
    assert_eq!(slack_topo(&board, Some("nothing")), None);
}

#[test]
fn caps_the_slack_topo_blocks_and_lines() {
    let long = "x".repeat(400);
    let changes: Vec<String> = (0..300)
        .map(|n| format!("{n} {}", "y".repeat(200)))
        .collect();
    let board = empty_with(json!({
        "agents": agents_named(40),
        "brief": {
            "since": "2026-10-29T17:55:00.000Z",
            "until": "2026-10-30T07:55:00.000Z",
            "synthesis": [long],
            "note": null,
            "changes": changes,
        },
    }));
    let (blocks, text) = slack_topo(&board, None).expect("all");
    assert!(blocks.len() <= 50);
    for block in &blocks {
        let mut one = String::new();
        slack_text(block, &mut one);
        assert!(one.chars().count() <= 3100, "{one}");
    }
    assert!(text.contains("agent-15"));
    assert!(!text.contains("agent-16"));
    assert!(text.contains("+25 more"));
    assert!(text.contains("+285 more"));
    assert!(!text.contains(&"x".repeat(301)));
}

#[test]
fn filters_the_list_to_the_topics_that_match() {
    let board = family();
    let snapshot = snap(&board);
    for wanted in ["eng-1790", "RESTRICT OLD", "w1-slug", "Pr-10134"] {
        let lines = render_topo(&snapshot, Some(wanted), 80, None)
            .expect("render")
            .expect("match");
        let rows: Vec<&String> = lines.iter().filter(|line| line.starts_with("  ")).collect();
        assert_eq!(rows.len(), 1, "{wanted}: {lines:#?}");
        assert!(lines.iter().all(|line| !line.starts_with("Agents")));
    }
    let lines = render_topo(&snapshot, Some("sidebar"), 80, None)
        .expect("render")
        .expect("match");
    assert_eq!(lines[2], "Triage  1");
    assert_eq!(lines[3], "  ○ ENG-1791 Reduce sidebar flicker  Queued");
    assert_eq!(
        render_topo(&snapshot, Some("nothing"), 80, None).expect("render"),
        None
    );
    assert_eq!(
        render_topo(&snapshot, None, 80, None).expect("render"),
        Some(listing(&board, 80))
    );
}

#[test]
fn matches_a_topic_by_project_and_ends_with_its_pr_links() {
    let mut board = family();
    let url = "https://github.com/o/ds/pull/10134";
    for item in board["threads"]["items"].as_array_mut().expect("threads") {
        if item["id"] == "chk" {
            item["project"] = json!("design-system");
            item["pr"]["url"] = json!(url);
        }
        if item["id"] == "rev" {
            item["pr"]["url"] = json!("https://github.com/o/p1/pull/10125");
        }
    }
    let snapshot = snap(&board);
    let lines = render_topo(&snapshot, Some("Design-System"), 80, None)
        .expect("render")
        .expect("match");
    let rows: Vec<&String> = lines.iter().filter(|line| line.starts_with("  ")).collect();
    assert_eq!(rows.len(), 1, "{lines:#?}");
    assert_eq!(&lines[lines.len() - 2..], ["", &format!("PR {url}")]);
    let all = render_topo(&snapshot, None, 80, None)
        .expect("render")
        .expect("all");
    assert!(all.iter().all(|line| !line.starts_with("PR ")), "{all:#?}");
    let names = topic_names(board).expect("names");
    assert!(names.contains(&"pr-10134".to_string()), "{names:?}");
    assert!(
        names.contains(&"ENG-1790 Restrict old agent tokens".to_string()),
        "{names:?}"
    );
}

// it: shows an idle or sleeping thread stopped on a usage limit with its reset, the day too when a day away, and a plain idle one as idle
#[test]
fn shows_a_thread_stopped_on_a_usage_limit_until_its_reset() {
    let board = |over: Value| {
        empty_with(json!({
            "threads": { "items": [thread_of("t1", "login", "working", over)], "more": 0 },
            "panes": [idle_pane("s1", "login")],
        }))
    };
    let limited = board(json!({ "session": "s1", "limitedUntil": "2026-10-17T13:00:00.000Z" }));
    let rows = section(&listing(&limited, 80), "In progress");
    assert!(rows[0].ends_with("Limited until 15:00"), "{}", rows[0]);
    let weekly = board(json!({ "state": "sleeping", "limitedUntil": "2026-10-20T07:00:00.000Z" }));
    let rows = section(&listing(&weekly, 80), "In progress");
    assert!(
        rows[0].ends_with("Limited until 20 Oct, 09:00"),
        "{}",
        rows[0]
    );
    let idle = board(json!({ "session": "s1" }));
    let rows = section(&listing(&idle, 80), "In progress");
    assert!(rows[0].ends_with("Idle"), "{}", rows[0]);
}

#[test]
fn colors_the_topo_agents_by_their_last_run() {
    let agent = |name: &str, run: Value| {
        json!({
            "name": name, "project": null, "lastRun": run, "lastTick": null,
            "lastError": null, "openAsks": 0,
        })
    };
    let run = |kind: &str, outcome: Value| json!({ "kind": kind, "at": iso(now() - MINUTE), "outcome": outcome });
    let board = empty_with(json!({ "agents": [
        agent("fresh", Value::Null),
        agent("asked", run("one-shot", json!("ok"))),
        agent("asking", run("one-shot", Value::Null)),
        agent("ticked", run("tick", json!("timeout"))),
    ] }));
    let (_, text) = slack_topo(&board, None).expect("topo");
    for line in [
        ":white_circle: fresh",
        ":large_green_circle: asked",
        ":large_yellow_circle: asking",
        ":red_circle: ticked",
    ] {
        assert!(text.contains(line), "{line} in {text}");
    }
}

#[test]
fn a1_distinguishes_cleanup_failures_from_saved_work() {
    for (kept, expected) in [
        (
            "cleanup failed: fatal: status broke",
            "Cleanup failed: fatal: status broke",
        ),
        (
            "worktree kept: uncommitted changes",
            "Saved work: uncommitted changes",
        ),
    ] {
        let board = empty_with(needs_with(json!({
            "kept": { "items": [thread_of("kept", "pr-1", "resolved", json!({
                "resolution": "owner", "kept": kept,
            }))], "more": 0 },
        })));
        assert_eq!(
            section(&listing(&board, 120), "Failed / stopped"),
            [format!("  ! pr-1  {expected}")]
        );
    }
}

fn one_shot(storage: &Storage, run: i64, id: &str, agent: &str, chain: &str) {
    storage
        .begin_session(id, run, "claude", None, Some(agent), Some(chain), None)
        .expect("begin session");
}

fn one_shot_item<'a>(snapshot: &'a Value, id: &str) -> Option<&'a Value> {
    snapshot["oneShots"]["items"]
        .as_array()
        .expect("items")
        .iter()
        .find(|item| item["id"] == id)
}

// it: lists the running one-shots and those ended in the last 30 minutes, with their kind and a bounded request excerpt
#[test]
fn one_shot_runs_are_rows_of_the_snapshot() {
    let Seeded {
        storage,
        run: run_id,
        _dir,
    } = seeded();
    let fleet = fleet_dir();
    tick(&storage, "T9", -5, None, None);
    one_shot(&storage, run_id, "tk", "alpha", "T9");
    one_shot(&storage, run_id, "callee", "beta", "chain1");
    one_shot(&storage, run_id, "decide", "alpha", "decider");
    one_shot(&storage, run_id, "chat", "alpha", "slack:C1:123.4");
    // A callee asked from a tick inherits the tick's chain and is still an ask.
    one_shot(&storage, run_id, "deep", "gamma", "T9");
    storage
        .record_ask(&NewAsk {
            id: "ask:alpha:T9:g".into(),
            from: "alpha".into(),
            to: "gamma".into(),
            chain: "T9".into(),
            stack: vec!["alpha".into(), "gamma".into()],
            request: "from the tick".into(),
            session_id: "tk".into(),
            created_at: iso(now_ms() - MINUTE),
            deadline_at: iso(now_ms() + 30 * MINUTE),
        })
        .expect("tick ask");
    storage
        .set_session_ask("deep", "ask:alpha:T9:g")
        .expect("tag deep");
    let request = format!("secret first line\nsecond line {}", "x".repeat(500));
    storage
        .record_ask(&NewAsk {
            id: "ask:alpha:chain1:h".into(),
            from: "alpha".into(),
            to: "beta".into(),
            chain: "chain1".into(),
            stack: vec!["alpha".into(), "beta".into()],
            request,
            session_id: "shot".into(),
            created_at: iso(now_ms() - MINUTE),
            deadline_at: iso(now_ms() + 30 * MINUTE),
        })
        .expect("ask");
    storage
        .set_session_ask("callee", "ask:alpha:chain1:h")
        .expect("tag callee");
    // A second ask of the same chain to the same agent, both recovered at a
    // start: each run shows its own request, not the newest one.
    storage
        .record_ask(&NewAsk {
            id: "ask:alpha:chain1:i".into(),
            from: "alpha".into(),
            to: "beta".into(),
            chain: "chain1".into(),
            stack: vec!["alpha".into(), "beta".into()],
            request: "the second request".into(),
            session_id: "shot".into(),
            created_at: iso(now_ms() - MINUTE / 2),
            deadline_at: iso(now_ms() + 30 * MINUTE),
        })
        .expect("second ask");
    one_shot(&storage, run_id, "callee2", "beta", "chain1");
    storage
        .set_session_ask("callee2", "ask:alpha:chain1:i")
        .expect("tag callee2");
    let mut board = deps(
        &storage,
        spec_of(&fleet),
        pane_fn(Box::new(|_| Ok(PaneStatus::Agent(AgentStatus::Idle)))),
    );
    board.now = Some(Rc::new(now_ms));
    let snapshot = snapshot_of(&board);
    let kind = |id: &str| one_shot_item(&snapshot, id).map(|item| item["kind"].clone());
    assert_eq!(kind("tk"), Some(json!("tick")));
    assert_eq!(kind("callee"), Some(json!("ask")));
    assert_eq!(kind("decide"), Some(json!("decider")));
    assert_eq!(kind("chat"), Some(json!("slack")));
    assert_eq!(kind("shot"), Some(json!("run")));
    assert_eq!(kind("deep"), Some(json!("ask")));
    assert_eq!(
        one_shot_item(&snapshot, "deep").expect("deep")["request"],
        json!("from the tick")
    );
    let callee = one_shot_item(&snapshot, "callee").expect("callee");
    assert_eq!(callee["agent"], json!("beta"));
    assert_eq!(callee["endedAt"], Value::Null);
    let excerpt = callee["request"].as_str().expect("request");
    assert!(excerpt.starts_with("secret first line second line"));
    assert!(excerpt.chars().count() <= 120 && !excerpt.contains('\n'));
    assert_eq!(
        one_shot_item(&snapshot, "callee2").expect("callee2")["request"],
        json!("the second request")
    );
    assert_eq!(
        one_shot_item(&snapshot, "tk").expect("tick")["request"],
        Value::Null,
        "only an ask carries a request"
    );
    // Panes are not one-shots.
    assert!(one_shot_item(&snapshot, "p1").is_none());
    storage
        .end_session(
            "callee",
            &SessionEnd {
                outcome: SessionOutcome::Ok,
                exit_code: Some(0),
                tokens: None,
            },
        )
        .expect("end");
    let ended = snapshot_of(&board);
    let callee = one_shot_item(&ended, "callee").expect("ended callee");
    assert_eq!(callee["outcome"], json!("ok"));
    assert!(callee["endedAt"].is_string());
    // 31 minutes later the ended runs are gone and the running one stays.
    board.now = Some(Rc::new(|| now_ms() + 31 * MINUTE));
    let later = snapshot_of(&board);
    assert!(one_shot_item(&later, "callee").is_none());
    assert!(one_shot_item(&later, "tk").is_some());
    assert!(one_shot_item(&later, "t1").is_none(), "t1 ended before");
}

// it: shows a one-shot as a row of the board, the JSON and the topo, with its request only in the local views
#[test]
fn one_shot_rows_show_agent_elapsed_and_outcome_and_keep_the_request_off_slack() {
    let shot = |id: &str, ended: Option<(i64, &str)>| {
        json!({
            "id": id, "agent": "reviewer", "kind": "ask", "request": "check the rollout plan",
            "startedAt": iso(now() - 5 * MINUTE),
            "endedAt": ended.map(|(minutes, _)| iso(now() - 5 * MINUTE + minutes * MINUTE)),
            "outcome": ended.map(|(_, outcome)| outcome),
        })
    };
    let mut value = empty();
    value["oneShots"] = json!({ "items": [
        shot("run", None),
        shot("good", Some((4, "ok"))),
        shot("bad", Some((2, "timeout"))),
        shot("again", Some((2, "interrupted"))),
    ], "more": 0 });
    let board = board_json(&snap(&value), None).expect("json");
    let find = |id: &str| {
        board["stages"]
            .as_array()
            .expect("stages")
            .iter()
            .flat_map(|stage| {
                stage["topics"]
                    .as_array()
                    .expect("topics")
                    .iter()
                    .map(move |topic| (stage["stage"].clone(), topic))
            })
            .find(|(_, topic)| topic["id"] == format!("oneshot:{id}"))
            .expect("row")
    };
    let (stage, row) = find("run");
    assert_eq!(stage, json!("progress"));
    assert_eq!(row["name"], json!("reviewer · ask"));
    assert_eq!(row["fact"], json!("Running 5m"));
    assert_eq!(row["excerpt"], json!("check the rollout plan"));
    let (stage, row) = find("good");
    assert_eq!(
        (stage, row["fact"].clone()),
        (json!("done"), json!("Done in 4m"))
    );
    let (stage, row) = find("bad");
    assert_eq!(
        (stage, row["fact"].clone()),
        (json!("failed"), json!("Failed (timeout) after 2m"))
    );
    // An interrupted ask is delivered again: it is not a failure.
    let (stage, row) = find("again");
    assert_eq!(
        (stage, row["fact"].clone()),
        (json!("done"), json!("Interrupted after 2m"))
    );
    let lines = render_topo(&snap(&value), None, 200, None)
        .expect("render")
        .expect("lines");
    assert!(
        lines
            .iter()
            .any(|line| line.contains("reviewer · ask") && line.contains("Running 5m")),
        "{lines:#?}"
    );
    // Unselected, the row still shows its request excerpt in the text board.
    let at = lines
        .iter()
        .position(|line| line.contains("reviewer · ask") && line.contains("Running 5m"))
        .expect("row");
    assert!(
        lines[at + 1].contains("check the rollout plan"),
        "{lines:#?}"
    );
    let (_, text) = slack_topo(&value, None).expect("slack");
    assert!(text.contains("reviewer · ask"), "{text}");
    assert!(text.contains("Running 5m"), "{text}");
    assert!(!text.contains("rollout"), "{text}");
    // A clock that runs behind never shows a negative age.
    value["oneShots"]["items"][0]["startedAt"] = json!(iso(now() + 10 * MINUTE));
    let board = board_json(&snap(&value), None).expect("json");
    assert!(board.to_string().contains("Running <1m"));
}

fn source_of<'a>(snapshot: &'a Value, name: &str) -> &'a Value {
    snapshot["sources"]
        .as_array()
        .and_then(|sources| sources.iter().find(|source| source["name"] == name))
        .unwrap_or_else(|| panic!("no source {name}: {}", snapshot["sources"]))
}

// it: shows when each source was last read and flags one older than twice its poll interval
#[test]
fn sources_carry_their_read_time_and_a_stale_flag_against_their_poll_limit() {
    let Seeded { storage, _dir, .. } = seeded();
    let fleet = fleet_dir();
    let start = now() - 20 * MINUTE;
    for name in ["github", "linear", "watcher"] {
        storage.expect_source(name, start);
    }
    // github polls every 2 min (limit 4), linear and the watcher every 5 (limit 10).
    storage.note_read("github", now() - 3 * MINUTE);
    storage.note_read("watcher", now() - 11 * MINUTE);
    let mut board = deps(
        &storage,
        spec_of(&fleet),
        pane_fn(Box::new(|_| Ok(PaneStatus::Agent(AgentStatus::Idle)))),
    );
    board.now = Some(Rc::new(now));
    let snapshot = snapshot_of(&board);
    let github = source_of(&snapshot, "github");
    assert_eq!(
        (&github["readAt"], &github["stale"], &github["limitMs"]),
        (
            &json!(iso(now() - 3 * MINUTE)),
            &json!(false),
            &json!(4 * MINUTE)
        )
    );
    let watcher = source_of(&snapshot, "watcher");
    assert_eq!(
        (&watcher["stale"], &watcher["limitMs"]),
        (&json!(true), &json!(10 * MINUTE))
    );
    // A source never read is stale once its limit passes since it was expected.
    let unread = source_of(&snapshot, "linear");
    assert_eq!(
        (&unread["readAt"], &unread["stale"]),
        (&Value::Null, &json!(true))
    );
    // The panel data carries them through.
    let panel = board_json(&snap(&snapshot), None).expect("json");
    let stale = |panel: &Value| {
        panel["sources"]
            .as_array()
            .map(|sources| sources.iter().filter(|s| s["stale"] == true).count())
    };
    assert_eq!(panel["sources"][0]["name"], json!("github"));
    assert_eq!(stale(&panel), Some(2));
    // 6 min is inside linear's 10 min limit.
    storage.note_read("linear", now() - 6 * MINUTE);
    let snapshot = snapshot_of(&board);
    assert_eq!(source_of(&snapshot, "linear")["stale"], json!(false));
    assert_eq!(
        stale(&board_json(&snap(&snapshot), None).expect("json")),
        Some(1)
    );
}

#[test]
fn hands_the_panel_the_token_of_a_faithful_question_only() {
    for (text, label, seen) in [
        ("Where?", "staging", json!("S1")),
        ("Whe\u{202e}re?", "staging", Value::Null),
        ("Where?", "stag\u{200b}ing", Value::Null),
    ] {
        let mut question = open_question(
            "Q1",
            json!({ "agent": "beta" }),
            text,
            json!([{ "key": "a", "label": label }]),
        );
        question["seen"] = json!("S1");
        let value = empty_with(needs_with(json!({
            "questions": { "items": [question], "more": 0 },
        })));
        let board = board_json(&snap(&value), None).expect("json");
        let decision = &board["stages"][0]["topics"][0]["decisions"][0];
        assert_eq!(decision["seen"], seen, "{text:?} {label:?}");
    }
}

#[test]
fn hands_the_panel_a_proposal_s_content_and_its_args_only_as_written() {
    let first = |proposal: Value, list: &str| {
        let value = empty_with(needs_with(json!({
            list: { "items": [proposal], "more": 0 },
        })));
        board_json(&snap(&value), None).expect("json")["stages"][0]["topics"][0].clone()
    };
    let proposal = |summary: &str, args: Value| {
        let mut proposal = queued("P1", summary);
        proposal["project"] = json!("web");
        proposal["args"] = args;
        proposal
    };
    for (list, kind) in [("proposals", "proposal"), ("unknown", "unknown")] {
        let topic = first(proposal("merge #87", json!("{\n  \"pr\": 87\n}")), list);
        assert_eq!(topic["kind"], json!(kind));
        let decision = &topic["proposal"];
        assert_eq!(decision["summary"], json!("merge #87"));
        assert_eq!(decision["tool"], json!("fake.post"));
        assert_eq!(decision["agent"], json!("alpha"));
        assert_eq!(decision["project"], json!("web"));
        assert_eq!(decision["args"], json!("{\n  \"pr\": 87\n}"));
        assert_eq!(decision["expiresAt"], json!(iso(now() + 30 * MINUTE)));
    }
    for hidden in [
        proposal("merge #87", json!("{\"pr\": \"\u{202e}78\"}")),
        proposal("merge\u{200b} #87", json!("{}")),
        queued("P1", "merge #87"),
    ] {
        assert_eq!(first(hidden, "proposals")["proposal"]["args"], Value::Null);
    }
}

#[test]
fn leaves_long_proposal_args_out_of_the_snapshot() {
    let Seeded { storage, _dir, .. } = seeded();
    let fleet = fleet_dir();
    for (id, length) in [("FITS", 3900), ("LONG", 4000)] {
        storage
            .record_proposal(&NewProposal {
                args: json!({ "body": "x".repeat(length) }),
                ..proposal(id)
            })
            .expect("record");
    }
    storage
        .mark_decider(&[], &["FITS".into(), "LONG".into()], &[], &iso(now()))
        .expect("mark decider");
    let mut board = deps(
        &storage,
        spec_of(&fleet),
        pane_fn(Box::new(|_| Ok(PaneStatus::Gone))),
    );
    board.now = Some(Rc::new(now));
    let snapshot = snapshot_of(&board);
    let items = snapshot["needsYou"]["proposals"]["items"]
        .as_array()
        .expect("items");
    let carried =
        |id: &str| items.iter().find(|item| item["id"] == id).expect(id)["args"].is_string();
    assert!(carried("FITS"));
    assert!(!carried("LONG"));
}

#[test]
fn gives_the_args_of_a_proposal_only_to_who_may_see_them() {
    let Seeded {
        storage,
        run: started,
        _dir,
        ..
    } = seeded();
    let fleet = fleet_dir();
    storage
        .begin_session(
            "chief",
            started,
            "claude",
            None,
            Some(INTERLOCUTOR),
            None,
            None,
        )
        .expect("begin session");
    storage
        .record_proposal(&NewProposal {
            args: json!({ "body": "held back" }),
            ..proposal("P1")
        })
        .expect("record");
    storage
        .record_proposal(&NewProposal {
            tool: "fleet.config".into(),
            args: json!({ "file": "agents/ops.md", "owner": true, "content": "for the owner" }),
            ..proposal("P2")
        })
        .expect("record");
    storage
        .record_proposal(&NewProposal {
            tool: "fleet.remember".into(),
            args: json!({ "scope": "shared", "owner": "fleet", "text": "a private line" }),
            summary: "remember for shared fleet: a private line".into(),
            ..proposal("P3")
        })
        .expect("record");
    storage.set_specialists([("beta".to_string(), Vec::new())]);
    storage
        .begin_session("gamma", started, "claude", None, Some("gamma"), None, None)
        .expect("begin session");
    storage
        .mark_decider(
            &[],
            &["P1".into(), "P2".into(), "P3".into()],
            &[],
            &iso(now()),
        )
        .expect("mark decider");
    let mut board = deps(
        &storage,
        spec_of(&fleet),
        pane_fn(Box::new(|_| Ok(PaneStatus::Gone))),
    );
    board.now = Some(Rc::new(now));
    let session = |id: &str| Caller::Session {
        session_id: id.into(),
    };
    for (caller, ordinary, reserved) in [
        (Caller::Owner, true, true),
        (session("chief"), true, true),
        (session("p1"), true, true),
        (session("p2"), true, false),
        (session("gamma"), false, false),
    ] {
        let read = run(async { board_for(&board, &caller).await }).expect("board");
        for (id, held, sees) in [
            ("P1", "held back", ordinary),
            ("P2", "for the owner", reserved),
            ("P3", "a private line", reserved),
        ] {
            let items = read["needsYou"]["proposals"]["items"].as_array();
            let row = items.expect("items").iter().find(|row| row["id"] == id);
            let row = row.expect(id);
            if id == "P3" {
                let start = "remember for shared fleet";
                assert!(row["summary"].as_str().expect("summary").starts_with(start));
            } else {
                assert_eq!(row["summary"], json!(format!("post {id}")));
            }
            assert_eq!(row["args"].is_string(), sees, "{caller:?} {id}");
            assert_eq!(read.to_string().contains(held), sees, "{caller:?} {id}");
        }
    }
    let mut pruned = snapshot_of(&board);
    for row in pruned["needsYou"]["proposals"]["items"]
        .as_array_mut()
        .expect("items")
    {
        row["id"] = json!("pruned since");
    }
    withhold_arguments(&storage, &session("gamma"), &mut pruned).expect("withhold");
    for held in ["held back", "for the owner", "a private line"] {
        assert!(!pruned.to_string().contains(held), "{held}");
    }
}

#[test]
fn drops_a_text_recommendation_beside_unfaithful_options() {
    let mut question = open_question(
        "Q1",
        json!({ "agent": "beta" }),
        "Where?",
        json!([{ "key": "a", "label": "staging" }, { "key": "b", "label": "production\u{200b}" }]),
    );
    question["recommendedText"] = json!("Proceed with b");
    let value = empty_with(needs_with(json!({
        "questions": { "items": [question], "more": 0 },
    })));
    let board = board_json(&snap(&value), None).expect("json");
    let decision = &board["stages"][0]["topics"][0]["decisions"][0];
    assert_eq!(decision["options"], json!([]));
    assert_eq!(decision["recommendedText"], Value::Null);
}

#[test]
fn leaves_unfaithful_text_recommendations_to_the_terminal_board() {
    for (text, advice) in [
        ("What next?", "Wa\u{200b}it"),
        ("What next?", "Wa\u{202e}it"),
        ("What\u{200b} next?", "Wait"),
        ("What next?", "\u{200d}"),
    ] {
        let mut question = open_question("Q1", json!({ "agent": "beta" }), text, json!([]));
        question["recommendedText"] = json!(advice);
        let value = empty_with(needs_with(json!({
            "questions": { "items": [question], "more": 0 },
        })));
        let board = board_json(&snap(&value), None).expect("json");
        assert_eq!(
            board["stages"][0]["topics"][0]["decisions"][0]["recommendedText"],
            Value::Null
        );
    }
}

fn pr_row(number: i64, title: &str, fact: &str, thread: Value) -> Value {
    json!({
        "repo": "o/r",
        "number": number,
        "url": format!("https://github.com/o/r/pull/{number}"),
        "title": title,
        "fact": fact,
        "since": iso(now() - 120 * MINUTE),
        "sinceKind": "opened",
        "thread": thread,
    })
}

const PR_GROUPS: [(&str, &str); 6] = [
    ("merge", "To merge"),
    ("feedback", "Feedback"),
    ("blocked", "CI / conflicts"),
    ("announce", "To announce"),
    ("waiting", "Waiting for review"),
    ("progress", "Drafts and running checks"),
];

/// A `prs` section holding `rows` per group key, every group present in order.
fn pr_section(rows: &[(&str, Vec<Value>)], total: usize, for_you: usize) -> Value {
    let groups: Vec<Value> = PR_GROUPS
        .iter()
        .map(|(key, title)| {
            let items = rows
                .iter()
                .find(|(wanted, _)| wanted == key)
                .map_or_else(Vec::new, |(_, items)| items.clone());
            json!({ "key": key, "title": title, "count": items.len(), "items": items })
        })
        .collect();
    let read: usize = rows.iter().map(|(_, items)| items.len()).sum();
    json!({
        "readAt": iso(now() - 5 * MINUTE),
        "total": total,
        "read": read,
        "forYou": for_you,
        "groups": groups,
    })
}

fn pr_sample() -> Value {
    let merge: Vec<Value> = (1..=12)
        .map(|number| pr_row(number, &format!("Ship {number}"), "Approved", Value::Null))
        .collect();
    pr_section(
        &[
            ("merge", merge),
            (
                "feedback",
                vec![pr_row(
                    20,
                    "Rename the flag",
                    "Changes requested",
                    json!({ "slug": "rename-flag", "state": "running" }),
                )],
            ),
            (
                "blocked",
                vec![pr_row(
                    30,
                    "Fix\u{1b}[31m login\u{7}",
                    "Checks failed: lint +1",
                    Value::Null,
                )],
            ),
            (
                "progress",
                vec![
                    pr_row(40, "Draft one", "Draft", Value::Null),
                    pr_row(41, "Draft two", "Checks running", Value::Null),
                ],
            ),
        ],
        16,
        14,
    )
}

#[test]
fn lists_the_open_prs_by_next_action_after_the_last_cursor_entry() {
    let board = with(&family(), json!({ "prs": pr_sample() }));
    let lines = listing(&board, 140);
    let titles = headings(&lines);
    let agents = titles.iter().position(|title| title == "Agents").unwrap();
    assert_eq!(titles[agents - 1], "Pull requests", "{titles:?}");
    let pull = lines
        .iter()
        .find(|line| line.starts_with("Pull requests"))
        .unwrap();
    assert_eq!(pull, "Pull requests  16 · 14 for you");
    let rows = section(&lines, "Pull requests");
    assert_eq!(rows[0], "  To merge  12");
    assert!(rows[1].starts_with("    o/r#1  Ship 1"), "{rows:#?}");
    assert!(rows[1].ends_with("  Approved · opened 2h"), "{rows:#?}");
    assert!(rows.contains(&"    +2 more".to_string()), "{rows:#?}");
    assert!(!rows.iter().any(|row| row.contains("o/r#11")), "{rows:#?}");
    let feedback = rows.iter().find(|row| row.contains("o/r#20")).unwrap();
    assert!(
        feedback.ends_with("Changes requested · thread rename-flag · running · opened 2h"),
        "{feedback}"
    );
    let blocked = rows.iter().find(|row| row.contains("o/r#30")).unwrap();
    assert!(
        !blocked.contains('\u{1b}') && !blocked.contains('\u{7}'),
        "{blocked:?}"
    );
    assert!(
        blocked.ends_with("Checks failed: lint +1 · no fleet thread · opened 2h"),
        "{blocked}"
    );
    assert!(
        rows.contains(&"  Drafts and running checks  2".to_string()),
        "{rows:#?}"
    );
    assert!(
        !rows
            .iter()
            .any(|row| row.contains("o/r#40") || row.contains("o/r#41"))
    );
    assert!(
        !rows.iter().any(|row| row.contains("To announce")),
        "{rows:#?}"
    );
}

#[test]
fn cuts_pr_titles_and_keeps_their_fact_on_a_narrow_board() {
    let mut sample = pr_sample();
    sample["groups"][0]["items"][0]["title"] = json!("A very long title ".repeat(10));
    let board = with(&family(), json!({ "prs": sample }));
    let rows = section(&listing(&board, 80), "Pull requests");
    for row in &rows {
        assert!(row.chars().count() <= 80, "{row}");
    }
    let first = rows.iter().find(|row| row.contains("o/r#1 ")).unwrap();
    assert!(
        first.contains('…') && first.ends_with("Approved · opened 2h"),
        "{first}"
    );
}

#[test]
fn notes_a_cut_search_and_a_stale_github_read_on_the_pr_section() {
    let mut sample = pr_sample();
    sample["total"] = json!(40);
    let board = with(
        &family(),
        json!({
            "prs": sample,
            "sources": [{ "name": "github", "readAt": iso(now() - 5 * MINUTE), "limitMs": 4 * MINUTE, "stale": true }],
        }),
    );
    let rows = section(&listing(&board, 140), "Pull requests");
    assert_eq!(rows[0], "  16 of 40 read");
    assert_eq!(rows[1], "  GitHub read 5m ago · stale");
}

#[test]
fn leaves_the_pr_section_out_of_a_topic_view_an_unread_feed_and_an_older_daemon() {
    let board = with(&family(), json!({ "prs": pr_sample() }));
    let topic = render_topo(&snap(&board), Some("ENG-1790"), 140, None)
        .expect("render")
        .expect("topic");
    assert!(!topic.iter().any(|line| line.starts_with("Pull requests")));
    for feed in [with(&family(), json!({ "prs": null })), family()] {
        let lines = listing(&feed, 140);
        assert!(!lines.iter().any(|line| line.starts_with("Pull requests")));
    }
}

#[test]
fn the_pr_section_adds_no_cursor_entry_and_follows_the_last_one() {
    let options = ScreenOptions {
        width: 140,
        ..ScreenOptions::default()
    };
    let without = board_screen(&snap(&family()), &options).expect("screen");
    let board = with(&family(), json!({ "prs": pr_sample() }));
    let with_prs = board_screen(&snap(&board), &options).expect("screen");
    let first_rows = |screen: &fleet::board::render::BoardScreen| -> Vec<String> {
        screen
            .entries
            .iter()
            .map(|(start, _)| plain(&screen.rows[*start]))
            .collect()
    };
    assert_eq!(first_rows(&without), first_rows(&with_prs));
    let section_row = with_prs
        .rows
        .iter()
        .position(|row| plain(row).starts_with("Pull requests"))
        .unwrap();
    assert!(
        with_prs.entries.iter().all(|(_, end)| *end < section_row),
        "the section follows the last cursor entry, where scrolling past the end reaches it"
    );
}

#[test]
fn hands_the_pr_section_to_the_panel_with_its_facts_cleaned() {
    let board = with(&family(), json!({ "prs": pr_sample() }));
    let panel = board_json(&snap(&board), None).expect("json");
    let prs = &panel["prs"];
    assert_eq!((&prs["total"], &prs["forYou"]), (&json!(16), &json!(14)));
    assert_eq!(prs["requests"], Value::Null);
    let mut asked = pr_sample();
    asked["requests"] = json!([{
        "repo": "o/r", "number": 9, "title": "Add\u{1b}[31m mean", "author": "amy",
        "createdAt": iso(now()),
    }]);
    let asked = board_json(&snap(&with(&family(), json!({ "prs": asked }))), None).expect("json");
    assert_eq!(
        asked["prs"]["requests"],
        json!([{
            "repo": "o/r", "number": 9, "title": "Add [31m mean", "author": "amy",
            "createdAt": iso(now()),
        }])
    );
    let keys: Vec<&str> = prs["groups"]
        .as_array()
        .unwrap()
        .iter()
        .map(|group| group["key"].as_str().unwrap())
        .collect();
    assert_eq!(
        keys,
        [
            "merge", "feedback", "blocked", "announce", "waiting", "progress"
        ]
    );
    let blocked = &prs["groups"][2]["items"][0];
    let title = blocked["title"].as_str().unwrap();
    assert!(
        title.starts_with("Fix") && !title.chars().any(char::is_control),
        "{title:?}"
    );
    assert_eq!(
        blocked["fact"],
        json!("Checks failed: lint +1 · no fleet thread · opened 2h")
    );
    assert_eq!(blocked.get("url"), None);
    assert_eq!(prs["groups"][0]["count"], json!(12));
    let for_you: Vec<&Value> = prs["groups"]
        .as_array()
        .unwrap()
        .iter()
        .map(|group| &group["forYou"])
        .collect();
    assert_eq!(
        for_you,
        [
            &json!(12),
            &json!(0),
            &json!(1),
            &json!(0),
            &json!(0),
            &json!(0)
        ]
    );
    for group in prs["groups"].as_array().unwrap() {
        let flagged = group["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|row| row["forYou"] == true)
            .count();
        assert_eq!(group["forYou"], json!(flagged), "{}", group["key"]);
    }
    let mut recorded = pr_sample();
    recorded["groups"][0]["items"][0]["forYou"] = json!(false);
    recorded["groups"][2]["items"][0]["forYou"] = json!(false);
    let panel =
        board_json(&snap(&with(&family(), json!({ "prs": recorded }))), None).expect("json");
    assert_eq!(
        panel["prs"]["groups"][0]["items"][0]["forYou"],
        json!(false)
    );
    assert_eq!(panel["prs"]["groups"][0]["items"][1]["forYou"], json!(true));
    assert_eq!(
        panel["prs"]["groups"][2]["items"][0]["forYou"],
        json!(false)
    );
    let unread = board_json(&snap(&with(&family(), json!({ "prs": null }))), None).expect("json");
    assert_eq!(unread.get("prs"), Some(&Value::Null));
    let older = board_json(&snap(&family()), None).expect("json");
    assert_eq!(older.get("prs"), None);
}

fn pr_node(number: i64) -> Value {
    json!({
        "number": number,
        "url": format!("https://github.com/o/r/pull/{number}"),
        "title": format!("Fix {number}"),
        "isDraft": false,
        "mergeable": "MERGEABLE",
        "createdAt": iso(now() - 120 * MINUTE),
        "mergeStateStatus": "CLEAN",
        "reviewDecision": null,
        "isCrossRepository": false,
        "author": { "login": "tonours" },
        "headRefName": format!("fix-{number}"),
        "headRefOid": "a".repeat(40),
        "repository": { "nameWithOwner": "o/r", "viewerPermission": "WRITE" },
        "commits": { "nodes": [{ "commit": { "statusCheckRollup": {
            "state": "SUCCESS",
            "contexts": { "nodes": [] },
        } } }] },
        "reviews": { "nodes": [] },
        "latestOpinionatedReviews": { "nodes": [], "pageInfo": { "hasNextPage": false } },
        "reviewThreads": { "nodes": [], "pageInfo": { "hasNextPage": false } },
        "comments": { "nodes": [] },
    })
}

#[test]
fn the_snapshot_classifies_the_last_pr_read_once_there_is_one() {
    let Seeded { storage, _dir, .. } = seeded();
    let fleet = fleet_dir();
    let mut board = deps(
        &storage,
        spec_of(&fleet),
        pane_fn(Box::new(|_| Ok(PaneStatus::Agent(AgentStatus::Idle)))),
    );
    board.now = Some(Rc::new(now));
    assert_eq!(snapshot_of(&board)["prs"], Value::Null);
    let slot: PrSlot = Rc::default();
    board.prs = Some(PrFeed {
        slot: Rc::clone(&slot),
        channel: None,
    });
    assert_eq!(snapshot_of(&board)["prs"], Value::Null);
    let text = json!({
        "data": {
            "viewer": { "login": "tonours" },
            "search": {
                "issueCount": 3,
                "pageInfo": { "hasNextPage": false, "endCursor": null },
                "nodes": [pr_node(7), pr_node(8)],
            },
        },
    })
    .to_string();
    slot.replace(Some(PrRead {
        read_at: now() - MINUTE,
        total: 3,
        prs: parse_search(&text).expect("parse").prs,
        requests: None,
        watched: Vec::new(),
    }));
    let snapshot = snapshot_of(&board);
    let prs = &snapshot["prs"];
    assert_eq!(
        (&prs["readAt"], &prs["total"], &prs["read"], &prs["forYou"]),
        (&json!(iso(now() - MINUTE)), &json!(3), &json!(2), &json!(2))
    );
    assert_eq!(prs["groups"][0]["key"], json!("merge"));
    assert_eq!(prs["groups"][0]["count"], json!(2));
    let shown = snap(&snapshot);
    let lines = render_board(&shown, 140, None).expect("render");
    assert!(
        lines
            .iter()
            .any(|line| line == "Pull requests  3 · 2 for you"),
        "{lines:#?}"
    );
    assert!(
        lines.iter().any(|line| line == "  2 of 3 read"),
        "{lines:#?}"
    );
}

fn rich_texts(block: &Value) -> String {
    let mut text = String::new();
    slack_text(block, &mut text);
    text
}

#[test]
fn slack_topo_carries_the_pr_section_redacted_and_whole() {
    let hostile = "Ship <!channel> `rm -rf` xoxb-123456789012-abcdefghijkl";
    let mut sample = pr_sample();
    sample["groups"][0]["items"][0]["title"] = json!(hostile);
    let board = with(&family(), json!({ "prs": sample }));
    let (blocks, text) = slack_topo(&board, None).expect("all");
    assert!(text.contains("Pull requests  16 · 14 for you"), "{text}");
    assert!(!text.contains("xoxb-123456789012"), "{text}");
    let encoded = serde_json::to_string(&blocks).unwrap();
    assert!(!encoded.contains("\"broadcast\""), "{encoded}");
    assert!(
        text.contains("<https://github.com/o/r/pull/1|o/r#1>"),
        "{text}"
    );
    assert!(text.contains("+2 more"), "{text}");
    assert!(!text.contains("o/r#40"), "{text}");
    let needs = text.find("Needs you").unwrap();
    let pull = text.find("Pull requests").unwrap();
    let progress = text.find("In progress").unwrap();
    assert!(needs < pull && pull < progress, "{text}");
    assert!(
        slack_topo(&board, Some("ENG-1790"))
            .is_some_and(|(_, text)| !text.contains("Pull requests"))
    );
}

#[test]
fn slack_topo_keeps_the_pr_section_whole_with_thirty_long_rows() {
    let long = "x".repeat(300);
    let rows: Vec<(&str, Vec<Value>)> = PR_GROUPS
        .iter()
        .enumerate()
        .map(|(index, (key, _))| {
            let items = (0..5)
                .map(|offset| {
                    let number = (index * 10 + offset) as i64 + 1;
                    pr_row(
                        number,
                        &long,
                        &format!("Checks failed: {long}"),
                        json!({ "slug": "s".repeat(30), "state": "running" }),
                    )
                })
                .collect();
            (*key, items)
        })
        .collect();
    let mut board = with(&family(), json!({ "prs": pr_section(&rows, 30, 20) }));
    board["agents"] = agents_named(40);
    board["prReviews"] = json!((1..=20)
        .map(|number| json!({ "repo": "o/r", "number": number, "head": "abcdef12", "state": "reviewed", "note": null, "verdict": null }))
        .collect::<Vec<_>>());
    let (blocks, text) = slack_topo(&board, None).expect("all");
    assert!(blocks.len() <= 50);
    for line in text.lines().filter(|line| line.contains("|o/r#")) {
        assert!(
            line.chars().count() <= 260,
            "{} {line}",
            line.chars().count()
        );
    }
    assert!(
        text.contains(&format!(
            " · thread {} · running · opened 2h",
            "s".repeat(30)
        )),
        "{text}"
    );
    let texts: Vec<String> = blocks.iter().map(rich_texts).collect();
    let title = texts
        .iter()
        .position(|text| text.starts_with("Pull requests"))
        .expect("pull requests block");
    for (offset, (_, group)) in PR_GROUPS.iter().enumerate() {
        let block = &texts[title + 1 + offset];
        assert!(block.starts_with(&format!("{group}  5")), "{block}");
        if *group != "Drafts and running checks" {
            assert_eq!(block.matches("|o/r#").count(), 5, "{block}");
        }
    }
}

fn routine_row(name: &str, state: &str, attention: bool) -> Value {
    json!({
        "name": name, "label": format!("com.x.{name}"), "source": "adopt", "state": state,
        "reason": null, "run": null, "identity": null,
        "started": "2026-11-13T09:00:00Z", "ended": "2026-11-13T09:05:00Z",
        "exit": if state == "failed" { json!(3) } else { Value::Null },
        "signal": null, "summary": "line\nbreak", "next": "2026-11-14T09:00:00Z",
        "missed": 0, "missedAt": [], "wrapped": true, "scheduleUnknown": false,
        "off": false, "late": false, "attention": attention, "settled": true,
    })
}

// it: lists routines attention first in the render and the board JSON, and shows nothing without the key
#[test]
fn lists_routines_attention_first_and_shows_nothing_without_the_key() {
    let mut value = panel_snapshot();
    let plain = board_json(&snap(&value), None).expect("json");
    assert!(plain.get("routines").is_none());
    assert!(
        !listing(&value, 100).join("\n").contains("Routines"),
        "no key, no section"
    );
    value["routines"] = json!({
        "dir": "/r", "more": 1,
        "rows": [routine_row("beta-job", "failed", true), routine_row("alpha-job", "ok", false)],
    });
    let text = listing(&value, 120).join("\n");
    let failed = text.find("beta-job").expect("failed row");
    assert!(failed < text.find("alpha-job").expect("ok row"));
    assert!(text.contains("Routines  3"), "{text}");
    assert!(
        text.contains("exit 3") && text.contains("+1 more"),
        "{text}"
    );
    assert!(text.contains("line break"), "summary is cleaned: {text}");
    let board = board_json(&snap(&value), None).expect("json");
    assert_eq!(board["routines"]["attention"], 1);
    assert_eq!(board["routines"]["more"], 1);
    assert_eq!(board["routines"]["rows"][0]["name"], "beta-job");
    assert_eq!(board["routines"]["rows"][0]["state"], "failed");
    assert_eq!(board["routines"]["rows"][1]["summary"], "line break");
    assert!(
        board["routines"]["rows"][0]["fact"]
            .as_str()
            .is_some_and(|fact| fact.contains("exit 3") && fact.contains("next "))
    );
    value["routines"] = json!({ "dir": "/r", "error": "cannot read /r:\nEACCES" });
    let failed = board_json(&snap(&value), None).expect("json");
    assert_eq!(failed["routines"]["error"], "cannot read /r: EACCES");
    assert!(
        listing(&value, 100)
            .join("\n")
            .contains("unreadable: cannot read /r: EACCES")
    );
}

// it: adds routines to the daemon snapshot only when the reader is set and has a folder
#[test]
fn adds_routines_to_the_daemon_snapshot_only_when_the_reader_is_set() {
    let Seeded { storage, _dir, .. } = seeded();
    let fleet = fleet_dir();
    let mut board = deps(
        &storage,
        spec_of(&fleet),
        Rc::new(|_| Box::pin(async { Ok(PaneStatus::Agent(AgentStatus::Idle)) })),
    );
    assert!(snapshot_of(&board).get("routines").is_none());
    board.routines = Some(std::sync::Arc::new(|| None));
    assert!(snapshot_of(&board).get("routines").is_none());
    board.routines = Some(std::sync::Arc::new(|| {
        Some(fleet::sources::routines::Routines::Failed {
            dir: "/r".into(),
            error: "cannot read /r: ENOENT".into(),
        })
    }));
    assert_eq!(
        snapshot_of(&board)["routines"]["error"],
        "cannot read /r: ENOENT"
    );
    assert!(snap(&snapshot_of(&board)).routines.is_some());
}

#[test]
fn scheduled_tasks_show_only_the_selected_history_and_keep_fleet_rows_when_routines_fail() {
    use fleet::config::schema::{CatchUp, Trigger};
    use fleet::daemon::schedules::show;
    use fleet::sources::routines::Routines;

    let Seeded { storage, _dir, .. } = seeded();
    let mut spec = spec_of(&fleet_dir());
    for agent in &mut spec.agents {
        agent.triggers.push(Trigger::Schedule {
            id: "brief".into(),
            cron: "15 8 * * 1-5".into(),
            catch_up: CatchUp::Skip,
            description: None,
        });
    }
    let mut board = deps(&storage, spec, pane_fn(Box::new(|_| Ok(PaneStatus::Gone))));
    board.recap_at = vec![9 * 60, 14 * 60];
    board.now = Some(Rc::new(now));
    board.routines = Some(std::sync::Arc::new(|| {
        Some(Routines::Failed {
            dir: "/missing".into(),
            error: "source offline".into(),
        })
    }));
    for i in 0..24 {
        tick(
            &storage,
            &format!("tick-{i}"),
            i - 24,
            Some(TickOutcome::Ok),
            Some("p1"),
        );
    }
    tick(&storage, "pending", 0, None, None);
    storage
        .record_report(
            "r1",
            "pr-recap:2026-10-16T09:00",
            &json!({"text":"ready to announce"}),
            &iso(now()),
        )
        .unwrap();
    let snapshot = snapshot_of(&board);
    assert_eq!(snapshot["scheduledTasks"].as_array().unwrap().len(), 3);
    assert_eq!(snapshot["routines"]["error"], "source offline");
    let app = board_json(&snap(&snapshot), None).unwrap();
    assert_eq!(app["scheduledTasks"], snapshot["scheduledTasks"]);
    let agent = run(show(&board, Some(&json!({"id":"agent:alpha:brief"})))).unwrap();
    assert_eq!(agent["task"]["state"], "admitted");
    assert_eq!(agent["task"]["next"], "2026-10-19T06:15:00.000Z");
    assert!(
        agent["instructions"]
            .as_str()
            .unwrap()
            .contains("reply done")
    );
    assert!(snapshot["scheduledTasks"][0].get("instructions").is_none());
    let runs = agent["history"]["runs"].as_array().unwrap();
    assert_eq!(runs.len(), 20);
    assert_eq!(runs[0]["id"], "pending");
    assert_eq!(runs[1]["id"], "tick-23");
    assert_eq!(runs[1]["session"], "p1");
    assert_eq!(
        runs[1]["durationMs"],
        Value::Null,
        "a reused pane's lifetime is not the tick's duration"
    );
    assert_eq!(agent["history"]["partial"], true);
    let sibling = run(show(&board, Some(&json!({"id":"agent:beta:brief"})))).unwrap();
    assert_eq!(sibling["history"]["runs"], json!([]));
    assert_eq!(sibling["task"]["state"], "never");
    let recap = run(show(&board, Some(&json!({"id":"recap:prs"})))).unwrap();
    assert_eq!(recap["task"]["next"], "2026-10-19T07:00:00.000Z");
    assert_eq!(recap["history"]["runs"][0]["state"], "generated");
    storage.set_paused(true).unwrap();
    let paused = run(show(&board, Some(&json!({"id":"agent:alpha:brief"})))).unwrap();
    assert_eq!(paused["task"]["state"], "paused");
    assert!(paused["task"]["next"].is_null());
    assert!(run(show(&board, Some(&json!({"id":"routine:../bogus"})))).is_err());
}

#[test]
fn schedule_history_retains_a_running_attempt_and_records_interrupted_retries() {
    let Seeded { storage, run, _dir } = seeded();
    tick(&storage, "active-tick", -30, None, None);
    storage
        .begin_session(
            "active-attempt",
            run,
            "claude",
            None,
            Some("alpha"),
            Some("active-tick"),
            None,
        )
        .unwrap();
    for i in 1..=24 {
        tick(
            &storage,
            &format!("newer-{i}"),
            i,
            Some(TickOutcome::Ok),
            Some("p1"),
        );
    }
    let history =
        fleet::schedule::History::newest(storage.schedule_ticks("alpha", "brief", 21).unwrap());
    assert_eq!(history.runs.len(), 20);
    assert_eq!(
        history
            .runs
            .iter()
            .filter(|r| r.session.as_deref() == Some("active-attempt") && r.state == "running")
            .count(),
        1
    );
    storage
        .end_session(
            "active-attempt",
            &SessionEnd {
                outcome: SessionOutcome::Interrupted,
                exit_code: None,
                tokens: None,
            },
        )
        .unwrap();
    storage
        .begin_session(
            "retry",
            run,
            "claude",
            None,
            Some("alpha"),
            Some("active-tick"),
            None,
        )
        .unwrap();
    let attempts = storage.schedule_ticks("alpha", "brief", 100).unwrap();
    assert!(
        attempts
            .iter()
            .any(|r| r.id == "active-attempt" && r.state == "interrupted" && r.ended.is_some())
    );
    assert_eq!(
        attempts
            .iter()
            .filter(|r| r.id == "retry" && r.state == "running")
            .count(),
        1
    );
    storage
        .end_session(
            "retry",
            &SessionEnd {
                outcome: SessionOutcome::Interrupted,
                exit_code: None,
                tokens: None,
            },
        )
        .unwrap();
    let ended = iso(fleet::time::now_ms() + MINUTE);
    storage
        .end_tick("active-tick", TickOutcome::Ok, Some("p1"), &ended)
        .unwrap();
    let latest = storage.schedule_ticks("alpha", "brief", 1).unwrap();
    assert_eq!(latest[0].id, "active-tick");
    assert_eq!(latest[0].state, "ok");
    let history = storage.schedule_ticks("alpha", "brief", 100).unwrap();
    assert!(history.iter().any(|r| r.session.as_deref() == Some("p1")
        && r.state == "ok"
        && r.ended.as_ref() == Some(&ended)));
    assert!(
        history
            .iter()
            .any(|r| r.id == "retry" && r.state == "interrupted")
    );
}

fn page_reader(storage: &Rc<Storage>, dir: &Path) -> BoardDeps {
    let mut board = deps(
        storage,
        spec_of(&fleet_dir()),
        pane_fn(Box::new(|_| Ok(PaneStatus::Gone))),
    );
    board.now = Some(Rc::new(now));
    board.worker = Some(fleet::daemon::board::BoardWorker::new(
        dir.join("fleet.sqlite"),
        dir.join("trust.json"),
        false,
    ));
    board
}

#[test]
fn board_pages_count_only_visible_owner_decisions() {
    let Seeded { storage, _dir, .. } = seeded();
    let board = page_reader(&storage, _dir.path());
    for (status, key) in [
        (ProposalStatus::Unknown, "unknown"),
        (ProposalStatus::Pending, "proposals"),
    ] {
        let ids: Vec<_> = (0..201).map(|i| format!("{key}-{i}")).collect();
        for id in &ids {
            storage
                .record_proposal(&NewProposal {
                    status,
                    ..proposal(id)
                })
                .unwrap();
        }
        assert_eq!(
            snapshot_of(&board)["needsYou"][key],
            json!({"items":[],"more":0})
        );
        storage
            .mark_decider(&[], &ids[100..101], &[], &iso(now()))
            .unwrap();
        let page = &snapshot_of(&board)["needsYou"][key];
        assert_eq!(page["items"][0]["id"], ids[100]);
        assert_eq!(page["more"], 0);
        storage
            .mark_decider(&[], &ids[100..200], &[], &iso(now()))
            .unwrap();
        assert_eq!(snapshot_of(&board)["needsYou"][key]["more"], 0);
        storage
            .mark_decider(&[], &ids[200..], &[], &iso(now()))
            .unwrap();
        let page = &snapshot_of(&board)["needsYou"][key];
        assert_eq!(page["items"].as_array().unwrap().len(), 100);
        assert_eq!(page["more"], 1);
        let count = storage.owner_queue(status, 0).unwrap();
        assert_eq!(count.total, 101);
        assert!(count.items.is_empty());
    }
    assert_eq!(storage.decider_proposals(300).unwrap().len(), 200);
}

#[test]
fn board_pages_count_open_and_recent_tickets_before_the_limit() {
    let Seeded { storage, _dir, .. } = seeded();
    let mut board = page_reader(&storage, _dir.path());
    let add = |id: &str, state, at| {
        storage
            .record_ticket(&new_ticket(id, id, id, state, &iso(at)))
            .unwrap();
    };
    let boundary = now() - 24 * 60 * MINUTE;
    for i in 0..99 {
        add(&format!("open-{i}"), TicketState::Waiting, boundary - 1);
    }
    add("old", TicketState::Done, boundary - 1);
    add("boundary", TicketState::Done, boundary);
    add("later", TicketState::Failed, now());
    add("last", TicketState::Skipped, now());
    let page = &snapshot_of(&board)["tickets"];
    assert_eq!(page["more"], 2);
    assert_eq!(page["items"][99]["id"], "boundary");
    add("open-99", TicketState::Waiting, now());
    add("open-100", TicketState::Waiting, now());
    let snapshot = snapshot_of(&board);
    assert_eq!(snapshot["tickets"]["items"][99]["id"], "open-99");
    assert_eq!(snapshot["tickets"]["more"], 4);
    assert_eq!(board_json(&snap(&snapshot), None).unwrap()["moreWork"], 4);
    board.now = Some(Rc::new(|| now() + 2 * 24 * 60 * MINUTE));
    let only_open = &snapshot_of(&board)["tickets"];
    assert_eq!(only_open["items"].as_array().unwrap().len(), 100);
    assert_eq!(only_open["more"], 1);
}

#[test]
fn projects_unopened_tickets_and_configured_agents() {
    let mut value = panel_snapshot();
    value["agents"][0]["project"] = json!("no-threads");
    let url = "https://linear.app/acme/issue/ENG-18/help";
    value["tickets"] = json!({"items":[{"id":"i18","identifier":"ENG-18","project":"empty","title":"Help",
        "state":"queued","url":url}],"more":0});
    let board = board_json(&snap(&value), None).unwrap();
    assert_eq!(board["agents"][0]["project"], "no-threads");
    let topic = board["stages"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|s| s["topics"].as_array().unwrap())
        .find(|t| t["workId"] == "ticket:i18")
        .unwrap();
    assert_eq!(topic["ticket"]["url"], url);
    value["tickets"]["items"][0]["url"] = json!("https://linear.app/acme/settings");
    let invalid = board_json(&snap(&value), None).unwrap();
    let retained = invalid["stages"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|s| s["topics"].as_array().unwrap())
        .find(|t| t["workId"] == "ticket:i18")
        .unwrap();
    assert_eq!(retained["ticket"]["title"], "Help");
    assert!(retained["ticket"]["url"].is_null());
}

#[test]
fn reports_the_current_question_recipient_without_private_text() {
    let Seeded { storage, _dir, .. } = seeded();
    for (id, parent) in [("root", None), ("child", Some("root"))] {
        storage.record_thread(&new_thread(id, id, parent)).unwrap();
        storage
            .set_thread_state(id, ThreadState::Working, &ThreadFields::default())
            .unwrap();
    }
    let question = NewQuestion {
        id: "private-q".into(),
        from: QuestionFrom::Thread("child".into()),
        project: Some("p1".into()),
        chain: "child".into(),
        digest: "q".into(),
        session_id: None,
        text: "private question content".into(),
        options: vec![],
        created_at: iso(real_now()),
    };
    storage.ask_question(&question, true, false).unwrap();
    let lookup = || {
        let raw = live_board(&storage);
        let board = board_json(&snap(&raw), None).unwrap();
        let topics = board["stages"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|s| s["topics"].as_array().unwrap());
        topics
            .into_iter()
            .find(|t| t["workId"] == "thread:root")
            .unwrap()
            .clone()
    };
    let subject = lookup();
    assert_eq!(subject["nextActor"]["actor"], "coordinator");
    assert!(!subject.to_string().contains("private question content"));
    storage
        .escalate_question("private-q", "Public question", None, &iso(real_now()))
        .unwrap();
    assert_eq!(lookup()["nextActor"]["actor"], "owner");
    storage
        .answer_question_by(
            "private-q",
            &QuestionAnswer {
                key: None,
                text: Some("ok".into()),
                at: iso(real_now()),
            },
            "owner",
        )
        .unwrap();
    assert_eq!(lookup()["nextActor"]["actor"], "unknown");
}

#[test]
fn names_ci_only_for_a_fresh_observation_of_the_threads_own_pr() {
    use fleet::storage::db::{PrState, ThreadPr};
    let Seeded { storage, _dir, .. } = seeded();
    storage
        .record_thread(&new_thread("ci", "ci", None))
        .unwrap();
    storage
        .prepare_thread("ci", Some(("fix-7", "main")))
        .unwrap();
    storage
        .set_thread_state("ci", ThreadState::Working, &ThreadFields::default())
        .unwrap();
    storage
        .set_thread_pr(
            "ci",
            Some(&ThreadPr {
                number: 7,
                url: "https://github.com/o/r/pull/7".into(),
                state: PrState::Open,
                waiting: Some("checks running".into()),
            }),
        )
        .unwrap();
    let mut board = deps(
        &storage,
        spec_of(&fleet_dir()),
        pane_fn(Box::new(|_| Ok(PaneStatus::Gone))),
    );
    board.now = Some(Rc::new(now));
    let slot: PrSlot = Rc::default();
    board.prs = Some(PrFeed {
        slot: slot.clone(),
        channel: None,
    });
    let mut node = pr_node(7);
    node["commits"]["nodes"][0]["commit"]["statusCheckRollup"]["state"] = json!("PENDING");
    let data = json!({
        "data": {
            "viewer": { "login": "tonours" },
            "search": {
                "issueCount": 1,
                "pageInfo": { "hasNextPage": false, "endCursor": null },
                "nodes": [node],
            },
        }
    });
    let mut read = PrRead {
        read_at: now() - MINUTE,
        total: 1,
        prs: parse_search(&data.to_string()).unwrap().prs,
        requests: None,
        watched: vec![],
    };
    let actor = |r: &PrRead| {
        slot.replace(Some(r.clone()));
        thread_json(&snapshot_of(&board), "ci")["nextActor"]["actor"].clone()
    };
    assert_eq!(actor(&read), "ci");
    storage
        .observe_ci(
            "ci",
            "o/r#7",
            &read.prs[0].head,
            fleet::storage::db::CiChecks::Failed,
            &iso(now()),
        )
        .unwrap();
    assert_eq!(
        actor(&read),
        Value::Null,
        "a newer worker observation supersedes pending CI"
    );
    read.read_at = now() - 30 * MINUTE;
    assert_eq!(actor(&read), Value::Null);
    read.read_at = now();
    read.prs[0].url = "https://github.com/other/r/pull/7".into();
    assert_eq!(actor(&read), Value::Null);
}

// it: (no TS counterpart) a merged PR leaves GitHub's list, its title stays in the events of its thread
#[test]
fn the_pr_of_a_thread_has_the_last_title_that_its_events_tell() {
    use fleet::storage::db::{EventChanges, EventKind, NewEvent, PrState, ThreadPr};
    let Seeded { storage, _dir, .. } = seeded();
    for (id, number) in [("merged", Some(7)), ("untold", Some(8)), ("plain", None)] {
        storage.record_thread(&new_thread(id, id, None)).unwrap();
        storage.prepare_thread(id, Some((id, "main"))).unwrap();
        storage
            .set_thread_state(id, ThreadState::Working, &ThreadFields::default())
            .unwrap();
        let pr = number.map(|number| ThreadPr {
            number,
            url: format!("https://github.com/o/r/pull/{number}"),
            state: PrState::Merged,
            waiting: None,
        });
        storage.set_thread_pr(id, pr.as_ref()).unwrap();
    }
    for (minutes, kind, thread, body) in [
        (
            50,
            EventKind::Red,
            "merged",
            json!({ "number": 7, "title": "First words" }),
        ),
        (
            40,
            EventKind::Feedback,
            "merged",
            json!({ "number": 7, "title": "Sharpen the rights" }),
        ),
        // What came later tells another title: a ticket, another PR, or none.
        (
            30,
            EventKind::Ticket,
            "merged",
            json!({ "identifier": "ENG-12", "title": "Log in" }),
        ),
        (
            20,
            EventKind::Red,
            "merged",
            json!({ "number": 9, "title": "Another PR" }),
        ),
        (
            10,
            EventKind::Red,
            "merged",
            json!({ "number": 7, "title": "" }),
        ),
        (
            10,
            EventKind::Red,
            "plain",
            json!({ "number": 7, "title": "Sharpen the rights" }),
        ),
    ] {
        let event = NewEvent {
            kind,
            subject: format!("{thread}:{minutes}"),
            body,
            thread: Some(thread.into()),
        };
        storage
            .apply_events(
                &EventChanges {
                    events: vec![event],
                    ..EventChanges::default()
                },
                &iso(now() - minutes * MINUTE),
            )
            .unwrap();
    }
    let mut board = deps(
        &storage,
        spec_of(&fleet_dir()),
        pane_fn(Box::new(|_| Ok(PaneStatus::Gone))),
    );
    board.now = Some(Rc::new(now));
    let snapshot = snapshot_of(&board);
    assert_eq!(
        thread_json(&snapshot, "merged")["pr"]["title"],
        "Sharpen the rights"
    );
    assert_eq!(thread_json(&snapshot, "untold")["pr"].get("title"), None);
    assert_eq!(thread_json(&snapshot, "plain")["pr"], Value::Null);
}

// it: (no TS counterpart) the end of a PR has its last title and names no thread
#[test]
fn a_pr_renamed_before_its_merge_keeps_its_last_title() {
    use fleet::storage::db::{EventChanges, EventKind, NewEvent, PrState, ThreadPr};
    let Seeded { storage, _dir, .. } = seeded();
    for (id, repo) in [("renamed", "o/r"), ("elsewhere", "o/other")] {
        storage.record_thread(&new_thread(id, id, None)).unwrap();
        storage.prepare_thread(id, Some((id, "main"))).unwrap();
        storage
            .set_thread_state(id, ThreadState::Working, &ThreadFields::default())
            .unwrap();
        let pr = ThreadPr {
            number: 7,
            url: format!("https://github.com/{repo}/pull/7"),
            state: PrState::Merged,
            waiting: None,
        };
        storage.set_thread_pr(id, Some(&pr)).unwrap();
    }
    for (minutes, kind, repo, thread, title) in [
        (30, EventKind::Red, "o/r", Some("renamed"), "First"),
        (30, EventKind::Red, "o/other", Some("elsewhere"), "Another"),
        // No event tells the new title before the last one.
        (10, EventKind::Ended, "o/r", None, "Second"),
    ] {
        let event = NewEvent {
            kind,
            subject: format!("{repo}#7"),
            body: json!({ "repo": repo, "number": 7, "title": title }),
            thread: thread.map(str::to_string),
        };
        storage
            .apply_events(
                &EventChanges {
                    events: vec![event],
                    ..EventChanges::default()
                },
                &iso(real_now() - minutes * MINUTE),
            )
            .unwrap();
    }
    let raw = live_board(&storage);
    assert_eq!(thread_json(&raw, "renamed")["pr"]["title"], "Second");
    // The same number in another repository is another PR.
    assert_eq!(thread_json(&raw, "elsewhere")["pr"]["title"], "Another");
}

// it: (no TS counterpart) a new title makes no event: while GitHub lists a PR as the owner's, the last poll has it
#[test]
fn a_pr_renamed_while_it_is_open_has_its_new_title() {
    use fleet::storage::db::{EventChanges, EventKind, NewEvent, OwnerPr, PrState, ThreadPr};
    let Seeded { storage, _dir, .. } = seeded();
    for (id, repo, number) in [
        ("renamed", "o/r", 7),
        // The remote of a checkout can write the address in another case than GitHub.
        ("cased", "O/R", 7),
        // It was open before Fleet watched the repository: no event names it.
        ("untold", "o/r", 8),
        // The PR of someone else, with the same number in another repository.
        ("elsewhere", "o/other", 7),
    ] {
        storage.record_thread(&new_thread(id, id, None)).unwrap();
        storage.prepare_thread(id, Some((id, "main"))).unwrap();
        storage
            .set_thread_state(id, ThreadState::Working, &ThreadFields::default())
            .unwrap();
        let pr = ThreadPr {
            number,
            url: format!("https://github.com/{repo}/pull/{number}"),
            state: PrState::Open,
            waiting: None,
        };
        storage.set_thread_pr(id, Some(&pr)).unwrap();
    }
    let event = |kind, repo: &str, thread: Option<&str>, title: &str| NewEvent {
        kind,
        subject: format!("{repo}#7"),
        body: json!({ "repo": repo, "number": 7, "title": title }),
        thread: thread.map(str::to_string),
    };
    let listed = |number, title: &str| OwnerPr {
        repo: "o/r".into(),
        number,
        url: format!("https://github.com/o/r/pull/{number}"),
        title: title.into(),
        draft: false,
        ready: false,
        red: None,
        conflict: None,
        seen: vec![],
        review: None,
    };
    let poll = |prs, events, gone, minutes| {
        let changes = EventChanges {
            prs,
            events,
            gone,
            ..EventChanges::default()
        };
        let at = iso(real_now() - minutes * MINUTE);
        storage.apply_events(&changes, &at).unwrap();
        let raw = live_board(&storage);
        ["renamed", "cased", "untold", "elsewhere"].map(|id| {
            let title = &thread_json(&raw, id)["pr"]["title"];
            title.as_str().unwrap_or("none").to_string()
        })
    };
    let told = vec![
        event(EventKind::Red, "o/r", Some("renamed"), "First"),
        event(EventKind::Red, "o/r", Some("cased"), "First"),
        event(EventKind::Red, "o/other", Some("elsewhere"), "Another"),
    ];
    assert_eq!(
        poll(
            vec![listed(7, "First"), listed(8, "Quiet")],
            told,
            vec![],
            30
        ),
        ["First", "First", "Quiet", "Another"]
    );
    assert_eq!(
        poll(
            vec![listed(7, "Second"), listed(8, "Quiet")],
            vec![],
            vec![],
            20
        ),
        ["Second", "Second", "Quiet", "Another"]
    );
    // It leaves the list with its last title.
    let end = event(EventKind::Ended, "o/r", None, "Second");
    assert_eq!(
        poll(vec![], vec![end], vec![("o/r".into(), 7)], 10)[0],
        "Second"
    );
}

// it: (no TS counterpart) one word of GitHub gives the checks or the review of a thread, so its fact ends with one of them
#[test]
fn a_thread_tells_its_checks_or_its_review_and_never_both() {
    use fleet::storage::db::{PrState, ThreadPr};
    let Seeded { storage, _dir, .. } = seeded();
    // Every word of `waiting_of`, and the end of the fact of a thread that says something else.
    let words = [
        ("checks running", " · checks running"),
        ("checks failed", " · checks failed"),
        ("draft", ""),
        ("awaiting review", " · review awaiting"),
        ("changes requested", " · review changes-requested"),
        ("approved, waiting for a merge", " · review approved"),
    ];
    for (number, (waiting, _)) in (1..).zip(words) {
        let id = format!("t-{number}");
        storage.record_thread(&new_thread(&id, &id, None)).unwrap();
        storage.prepare_thread(&id, Some((&id, "main"))).unwrap();
        storage
            .set_thread_state(&id, ThreadState::Blocked, &ThreadFields::default())
            .unwrap();
        let pr = ThreadPr {
            number,
            url: format!("https://github.com/o/r/pull/{number}"),
            state: PrState::Open,
            waiting: Some(waiting.into()),
        };
        storage.set_thread_pr(&id, Some(&pr)).unwrap();
    }
    let board = board_json(&snap(&live_board(&storage)), None).expect("json");
    for (number, (waiting, end)) in (1..).zip(words) {
        let fact = member_json(&board, &format!("t-{number}"))["fact"].clone();
        assert_eq!(fact, format!("le chief décide{end}"), "{waiting}");
    }
}

// it: adds the live relay to each thread row, kept and recent ones too, none without one or once stopped
#[test]
fn thread_rows_carry_the_live_relay() {
    use fleet::storage::db::{NewThread, RelayPhase, RelayRecord};
    run(async {
        let fake = platform::fake_herdr();
        let wrapper = herdr_wrapper(&fake);
        let setup = Setup::with_fleet(fleet_dir_with(&wrapper.path().join("herdr")));
        std::fs::create_dir_all(setup.data_dir()).unwrap();
        let storage = open_storage(setup.data_dir().join("fleet.sqlite")).unwrap();
        for id in ["t1", "t2", "t3", "t4", "t5"] {
            storage
                .record_thread(&NewThread {
                    id: id.into(),
                    project: "p1".into(),
                    slug: format!("s-{id}"),
                    repo: None,
                    dir: format!("/d/{id}"),
                    task: "do it".into(),
                    created_by: "owner".into(),
                    kind: None,
                    parent: None,
                    model: None,
                    effort: None,
                    harness: None,
                    profile: None,
                    done_when: None,
                })
                .unwrap();
        }
        let mut live = RelayRecord::new("t1", "fable", "sonnet", "anthropic");
        storage.create_relay(&live).unwrap();
        live.phase = RelayPhase::Judging;
        live.runs = 2;
        storage.put_relay(&live, RelayPhase::Planning).unwrap();
        let mut stopped = RelayRecord::new("t2", "fable", "sonnet", "anthropic");
        storage.create_relay(&stopped).unwrap();
        stopped.phase = RelayPhase::Stopped;
        storage.put_relay(&stopped, RelayPhase::Planning).unwrap();
        for (id, kept) in [("t4", Some("dirty")), ("t5", None)] {
            storage
                .set_thread_state(id, ThreadState::Working, &ThreadFields::default())
                .unwrap();
            let mut relay = RelayRecord::new(id, "fable", "sonnet", "anthropic");
            storage.create_relay(&relay).unwrap();
            relay.phase = RelayPhase::Amending;
            relay.runs = 3;
            storage.put_relay(&relay, RelayPhase::Planning).unwrap();
            storage
                .resolve_thread(
                    id,
                    &Resolved {
                        resolution: ThreadResolution::Merged,
                        head: None,
                        kept: kept.map(str::to_string),
                    },
                )
                .unwrap();
        }
        storage.close().unwrap();
        let daemon = start_daemon(setup.options()).await.expect("start");
        let reply = call(&setup.socket(), json!({ "method": "board" })).await;
        let rows = reply["result"]["threads"]["items"]
            .as_array()
            .expect("rows");
        let relay =
            |id: &str| rows.iter().find(|row| row["id"] == id).expect("row")["relay"].clone();
        assert_eq!(
            relay("t1"),
            json!({"phase": "judging", "runs": 2, "runCap": 6})
        );
        assert_eq!(relay("t2"), Value::Null);
        assert_eq!(relay("t3"), Value::Null);
        let amending = json!({"phase": "amending", "runs": 3, "runCap": 6});
        let in_list = |list: &Value, id: &str| {
            list.as_array()
                .expect("rows")
                .iter()
                .find(|row| row["id"] == id)
                .unwrap_or_else(|| panic!("{id} in {list}"))["relay"]
                .clone()
        };
        let result = &reply["result"];
        assert_eq!(
            in_list(&result["needsYou"]["kept"]["items"], "t4"),
            amending
        );
        assert_eq!(in_list(&result["recent"]["items"], "t5"), amending);
        daemon.stop().await.expect("stop");
    });
}

// it: keeps the keys of the board feed the herdr mod reads, pinned by a fixture the mod's own test loads too
#[test]
fn board_feed_keeps_the_shape_pinned_by_the_shared_fixture() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/board-feed.json");
    let text = std::fs::read_to_string(path).expect("fixture");
    let pinned: Value = serde_json::from_str(&text).expect("fixture json");
    let keys = |value: &Value| -> Vec<String> {
        let mut keys: Vec<String> = value.as_object().expect("object").keys().cloned().collect();
        keys.sort();
        keys
    };
    let skeleton = |board: &Value| {
        let mut top = keys(board);
        top.retain(|key| !["scheduledTasks", "routines", "prs"].contains(&key.as_str()));
        let mut topics = BTreeSet::new();
        let mut members = BTreeSet::new();
        let mut questions = BTreeSet::new();
        for stage in board["stages"].as_array().expect("stages") {
            for topic in stage["topics"].as_array().expect("topics") {
                topics.insert(keys(topic));
                for member in topic["members"].as_array().expect("members") {
                    members.insert(keys(member));
                }
                for decision in topic["decisions"].as_array().expect("decisions") {
                    if decision["kind"] == "question" {
                        questions.insert(keys(decision));
                    }
                }
            }
        }
        (top, topics, members, questions)
    };
    let board = board_json(&snap(&panel_snapshot()), None).expect("json");
    assert_eq!(pinned["version"], board["version"]);
    assert_eq!(skeleton(&board), skeleton(&pinned));
}

#[test]
fn board_worker_refuses_in_place_schema_version_skew_between_snapshots() {
    let Seeded { storage, _dir, .. } = seeded();
    let board = page_reader(&storage, _dir.path());
    // First snapshot opens and caches the read/maint connections on the worker.
    assert!(
        run(async { board_snapshot(&board).await })
            .expect("first snapshot")
            .is_object()
    );
    // Bump user_version in place (same inode) from a separate connection.
    let db_path = _dir.path().join("fleet.sqlite");
    let raw = rusqlite::Connection::open(&db_path).expect("raw open");
    raw.execute_batch("PRAGMA user_version = 999")
        .expect("bump user_version");
    drop(raw);
    let err = run(async { board_snapshot(&board).await })
        .expect_err("reused worker connection must reject schema skew");
    assert!(
        err.message().contains("read-only schema 999, expected"),
        "expected schema skew error, got: {}",
        err.message()
    );
}
