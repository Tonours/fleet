//! Port of `test/interruptions.test.ts`. `Herdr` and `Storage` are concrete
//! types, so the TS mocks become a `herdr` shell stub (notifications land in
//! a file; a `down` file makes it fail, a `hold` file makes it wait) and
//! triggers on the database. Two differences follow: the stub records the
//! sound only when it is not the default `request`, as the TS mock does, and
//! the body the stub sees carries the leading space `Herdr` adds to a body
//! that starts with `-`, which the stub strips. The `Proxy` whose
//! `interruptingProposals` throws a plain `Error` has no Rust counterpart.

mod common;
#[path = "common/fixtures.rs"]
mod fixtures;
#[path = "common/platform.rs"]
mod platform;

use common::database::open_storage;
use common::support::{Setup, call, run};
use common::{FleetFixture, agent_file, files, temp_dir, write_fleet};
use fixtures::{bound_herdr, raw_rows, storage_error};
use fleet::config::schema::{HarnessKind, HarnessProfile};
use fleet::daemon::daemon::{DaemonOneShotResult, OneShotRequest, start_daemon};
use fleet::daemon::interruptions::{
    Interruptions, InterruptionsOptions, SpendOptions, create_interruptions, waiting_for_owner,
};
use fleet::daemon::panes::{PanePromptResult, PaneRequest, PaneStartResult, PaneStatus};
use fleet::daemon::socket::CallError;
use fleet::harness::transcripts::{Budget, Homes};
use fleet::platform::notify::Sender;
use fleet::runtime::AgentStatus;
use fleet::runtime::herdr::{HerdrOptions, create_herdr};
use fleet::storage::db::{
    EventChanges, EventKind, NewAsk, NewEvent, NewProposal, NewQuestion, NewReview, NewThread,
    NewTicket, PaneFields, PrState, ProposalDecision, ProposalStatus, QuestionAnswer, QuestionFrom,
    RejectReason, ReviewState, Storage, ThreadFields, ThreadPr, ThreadState, TicketPatch,
    TicketState,
};
use fleet::time::iso_string;
use platform::{fake_herdr, install_fake_harness, wait_for};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;
use tempfile::TempDir;

const MINUTE: i64 = 60_000;

fn now() -> i64 {
    fleet::time::parse_ms("2026-10-17T10:00:00.000Z").expect("time")
}

fn iso(ms: i64) -> String {
    iso_string(ms)
}

struct Seeded {
    storage: Rc<Storage>,
    path: PathBuf,
    _dir: TempDir,
}

fn seeded() -> Seeded {
    let dir = temp_dir();
    let path = dir.path().join("fleet.sqlite");
    let storage = Rc::new(open_storage(&path).expect("open"));
    let (run, _) = storage.begin_run(1).expect("run");
    storage
        .begin_session("shot", run.id, "claude", None, Some("alpha"), None, None)
        .expect("session");
    for id in ["ex", "ex2", "ex3"] {
        storage
            .begin_session(
                id,
                run.id,
                "claude",
                Some(&PaneFields {
                    agent_name: id.to_string(),
                    cwd: "/tmp".to_string(),
                    thread: None,
                }),
                Some("chief"),
                None,
                None,
            )
            .expect("session");
    }
    Seeded {
        storage,
        path,
        _dir: dir,
    }
}

fn proposal(id: &str) -> NewProposal {
    NewProposal {
        id: id.to_string(),
        agent: "alpha".to_string(),
        project: None,
        chain: "c".to_string(),
        digest: id.to_string(),
        session_id: "shot".to_string(),
        tool: "fake.post".to_string(),
        args: json!({}),
        summary: format!("post {id}"),
        preconditions: Vec::new(),
        status: ProposalStatus::Pending,
        created_at: iso(now() - 23 * 60 * MINUTE),
        expires_at: iso(now() + 30 * MINUTE),
        decision: None,
    }
}

fn expiring(id: &str, expires_at: i64) -> NewProposal {
    NewProposal {
        expires_at: iso(expires_at),
        ..proposal(id)
    }
}

fn decision(reason: Option<RejectReason>) -> ProposalDecision {
    ProposalDecision {
        at: iso(now()),
        via: "cli".to_string(),
        reason,
        note: None,
    }
}

fn question(id: &str, session: Option<&str>, created_at: i64, text: &str) -> NewQuestion {
    let agent = match session {
        Some("shot") | None => "alpha",
        Some(_) => "chief",
    };
    NewQuestion {
        id: id.to_string(),
        from: QuestionFrom::Agent(agent.to_string()),
        project: None,
        chain: id.to_string(),
        digest: id.to_string(),
        session_id: session.map(str::to_string),
        text: text.to_string(),
        options: Vec::new(),
        created_at: iso(created_at),
    }
}

fn asked(id: &str, session: Option<&str>, created_at: i64) -> NewQuestion {
    question(id, session, created_at, &format!("may I {id}?"))
}

fn ended(storage: &Storage, id: &str, status: &str) {
    storage
        .record_proposal(&NewProposal {
            status: ProposalStatus::Approved,
            decision: Some(decision(None)),
            ..proposal(id)
        })
        .expect("proposal");
    storage.begin_effect(id).expect("begin effect");
    let fields = match status {
        "done" => fleet::storage::db::EffectFields {
            external_ref: Some("fake:1".to_string()),
            failure: None,
        },
        "failed" => fleet::storage::db::EffectFields {
            external_ref: None,
            failure: Some("refused".to_string()),
        },
        _ => fleet::storage::db::EffectFields::default(),
    };
    let end = match status {
        "done" => fleet::storage::db::EffectEnd::Done,
        "failed" => fleet::storage::db::EffectEnd::Failed,
        _ => fleet::storage::db::EffectEnd::Unknown,
    };
    storage
        .end_effect(id, end, &fields, &iso(now()))
        .expect("end effect");
}

/// A `herdr` stub for `notification show <title> --body <body> --sound <s>`.
struct Notifier {
    binary: PathBuf,
    dir: TempDir,
}

fn notifier() -> Notifier {
    let dir = temp_dir();
    let binary = dir.path().join("herdr");
    let d = dir.path().display();
    fs::write(
        &binary,
        format!(
            r#"#!/bin/sh
printf 'x\n' >> '{d}/started'
while [ -f '{d}/hold' ]; do sleep 0.02; done
if [ -s '{d}/code' ]; then printf '{{"error":{{"code":"%s","message":"down"}}}}' "$(cat '{d}/code')" >&2; exit 1; fi
if [ -s '{d}/down' ]; then printf '{{"error":{{"code":"stub","message":"%s"}}}}' "$(cat '{d}/down')" >&2; exit 1; fi
printf '%s\t%s\t%s\n' "$3" "$5" "$7" >> '{d}/shown'
"#
        ),
    )
    .expect("write stub");
    fs::set_permissions(&binary, fs::Permissions::from_mode(0o755)).expect("chmod");
    Notifier { binary, dir }
}

impl Notifier {
    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn down(&self, message: Option<&str>) {
        match message {
            Some(message) => fs::write(self.path("down"), message).expect("write down"),
            None => {
                let _ = fs::remove_file(self.path("down"));
            }
        }
    }

    fn hold(&self, on: bool) {
        if on {
            fs::write(self.path("hold"), "").expect("write hold");
        } else {
            let _ = fs::remove_file(self.path("hold"));
        }
    }

    fn started(&self) -> usize {
        fs::read_to_string(self.path("started")).map_or(0, |text| text.lines().count())
    }

    /// `{ title, body }`, plus `sound` unless it is the default.
    fn shown(&self) -> Vec<Value> {
        fs::read_to_string(self.path("shown"))
            .unwrap_or_default()
            .lines()
            .map(|line| {
                let mut parts = line.splitn(3, '\t');
                let title = parts.next().unwrap_or_default();
                let body = parts.next().unwrap_or_default();
                let sound = parts.next().unwrap_or_default();
                let body = body.strip_prefix(' ').unwrap_or(body);
                let mut entry = json!({"title": title, "body": body});
                if sound != "request" {
                    entry["sound"] = json!(sound);
                }
                entry
            })
            .collect()
    }
}

#[derive(Clone)]
enum State {
    Status(AgentStatus),
    Gone,
    Failed(CallError),
}

struct Rig {
    notifier: Notifier,
    lines: Rc<RefCell<Vec<String>>>,
    fatal: Rc<RefCell<Vec<String>>>,
    states: Rc<RefCell<HashMap<String, State>>>,
    clock: Rc<Cell<i64>>,
    calls: Rc<Cell<usize>>,
    interruptions: Rc<Interruptions>,
}

fn rig(storage: &Rc<Storage>) -> Rig {
    rig_with(storage, None)
}

fn rig_with(storage: &Rc<Storage>, sweep_ms: Option<u64>) -> Rig {
    rig_configured(storage, sweep_ms, None)
}

fn rig_configured(storage: &Rc<Storage>, sweep_ms: Option<u64>, native: Option<PathBuf>) -> Rig {
    rig_full(storage, sweep_ms, native, None)
}

fn rig_full(
    storage: &Rc<Storage>,
    sweep_ms: Option<u64>,
    native: Option<PathBuf>,
    spend: Option<SpendOptions>,
) -> Rig {
    let notifier = notifier();
    let lines = Rc::new(RefCell::new(Vec::<String>::new()));
    let fatal = Rc::new(RefCell::new(Vec::<String>::new()));
    let states = Rc::new(RefCell::new(HashMap::<String, State>::new()));
    let clock = Rc::new(Cell::new(now()));
    let calls = Rc::new(Cell::new(0_usize));
    let mut herdr = create_herdr(HerdrOptions {
        binary: notifier.binary.to_string_lossy().into_owned(),
        session: None,
        env: Vec::new(),
    });
    if let Some(binary) = native {
        herdr = herdr.with_native_notifier(Sender::Helper(binary));
    }
    let interruptions = create_interruptions(InterruptionsOptions {
        storage: Rc::clone(storage),
        herdr: Rc::new(herdr),
        pane_state: {
            let states = Rc::clone(&states);
            Rc::new(move |id: &str| {
                let state = states
                    .borrow()
                    .get(id)
                    .cloned()
                    .unwrap_or(State::Status(AgentStatus::Idle));
                Box::pin(async move {
                    match state {
                        State::Status(status) => Ok(PaneStatus::Agent(status)),
                        State::Gone => Ok(PaneStatus::Gone),
                        State::Failed(error) => Err(error),
                    }
                })
            })
        },
        log: {
            let lines = Rc::clone(&lines);
            Rc::new(move |line| lines.borrow_mut().push(line.to_string()))
        },
        on_fatal: {
            let fatal = Rc::clone(&fatal);
            Rc::new(move |error| fatal.borrow_mut().push(error.message().to_string()))
        },
        sweep_ms,
        now: {
            let clock = Rc::clone(&clock);
            let calls = Rc::clone(&calls);
            Some(Rc::new(move || {
                calls.set(calls.get() + 1);
                clock.get()
            }))
        },
        spend,
        has_interlocutor: false,
    });
    Rig {
        notifier,
        lines,
        fatal,
        states,
        clock,
        calls,
        interruptions,
    }
}

impl Rig {
    fn set(&self, id: &str, state: State) {
        self.states.borrow_mut().insert(id.to_string(), state);
    }

    fn lines(&self) -> Vec<String> {
        self.lines.borrow().clone()
    }
}

fn entry(title: &str, body: &str) -> Value {
    json!({"title": title, "body": body})
}

fn interrupted(storage: &Storage, key: &str) -> bool {
    storage.interrupted(key).expect("interrupted")
}

fn sql(path: &Path, statement: &str) {
    rusqlite::Connection::open(path)
        .expect("open")
        .execute_batch(statement)
        .expect("sql");
}

fn thread(storage: &Storage, id: &str, slug: &str, parent: Option<&str>) {
    storage
        .record_thread(&NewThread {
            id: id.to_string(),
            project: "p1".to_string(),
            slug: slug.to_string(),
            repo: Some("/r".to_string()),
            dir: format!("/d/{id}"),
            task: "t".to_string(),
            created_by: "owner".to_string(),
            kind: None,
            parent: parent.map(str::to_string),
            model: None,
            effort: None,
            harness: None,
            profile: None,
            done_when: None,
        })
        .expect("thread");
}

fn ticket(storage: &Storage, id: &str, title: &str, state: TicketState, root: Option<&str>) {
    storage
        .record_ticket(&NewTicket {
            id: id.to_string(),
            identifier: id.to_uppercase(),
            team: "ENG".to_string(),
            team_id: "team".to_string(),
            project: "app".to_string(),
            title: title.to_string(),
            url: format!("https://linear.app/t/issue/{id}"),
            state,
            seen_updated_at: iso(now()),
            note: Some("needs you".to_string()),
            created_at: iso(now()),
        })
        .expect("ticket");
    storage
        .set_ticket(
            id,
            &TicketPatch {
                thread: Some(root.map(str::to_string)),
                ..TicketPatch::default()
            },
            &iso(now()),
        )
        .expect("link");
}

fn escalate(storage: &Storage, id: &str, text: &str) {
    assert!(
        storage
            .escalate_question(id, text, Some("yes"), &iso(now()))
            .expect("escalate")
    );
}

fn ask_escalated(storage: &Storage, new: &NewQuestion, text: &str) {
    storage.record_question(new).expect("question");
    escalate(storage, &new.id, text);
}

fn thread_asked(id: &str, thread: &str, created_at: i64) -> NewQuestion {
    NewQuestion {
        from: QuestionFrom::Thread(thread.to_string()),
        ..asked(id, None, created_at)
    }
}

#[test]
fn notifies_an_escalated_question_once_with_its_escalation_text() {
    run(async {
        let seeded = seeded();
        let storage = &seeded.storage;
        ask_escalated(
            storage,
            &asked("Q1", Some("ex"), now() - 5 * MINUTE),
            "Ship\nit, really?",
        );
        let rig = rig(storage);
        rig.interruptions.sweep().await;
        rig.interruptions.sweep().await;
        assert_eq!(
            rig.notifier.shown(),
            vec![entry("fleet: question for you · chief", "Ship it, really?")]
        );
        assert!(interrupted(storage, "question:Q1"));
        assert_eq!(rig.lines(), Vec::<String>::new());
    });
}

#[test]
fn notifies_a_reminded_plan_question_once_more_and_never_again() {
    run(async {
        let seeded = seeded();
        let storage = &seeded.storage;
        storage
            .ask_question(&asked("Q1", Some("ex"), now() - 5 * MINUTE), false, true)
            .expect("plan question");
        escalate(storage, "Q1", "Approve the plan?");
        let rig = rig(storage);
        rig.interruptions.sweep().await;
        assert_eq!(rig.notifier.shown().len(), 1);
        storage
            .remind_plan_questions(&iso(now()), &iso(now()))
            .expect("remind");
        rig.interruptions.sweep().await;
        rig.interruptions.sweep().await;
        assert_eq!(
            rig.notifier.shown()[1],
            entry("fleet: still waiting for you · chief", "Approve the plan?")
        );
        assert_eq!(rig.notifier.shown().len(), 2);
        assert!(interrupted(storage, "reminder:Q1"));
    });
}

#[test]
fn names_the_topic_of_an_escalated_question_from_its_ticket_its_root_thread_or_its_agent() {
    run(async {
        let seeded = seeded();
        let storage = &seeded.storage;
        thread(storage, "t1", "login", None);
        thread(storage, "r1", "billing", None);
        thread(storage, "w1", "billing-api", Some("r1"));
        thread(storage, "r2", "search", None);
        thread(storage, "w2", "search-ui", Some("r2"));
        ticket(
            storage,
            "eng-1",
            &"x".repeat(70),
            TicketState::Queued,
            Some("t1"),
        );
        ticket(
            storage,
            "eng-2",
            "Search it",
            TicketState::Queued,
            Some("r2"),
        );
        ask_escalated(
            storage,
            &thread_asked("Q1", "t1", now() - 5 * MINUTE),
            "one",
        );
        ask_escalated(
            storage,
            &thread_asked("Q2", "w1", now() - 4 * MINUTE),
            "two",
        );
        ask_escalated(
            storage,
            &thread_asked("Q3", "w2", now() - 3 * MINUTE),
            "three",
        );
        ask_escalated(
            storage,
            &asked("Q4", Some("shot"), now() - 2 * MINUTE),
            "four",
        );
        let rig = rig(storage);
        rig.interruptions.sweep().await;
        assert_eq!(
            rig.notifier.shown(),
            vec![
                entry(
                    &format!("fleet: question for you · ENG-1 {}", "x".repeat(60)),
                    "one"
                ),
                entry("fleet: question for you · billing", "two"),
                entry("fleet: question for you · ENG-2 Search it", "three"),
                entry("fleet: question for you · alpha", "four"),
            ]
        );
    });
}

#[test]
fn names_an_orphan_workers_question_by_its_own_thread_not_its_resolved_coordinators() {
    run(async {
        let seeded = seeded();
        let storage = &seeded.storage;
        thread(storage, "r1", "billing", None);
        thread(storage, "w1", "billing-api", Some("r1"));
        thread(storage, "r2", "search", None);
        thread(storage, "w2", "search-ui", Some("r2"));
        storage
            .set_thread_state("r2", ThreadState::Resolved, &ThreadFields::default())
            .expect("resolve");
        ask_escalated(
            storage,
            &thread_asked("Q1", "w1", now() - 4 * MINUTE),
            "one",
        );
        ask_escalated(
            storage,
            &thread_asked("Q2", "w2", now() - 3 * MINUTE),
            "two",
        );
        let rig = rig(storage);
        rig.interruptions.sweep().await;
        assert_eq!(
            rig.notifier.shown(),
            vec![
                entry("fleet: question for you · billing", "one"),
                entry("fleet: question for you · search-ui", "two"),
            ]
        );
    });
}

#[test]
fn notifies_nothing_else_for_an_owner_who_is_not_asked_anything() {
    run(async {
        let seeded = seeded();
        let storage = &seeded.storage;
        let record = |proposal: NewProposal| {
            storage.record_proposal(&proposal).expect("proposal");
        };
        record(proposal("EXPIRING"));
        record(expiring("EDGE", now() + 60 * MINUTE));
        ended(storage, "UNSURE", "unknown");
        storage
            .record_review(&NewReview {
                id: "o/r#3@a".to_string(),
                repo: "o/r".to_string(),
                number: 3,
                head: "a".repeat(40),
                url: "https://github.com/o/r/pull/3".to_string(),
                title: "Fix it".to_string(),
                author: Some("alice".to_string()),
                state: ReviewState::Reviewed,
                note: None,
                seen_at: iso(now()),
                ended_at: None,
            })
            .expect("review");
        ticket(storage, "eng-1", "Fix it", TicketState::Trust, None);
        let rig = rig(storage);
        rig.interruptions.sweep().await;
        rig.clock.set(now() + 60 * MINUTE);
        rig.interruptions.sweep().await;
        rig.clock.set(now() + 24 * 60 * MINUTE);
        rig.interruptions.sweep().await;
        assert_eq!(rig.notifier.shown(), Vec::<Value>::new());
        assert_eq!(rig.notifier.started(), 0);
        assert_eq!(rig.fatal.borrow().len(), 0);
        assert_eq!(rig.lines(), Vec::<String>::new());
    });
}

#[test]
fn still_reports_since_when_a_pane_is_blocked_without_notifying() {
    run(async {
        let seeded = seeded();
        let rig = rig(&seeded.storage);
        rig.set("ex", State::Status(AgentStatus::Blocked));
        rig.set("ex2", State::Status(AgentStatus::Working));
        rig.interruptions.sweep().await;
        rig.clock.set(now() + 4 * MINUTE);
        rig.interruptions.sweep().await;
        assert_eq!(rig.interruptions.blocked_since("ex"), Some(now()));
        assert_eq!(rig.interruptions.blocked_since("ex2"), None);
        rig.set("ex", State::Status(AgentStatus::Idle));
        rig.interruptions.sweep().await;
        assert_eq!(rig.interruptions.blocked_since("ex"), None);
        rig.set("ex", State::Status(AgentStatus::Blocked));
        rig.interruptions.sweep().await;
        assert_eq!(
            rig.interruptions.blocked_since("ex"),
            Some(now() + 4 * MINUTE)
        );
        rig.set("ex", State::Gone);
        rig.interruptions.sweep().await;
        assert_eq!(rig.interruptions.blocked_since("ex"), None);
        assert_eq!(rig.notifier.started(), 0);
    });
}

#[test]
fn notifies_a_withdrawn_question_again_when_it_is_asked_and_escalated_again() {
    run(async {
        let seeded = seeded();
        let storage = &seeded.storage;
        let rig = rig(storage);
        ask_escalated(storage, &asked("Q1", Some("ex"), now()), "first");
        rig.interruptions.sweep().await;
        assert!(interrupted(storage, "question:Q1"));
        assert!(storage.withdraw_question("Q1").expect("withdraw"));
        storage
            .ask_question(&asked("Q1", Some("ex"), now()), false, false)
            .expect("reopen");
        assert!(!interrupted(storage, "question:Q1"));
        rig.interruptions.sweep().await;
        assert_eq!(rig.notifier.shown().len(), 1);
        escalate(storage, "Q1", "second");
        rig.interruptions.sweep().await;
        assert_eq!(
            rig.notifier.shown(),
            vec![
                entry("fleet: question for you · chief", "first"),
                entry("fleet: question for you · chief", "second")
            ]
        );
    });
}

// it: retries what herdr could not show at the next sweep, with one log line per sweep
#[test]
fn retries_what_herdr_could_not_show_at_the_next_sweep_with_one_log_line_per_sweep() {
    run(async {
        let seeded = seeded();
        let storage = &seeded.storage;
        ask_escalated(storage, &asked("Q1", Some("ex"), now() - 2 * MINUTE), "u1");
        ask_escalated(storage, &asked("Q2", Some("ex"), now() - MINUTE), "u2");
        let rig = rig(storage);
        rig.notifier.down(Some("herdr server is not running"));
        rig.interruptions.sweep().await;
        rig.interruptions.sweep().await;
        let line = "interruptions: 2 not shown, retried next sweep: herdr server is not running";
        assert_eq!(rig.lines(), vec![line.to_string(), line.to_string()]);
        rig.notifier.down(None);
        rig.interruptions.sweep().await;
        rig.interruptions.sweep().await;
        let bodies: Vec<Value> = rig
            .notifier
            .shown()
            .iter()
            .map(|shown| shown["body"].clone())
            .collect();
        assert_eq!(bodies.len(), 1);
        assert!(bodies[0].as_str().unwrap().contains("u1"));
        assert!(bodies[0].as_str().unwrap().contains("u2"));
        assert!(interrupted(storage, "question:Q1"));
        assert!(interrupted(storage, "question:Q2"));
    });
}

// it: sends a storage error to the fatal path once and stops sweeping
#[test]
fn sends_a_storage_error_to_the_fatal_path_once_and_stops_sweeping() {
    run(async {
        let seeded = seeded();
        let storage = &seeded.storage;
        ask_escalated(storage, &asked("Q1", Some("ex"), now() - 2 * MINUTE), "u1");
        ask_escalated(storage, &asked("Q2", Some("ex"), now() - MINUTE), "u2");
        // The TS proxy throws from `recordInterruption`; a trigger aborts
        // that insert here.
        sql(
            &seeded.path,
            "CREATE TRIGGER no_interruptions BEFORE INSERT ON interruptions BEGIN SELECT RAISE(ABORT, 'disk I/O error'); END;",
        );
        let rig = rig(storage);
        rig.interruptions.sweep().await;
        rig.interruptions.sweep().await;
        assert_eq!(rig.fatal.borrow().len(), 1);
        assert_eq!(rig.notifier.shown().len(), 1);
    });
}

// it: sends a storage error from a pane state to the fatal path and logs any other failure of a sweep
#[test]
fn sends_a_storage_error_from_a_pane_state_to_the_fatal_path_and_logs_any_other_failure_of_a_sweep()
{
    run(async {
        let seeded = seeded();
        let storage = &seeded.storage;
        let broken = rig(storage);
        broken.set("ex", State::Failed(storage_error()));
        broken.interruptions.sweep().await;
        assert_eq!(broken.fatal.borrow().len(), 1);
        // not ported: the proxy whose `interruptingProposals` throws a plain
        // `Error` (logged as `interruptions: bad row`); every failure of a
        // `Storage` method is a `StorageError` here.
        ask_escalated(storage, &asked("Q1", Some("ex"), now() - MINUTE), "u1");
        let thrown = rig(storage);
        thrown.notifier.down(Some("exit 2"));
        thrown.interruptions.sweep().await;
        assert_eq!(
            thrown.lines(),
            vec!["interruptions: 1 not shown, retried next sweep: exit 2".to_string()]
        );
    });
}

#[test]
fn shows_no_thread_ready_pr_any_more() {
    run(async {
        let seeded = seeded();
        let storage = &seeded.storage;
        thread(storage, "t1", "s-t1", None);
        storage
            .prepare_thread("t1", Some(("fleet/t1", "origin/main")))
            .expect("prepare");
        storage
            .set_thread_state("t1", ThreadState::Sleeping, &ThreadFields::default())
            .expect("state");
        storage
            .set_thread_pr(
                "t1",
                Some(&ThreadPr {
                    number: 7,
                    url: "https://example.test/t1/pull/7".to_string(),
                    state: PrState::Open,
                    waiting: Some("awaiting review".to_string()),
                }),
            )
            .expect("pr");
        storage
            .set_thread_ready("t1", Some(&"a".repeat(40)))
            .expect("ready");
        let rig = rig(storage);
        rig.interruptions.sweep().await;
        assert_eq!(rig.notifier.shown(), Vec::<Value>::new());
    });
}

#[test]
fn notifies_a_question_unanswered_for_15_min_once_unless_it_is_older_than_a_day() {
    run(async {
        let seeded = seeded();
        let storage = &seeded.storage;
        storage
            .record_question(&asked("Q1", Some("ex"), now() - 14 * MINUTE))
            .expect("question");
        storage
            .record_question(&asked("OLD", None, now() - 25 * 60 * MINUTE))
            .expect("question");
        let rig = rig(storage);
        rig.interruptions.sweep().await;
        assert_eq!(rig.notifier.shown(), Vec::<Value>::new());
        rig.clock.set(now() + MINUTE);
        rig.interruptions.sweep().await;
        rig.interruptions.sweep().await;
        assert_eq!(
            rig.notifier.shown(),
            vec![entry("fleet: question for you · chief", "may I Q1?")]
        );
        assert!(interrupted(storage, "question:Q1"));
    });
}

#[test]
fn notifies_a_thread_pane_idle_30_min_while_its_thread_works_and_closes_it_when_it_stops() {
    run(async {
        let seeded = seeded();
        let storage = &seeded.storage;
        let run_id = storage.session("ex").expect("read").expect("ex").run_id;
        for id in ["t1", "t2", "t3"] {
            thread(storage, id, &format!("s-{id}"), None);
            storage
                .begin_session(
                    &format!("p-{id}"),
                    run_id,
                    "claude",
                    Some(&PaneFields {
                        agent_name: id.to_string(),
                        cwd: "/tmp".to_string(),
                        thread: Some(id.to_string()),
                    }),
                    None,
                    None,
                    None,
                )
                .expect("session");
        }
        for id in ["t1", "t3"] {
            storage
                .set_thread_state(id, ThreadState::Working, &ThreadFields::default())
                .expect("state");
        }
        storage
            .set_thread_state("t2", ThreadState::Sleeping, &ThreadFields::default())
            .expect("state");
        // Fleet itself wakes the agent of an order.
        let database = seeded._dir.path().join("fleet.sqlite");
        common::orders::carry(&database, "o1", "t3", "/repo", "feat/t3");
        let rig = rig(storage);
        for id in ["ex", "p-t1", "p-t2", "p-t3"] {
            rig.set(id, State::Status(AgentStatus::Idle));
        }
        rig.interruptions.sweep().await;
        rig.clock.set(now() + 29 * MINUTE);
        rig.interruptions.sweep().await;
        assert_eq!(rig.notifier.shown(), Vec::<Value>::new());
        rig.clock.set(now() + 30 * MINUTE);
        rig.interruptions.sweep().await;
        rig.interruptions.sweep().await;
        assert_eq!(
            rig.notifier.shown(),
            vec![json!({
                "title": "fleet: thread idle · t1",
                "body": "Idle for over 30 min while its thread is working",
            })]
        );
        let open = storage.open_events().expect("events");
        assert_eq!(open.len(), 1);
        assert_eq!(open[0].subject, "p-t1");
        assert_eq!(open[0].body["why"], json!("idle"));
        assert_eq!(rig.interruptions.blocked_since("p-t1"), None);
        storage
            .set_thread_state("t1", ThreadState::Sleeping, &ThreadFields::default())
            .expect("state");
        rig.set("p-t1", State::Failed(CallError::other("herdr down")));
        rig.interruptions.sweep().await;
        let closed = storage.event(&open[0].id).expect("event").expect("row");
        assert_eq!(closed.outcome.as_deref(), Some("No longer idle"));
        rig.clock.set(now() + 40 * MINUTE);
        rig.interruptions.sweep().await;
        assert!(storage.open_events().expect("events").is_empty());
    });
}

#[test]
fn notifies_a_pane_blocked_over_5_min_once_and_closes_it_only_when_seen_unblocked() {
    run(async {
        let seeded = seeded();
        let storage = &seeded.storage;
        let rig = rig(storage);
        rig.set("ex", State::Status(AgentStatus::Blocked));
        rig.interruptions.sweep().await;
        rig.clock.set(now() + 4 * MINUTE);
        rig.interruptions.sweep().await;
        assert_eq!(rig.notifier.shown(), Vec::<Value>::new());
        rig.clock.set(now() + 5 * MINUTE);
        rig.interruptions.sweep().await;
        rig.interruptions.sweep().await;
        let blocked = json!({
            "title": "fleet: pane blocked · ex",
            "body": "Blocked for over 5 min",
        });
        assert_eq!(rig.notifier.shown(), vec![blocked.clone()]);
        let restarted = rig_with(storage, None);
        restarted.set("ex", State::Failed(CallError::other("herdr down")));
        restarted.interruptions.sweep().await;
        restarted.set("ex", State::Status(AgentStatus::Blocked));
        restarted.clock.set(now() + 20 * MINUTE);
        restarted.interruptions.sweep().await;
        restarted.interruptions.sweep().await;
        let open = storage.open_events().expect("events");
        assert_eq!(open.len(), 1);
        assert_eq!(open[0].subject, "ex");
        assert_eq!(restarted.notifier.shown(), Vec::<Value>::new());
        restarted.set("ex", State::Status(AgentStatus::Idle));
        restarted.interruptions.sweep().await;
        let closed = storage.event(&open[0].id).expect("event").expect("row");
        assert_eq!(closed.outcome.as_deref(), Some("Unblocked"));
        rig.set("ex", State::Status(AgentStatus::Idle));
        rig.set("ex2", State::Status(AgentStatus::Blocked));
        rig.clock.set(now() + 30 * MINUTE);
        rig.interruptions.sweep().await;
        rig.clock.set(now() + 36 * MINUTE);
        rig.interruptions.sweep().await;
        let open = storage.open_events().expect("events");
        assert_eq!(open.len(), 1);
        storage
            .end_session(
                "ex2",
                &fleet::storage::db::SessionEnd {
                    outcome: fleet::storage::db::SessionOutcome::Ok,
                    exit_code: None,
                    tokens: None,
                },
            )
            .expect("end");
        rig.interruptions.sweep().await;
        let closed = storage.event(&open[0].id).expect("event").expect("row");
        assert_eq!(
            (closed.subject.as_str(), closed.outcome.as_deref()),
            ("ex2", Some("Session ended"))
        );
    });
}

#[test]
fn notifies_a_failed_thread_and_a_stuck_ticket_once_and_closes_them_when_they_move() {
    run(async {
        let seeded = seeded();
        let storage = &seeded.storage;
        thread(storage, "t1", "s-t1", None);
        storage
            .set_thread_state(
                "t1",
                ThreadState::Failed,
                &ThreadFields {
                    session_id: None,
                    error: Some("pane died".to_string()),
                },
            )
            .expect("fail");
        ticket(storage, "eng-2", "Broken", TicketState::Failed, None);
        ticket(storage, "eng-3", "Slow", TicketState::Starting, None);
        storage
            .set_ticket(
                "eng-3",
                &TicketPatch {
                    starting_at: Some(Some(iso(now() - 9 * MINUTE))),
                    ..TicketPatch::default()
                },
                &iso(now()),
            )
            .expect("starting");
        let rig = rig(storage);
        rig.interruptions.sweep().await;
        assert_eq!(
            rig.notifier.shown(),
            vec![
                entry("fleet: thread failed · s-t1", "pane died"),
                entry("fleet: ticket failed · ENG-2", "Broken"),
            ]
        );
        rig.clock.set(now() + MINUTE);
        rig.interruptions.sweep().await;
        assert_eq!(
            rig.notifier.shown()[2..].to_vec(),
            vec![entry("fleet: ticket starting · ENG-3", "Slow")]
        );
        let ids: HashMap<String, String> = storage
            .open_events()
            .expect("open")
            .into_iter()
            .map(|event| (event.subject, event.id))
            .collect();
        storage
            .set_thread_state("t1", ThreadState::Working, &ThreadFields::default())
            .expect("relaunch");
        storage
            .set_ticket(
                "eng-2",
                &TicketPatch {
                    state: Some(TicketState::Queued),
                    ..TicketPatch::default()
                },
                &iso(now()),
            )
            .expect("queue");
        rig.interruptions.sweep().await;
        let outcomes: Vec<(String, Option<String>)> = ["t1", "eng-2", "eng-3"]
            .iter()
            .map(|subject| {
                let row = storage.event(&ids[*subject]).expect("event").expect("row");
                (subject.to_string(), row.outcome)
            })
            .collect();
        assert_eq!(
            outcomes,
            vec![
                ("t1".to_string(), Some("Thread working".to_string())),
                ("eng-2".to_string(), Some("Ticket queued".to_string())),
                ("eng-3".to_string(), None),
            ]
        );
        assert_eq!(rig.notifier.shown().len(), 3);
    });
}

#[test]
fn shows_each_owner_event_once_with_ended_ones_born_closed() {
    run(async {
        let seeded = seeded();
        let storage = &seeded.storage;
        let mut pr = json!({
            "repo": "o/r",
            "number": 7,
            "url": "https://github.com/o/r/pull/7",
            "title": "Fix it",
            "branch": "fix",
            "head": "a".repeat(40),
        });
        let mut ended = pr.clone();
        ended["merged"] = json!(true);
        pr["remarks"] = json!(2);
        let added = storage
            .apply_events(
                &EventChanges {
                    events: vec![
                        NewEvent {
                            kind: EventKind::Ready,
                            subject: "o/r#7".to_string(),
                            body: pr,
                            thread: None,
                        },
                        NewEvent {
                            kind: EventKind::Ended,
                            subject: "o/r#7".to_string(),
                            body: ended,
                            thread: None,
                        },
                    ],
                    ..EventChanges::default()
                },
                &iso(now()),
            )
            .expect("events");
        assert_eq!(added.len(), 2);
        let rig = rig(storage);
        rig.interruptions.sweep().await;
        rig.interruptions.sweep().await;
        let shown = rig.notifier.shown();
        assert_eq!(shown.len(), 1);
        assert_eq!(shown[0]["title"], "fleet: 2 updates");
        assert_eq!(shown[0]["sound"], "done");
        assert!(
            shown[0]["body"]
                .as_str()
                .unwrap()
                .contains("ready for review · 2 remarks to read: Fix it")
        );
        assert!(shown[0]["body"].as_str().unwrap().contains("merged"));
        assert!(interrupted(storage, &format!("event:{}", added[1])));
        assert!(interrupted(storage, &format!("event:{}", added[0])));
        assert!(
            storage
                .event(&added[1])
                .expect("event")
                .expect("row")
                .closed_at
                .is_some()
        );
    });
}

#[test]
fn grouping_preserves_distinct_repositories_and_request_sound_wins() {
    run(async {
        let seeded = seeded();
        let storage = &seeded.storage;
        let mut events = Vec::new();
        for (repo, kind) in [
            ("o/r", EventKind::Ready),
            ("o/r", EventKind::Red),
            ("other/r", EventKind::Ready),
        ] {
            events.push(NewEvent {kind,subject:format!("{repo}#7"),thread:None,body:json!({"repo":repo,"number":7,"title":"Example","url":"https://github.com/o/r/pull/7"})});
        }
        let ids = storage
            .apply_events(
                &EventChanges {
                    events,
                    ..EventChanges::default()
                },
                &iso(now()),
            )
            .unwrap();
        let rig = rig(storage);
        rig.interruptions.sweep().await;
        let shown = rig.notifier.shown();
        assert_eq!(shown.len(), 2);
        assert_eq!(shown[0]["title"], "fleet: 2 updates");
        // The test notifier omits the default Request sound.
        assert!(shown[0]["sound"].is_null());
        assert_eq!(shown[1]["sound"], "done");
        for id in ids {
            assert!(interrupted(storage, &format!("event:{id}")));
        }
        rig.interruptions.sweep().await;
        assert_eq!(rig.notifier.shown().len(), 2);
    });
}

// it: notifies once for an approval already closed, preserving reviewer, head and URL
#[test]
fn notifies_an_approval_once() {
    run(async {
        let seeded = seeded();
        let storage = &seeded.storage;
        storage.apply_events(&EventChanges {
            events: vec![NewEvent { kind: EventKind::Approved, subject: "o/r#7".into(), thread: None,
                body: json!({"repo":"o/r","number":7,"url":"https://github.com/o/r/pull/7","reviewer":"colleague","head":"a".repeat(40)}),
            }], ..EventChanges::default()
        }, &iso(now())).unwrap();
        let rig = rig(storage);
        rig.interruptions.sweep().await;
        rig.interruptions.sweep().await;
        let shown = rig.notifier.shown();
        assert_eq!(shown.len(), 1);
        assert_eq!(shown[0]["title"], "fleet: PR #7 · o/r approved");
        assert!(shown[0]["body"].as_str().unwrap().contains(&"a".repeat(40)));
        assert!(shown[0]["body"].as_str().unwrap().contains("colleague"));
        assert!(
            shown[0]["body"]
                .as_str()
                .unwrap()
                .contains("https://github.com/o/r/pull/7")
        );
    });
}

// it: still interrupts while paused, with a body on one line cut at 200 characters
#[test]
fn still_interrupts_while_paused_with_a_body_on_one_line_cut_at_200_characters() {
    run(async {
        let seeded = seeded();
        let storage = &seeded.storage;
        storage.set_paused(true).expect("pause");
        let text = format!("-first\nsec\u{0}ond\u{1b} {}", "é".repeat(300));
        ask_escalated(
            storage,
            &question("Q1", Some("ex"), now() - 5 * MINUTE, "plain"),
            &text,
        );
        let rig = rig(storage);
        rig.interruptions.sweep().await;
        assert_eq!(
            rig.notifier.shown(),
            vec![entry(
                "fleet: question for you · chief",
                &format!("-first sec ond {}", "é".repeat(185))
            )]
        );
        assert!(interrupted(storage, "question:Q1"));
    });
}

// it: never overlaps a sweep, sweeps on a timer from the start and stops after the sweep in flight
#[test]
fn never_overlaps_a_sweep_sweeps_on_a_timer_from_the_start_and_stops_after_the_sweep_in_flight() {
    run(async {
        let seeded = seeded();
        let storage = &seeded.storage;
        ask_escalated(storage, &asked("Q1", Some("ex"), now()), "u1");
        let rig = rig_with(storage, Some(10));
        rig.notifier.hold(true);
        rig.interruptions.start();
        let again = {
            let interruptions = Rc::clone(&rig.interruptions);
            tokio::task::spawn_local(async move { interruptions.sweep().await })
        };
        wait_for(|| rig.notifier.started() == 1, 10_000).await;
        let done = Rc::new(Cell::new(false));
        let stopped = {
            let interruptions = Rc::clone(&rig.interruptions);
            let done = Rc::clone(&done);
            tokio::task::spawn_local(async move {
                interruptions.stop().await;
                done.set(true);
            })
        };
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(
            (done.get(), rig.notifier.started(), rig.calls.get()),
            (false, 1, 1)
        );
        rig.notifier.hold(false);
        stopped.await.expect("stop");
        again.await.expect("sweep");
        assert!(interrupted(storage, "question:Q1"));
        let after = rig.calls.get();
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(rig.calls.get(), after);
    });
}

// it: runs repeated sweeps on its timer while started
#[test]
fn runs_repeated_sweeps_on_its_timer_while_started() {
    run(async {
        let seeded = seeded();
        let rig = rig_with(&seeded.storage, Some(5));
        rig.interruptions.start();
        wait_for(|| rig.calls.get() >= 3, 10_000).await;
        rig.interruptions.stop().await;
        let after = rig.calls.get();
        tokio::time::sleep(Duration::from_millis(30)).await;
        assert_eq!(rig.calls.get(), after);
    });
}

struct Live {
    daemon: Rc<fleet::daemon::daemon::Daemon>,
    setup: Setup,
    id: String,
    _keep: (TempDir, TempDir),
}

async fn daemon_with_pane(fake: &platform::FakeHerdr) -> Live {
    let harness_dir = temp_dir();
    let harness = install_fake_harness(harness_dir.path());
    let herdr = bound_herdr(&fake.binary, &fake.dir);
    let fleet = write_fleet(FleetFixture {
        toml: Some(format!(
            "timezone = \"Europe/Paris\"\n[binaries]\nnode = \"{}\"\nherdr = \"{}\"\nclaude = \"{}\"\n",
            platform::node_path().display(),
            herdr.display(),
            harness.display()
        )),
        agents: files(&[(
            "alpha.md",
            &agent_file("harness:\n  kind: claude", "reply done"),
        )]),
        projects: None,
    });
    let setup = Setup::with_fleet(fleet);
    let mut options = setup.options();
    options.log = Some(Rc::new(|_| {}));
    options.interrupt_sweep_ms = Some(50);
    let daemon = Rc::new(start_daemon(options).await.expect("start"));
    let cwd = temp_dir();
    let started = daemon
        .start_pane_session(PaneRequest {
            label: Default::default(),
            name: "ex".to_string(),
            harness: claude("m1"),
            cwd: cwd.path().to_string_lossy().into_owned(),
            timeout_ms: None,
            agent: None,
            thread: None,
        })
        .await
        .expect("start pane");
    let PaneStartResult::Started { session_id } = started else {
        panic!("no pane session: {started:?}");
    };
    Live {
        daemon,
        setup,
        id: session_id,
        _keep: (harness_dir, cwd),
    }
}

fn claude(model: &str) -> HarnessProfile {
    HarnessProfile {
        kind: HarnessKind::Claude,
        model: Some(model.to_string()),
        args: Some(Vec::new()),
        context_limit: None,
    }
}

fn notification_calls(fake: &platform::FakeHerdr) -> usize {
    fake.calls()
        .iter()
        .filter(|call| call.iter().any(|arg| arg.contains("notification")))
        .count()
}

#[test]
fn shows_nothing_for_a_one_shot_its_question_an_open_ask_a_working_blocked_or_idle_pane_then_one_notification_for_an_escalated_question()
 {
    run(async {
        let fake = fake_herdr();
        let live = daemon_with_pane(&fake).await;
        let daemon = &live.daemon;
        let id = live.id.clone();
        let cwd = temp_dir();
        let shot = daemon
            .run_one_shot(OneShotRequest {
                label: Default::default(),
                ask: None,
                harness: claude("m1"),
                prompt: "reply done".to_string(),
                cwd: cwd.path().to_string_lossy().into_owned(),
                timeout_ms: 10_000,
                agent: Some("alpha".to_string()),
                chain: None,
                stack: None,
            })
            .await
            .expect("one-shot");
        let side = open_storage(live.setup.data_dir().join("fleet.sqlite")).expect("open");
        let current = fleet::time::now_ms();
        let hour_ago = current - 60 * MINUTE;
        side.record_proposal(&NewProposal {
            session_id: id.clone(),
            created_at: iso(current),
            expires_at: iso(current + 24 * 60 * MINUTE),
            ..proposal("FAR")
        })
        .expect("proposal");
        let DaemonOneShotResult::Done {
            session_id: Some(shot_session),
            ..
        } = shot
        else {
            panic!("no one-shot session: {shot:?}");
        };
        side.record_question(&asked("FROM-SHOT", Some(&shot_session), current))
            .expect("question");
        side.record_ask(&NewAsk {
            id: "ASK".to_string(),
            from: "alpha".to_string(),
            to: "alpha".to_string(),
            chain: "ASK".to_string(),
            stack: vec!["alpha".to_string()],
            request: "look".to_string(),
            session_id: id.clone(),
            created_at: iso(hour_ago),
            deadline_at: iso(current + 60 * MINUTE),
        })
        .expect("ask");
        daemon
            .prompt_pane_session(&id, "work 300", 5000, true)
            .await
            .expect("prompt");
        tokio::time::sleep(Duration::from_millis(600)).await;
        assert_eq!(notification_calls(&fake), 0);
        assert_eq!(
            daemon
                .prompt_pane_session(&id, "block", 5000, true)
                .await
                .expect("prompt"),
            PanePromptResult::Settled {
                status: AgentStatus::Blocked
            }
        );
        tokio::time::sleep(Duration::from_millis(600)).await;
        assert_eq!(notification_calls(&fake), 0);
        assert!(
            side.escalate_question("FROM-SHOT", "Go ahead?", None, &iso(current))
                .expect("escalate")
        );
        wait_for(|| fake.notifications().len() == 1, 10_000).await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        let notifications = fake.notifications();
        assert_eq!(notifications.len(), 1);
        assert_eq!(notifications[0]["title"], "fleet: question for you · chief");
        assert_eq!(notifications[0]["sound"], "request");
        assert_eq!(notifications[0]["body"], "Go ahead?");
        assert_eq!(notification_calls(&fake), 1);
        daemon.end_pane_session(&id).await.expect("end");
        side.close().expect("close");
        daemon.stop().await.expect("stop");
    });
}

// it: interrupts while paused and stops after the sweep in flight, recording what it showed before storage closes
#[test]
fn interrupts_while_paused_and_stops_after_the_sweep_in_flight_recording_what_it_showed_before_storage_closes()
 {
    run(async {
        let fake = fake_herdr();
        let live = daemon_with_pane(&fake).await;
        let daemon = Rc::clone(&live.daemon);
        let id = live.id.clone();
        fake.set("hold-notification", &json!(""));
        daemon
            .prompt_pane_session(&id, "block", 5000, true)
            .await
            .expect("prompt");
        call(&daemon.socket_path, json!({"method": "pause"})).await;
        let side = open_storage(live.setup.data_dir().join("fleet.sqlite")).expect("open");
        ask_escalated(&side, &asked("Q1", None, now()), "Go ahead?");
        side.close().expect("close");
        wait_for(|| notification_calls(&fake) == 1, 10_000).await;
        let stopped = Rc::new(Cell::new(false));
        let stopping = {
            let daemon = Rc::clone(&daemon);
            let stopped = Rc::clone(&stopped);
            tokio::task::spawn_local(async move {
                daemon.stop().await.expect("stop");
                stopped.set(true);
            })
        };
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(!stopped.get());
        fake.clear("hold-notification");
        stopping.await.expect("stopping");
        let rows = raw_rows(&live.setup.data_dir(), "SELECT key FROM interruptions", &[]);
        let paused = raw_rows(
            &live.setup.data_dir(),
            "SELECT paused FROM fleet_state",
            &[],
        );
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["key"], "question:Q1");
        assert_eq!(paused.len(), 1);
        assert_eq!(paused[0]["paused"], json!(1));
        assert_eq!(fake.notifications().len(), 1);
    });
}

const HOUR: i64 = 60 * MINUTE;

fn pane_span(seeded: &Seeded, thread: &str, id: &str, start: i64, end: Option<i64>) {
    let run_id = seeded
        .storage
        .session("ex")
        .expect("read")
        .expect("ex")
        .run_id;
    seeded
        .storage
        .begin_session(
            id,
            run_id,
            "claude",
            Some(&PaneFields {
                agent_name: id.to_string(),
                cwd: "/tmp".to_string(),
                thread: Some(thread.to_string()),
            }),
            None,
            None,
            None,
        )
        .expect("session");
    let ended = end.map_or("NULL".to_string(), |end| format!("'{}'", iso(end)));
    sql(
        &seeded.path,
        &format!(
            "UPDATE sessions SET started_at = '{}', ended_at = {ended} WHERE id = '{id}'",
            iso(start)
        ),
    );
}

fn budget_thread(seeded: &Seeded, id: &str, state: ThreadState) {
    thread(&seeded.storage, id, &format!("s-{id}"), None);
    seeded
        .storage
        .set_thread_state(id, state, &ThreadFields::default())
        .expect("state");
    sql(
        &seeded.path,
        &format!(
            "UPDATE threads SET created_at = '{}' WHERE id = '{id}'",
            iso(now() - 10 * HOUR)
        ),
    );
}

fn budget_events(storage: &Storage) -> Vec<fleet::storage::db::OwnerEvent> {
    storage
        .open_events()
        .expect("events")
        .into_iter()
        .filter(|event| event.kind == EventKind::Budget)
        .collect()
}

#[test]
fn raises_one_budget_event_once_a_thread_has_run_panes_for_4_hours() {
    run(async {
        let seeded = seeded();
        let storage = &seeded.storage;
        budget_thread(&seeded, "t1", ThreadState::Working);
        pane_span(
            &seeded,
            "t1",
            "b1",
            now() - 3 * HOUR,
            Some(now() - 2 * HOUR),
        );
        pane_span(&seeded, "t1", "b2", now() - 2 * HOUR, None);
        let rig = rig(storage);
        rig.interruptions.sweep().await;
        assert!(budget_events(storage).is_empty());
        rig.clock.set(now() + 59 * MINUTE);
        rig.interruptions.sweep().await;
        assert!(budget_events(storage).is_empty());
        rig.clock.set(now() + HOUR);
        rig.interruptions.sweep().await;
        rig.interruptions.sweep().await;
        let open = budget_events(storage);
        assert_eq!(open.len(), 1);
        assert_eq!(open[0].subject, "t1");
        assert_eq!(open[0].body["slug"], json!("s-t1"));
        assert_eq!(open[0].body["hours"], json!(4));
        assert!(rig.notifier.shown().contains(&entry(
            "fleet: thread over budget · s-t1",
            "Its panes have run for over 4 h"
        )));
        storage
            .set_thread_state("t1", ThreadState::Resolved, &ThreadFields::default())
            .expect("resolve");
        rig.interruptions.sweep().await;
        let closed = storage.event(&open[0].id).expect("event").expect("row");
        assert_eq!(closed.outcome.as_deref(), Some("Thread resolved"));
        rig.interruptions.sweep().await;
        assert!(budget_events(storage).is_empty());
    });
}

#[test]
fn raises_no_budget_event_for_a_discussion() {
    run(async {
        let seeded = seeded();
        let storage = &seeded.storage;
        budget_thread(&seeded, "t1", ThreadState::Working);
        sql(
            &seeded.path,
            "UPDATE threads SET kind = 'discussion' WHERE id = 't1'",
        );
        pane_span(&seeded, "t1", "b1", now() - 5 * HOUR, None);
        let rig = rig(storage);
        rig.interruptions.sweep().await;
        assert!(budget_events(storage).is_empty());
    });
}

#[test]
fn waits_4_more_hours_of_pane_time_after_an_extend_and_a_restart() {
    run(async {
        let seeded = seeded();
        let storage = &seeded.storage;
        budget_thread(&seeded, "t1", ThreadState::Working);
        pane_span(
            &seeded,
            "t1",
            "old",
            now() - 9 * HOUR,
            Some(now() - 6 * HOUR),
        );
        pane_span(&seeded, "t1", "live", now() - 5 * HOUR, None);
        let rig_a = rig(storage);
        rig_a.interruptions.sweep().await;
        let first = budget_events(storage);
        assert_eq!(first.len(), 1);
        storage
            .set_budget_from("t1", &iso(now()))
            .expect("budget from");
        storage
            .apply_events(
                &EventChanges {
                    closes: vec![(first[0].id.clone(), "Extended".to_string())],
                    ..EventChanges::default()
                },
                &iso(now()),
            )
            .expect("close");
        let again = Rc::new(Storage::open(&seeded.path).expect("reopen"));
        let rig_b = rig(&again);
        rig_b.clock.set(now() + 3 * HOUR + 59 * MINUTE);
        rig_b.interruptions.sweep().await;
        assert!(budget_events(&again).is_empty());
        rig_b.clock.set(now() + 4 * HOUR);
        rig_b.interruptions.sweep().await;
        assert_eq!(budget_events(&again).len(), 1);
    });
}

#[test]
fn a_group_is_retried_after_display_if_its_atomic_acknowledgement_fails() {
    run(async {
        let seeded = seeded();
        let storage = &seeded.storage;
        let ids = storage
            .apply_events(
                &EventChanges {
                    events: [EventKind::Ready, EventKind::Red]
                        .into_iter()
                        .map(|kind| NewEvent {
                            kind,
                            subject: "o/r#7".into(),
                            thread: None,
                            body: json!({"repo":"o/r","number":7,"title":"Example"}),
                        })
                        .collect(),
                    ..EventChanges::default()
                },
                &iso(now()),
            )
            .unwrap();
        sql(
            &seeded.path,
            &format!(
                "CREATE TRIGGER abort_group_ack BEFORE INSERT ON interruptions WHEN NEW.key='event:{}' BEGIN SELECT RAISE(ABORT,'test ack failure'); END",
                ids[1]
            ),
        );
        let first = rig(storage);
        first.interruptions.sweep().await;
        assert_eq!(first.notifier.shown().len(), 1);
        assert_eq!(first.fatal.borrow().len(), 1);
        for id in &ids {
            assert!(!interrupted(storage, &format!("event:{id}")));
        }
        sql(&seeded.path, "DROP TRIGGER abort_group_ack");
        let restarted = rig(storage);
        assert!(restarted.fatal.borrow().is_empty());
        restarted.interruptions.sweep().await;
        assert_eq!(restarted.notifier.shown().len(), 1);
        for id in &ids {
            assert!(interrupted(storage, &format!("event:{id}")));
        }
        restarted.interruptions.sweep().await;
        assert_eq!(restarted.notifier.shown().len(), 1);
    });
}

#[test]
fn native_headings_keep_subjects_with_separators_and_acknowledge_only_successful_sends() {
    run(async {
        let seeded = seeded();
        let storage = &seeded.storage;
        thread(storage, "native-thread", "équipe · API", None);
        ask_escalated(
            storage,
            &thread_asked("NATIVE-Q", "native-thread", now() - MINUTE),
            "Choose A or B?",
        );
        let native = seeded._dir.path().join("native");
        fs::write(
            &native,
            "#!/bin/sh\nprintf '%s\\0' \"$@\" > \"$0.log\"\nexit 6\n",
        )
        .expect("write native recorder");
        fs::set_permissions(&native, fs::Permissions::from_mode(0o755)).expect("chmod");
        let rig = rig_configured(storage, None, Some(native.clone()));
        rig.interruptions.sweep().await;
        assert!(!interrupted(storage, "question:NATIVE-Q"));
        assert!(rig.notifier.shown().is_empty());
        fs::write(
            &native,
            "#!/bin/sh\nprintf '%s\\0' \"$@\" > \"$0.log\"\nexit 0\n",
        )
        .expect("working recorder");
        rig.interruptions.sweep().await;
        rig.interruptions.sweep().await;
        assert!(interrupted(storage, "question:NATIVE-Q"));
        let bytes = fs::read(native.with_extension("log")).expect("native call");
        let args: Vec<_> = bytes
            .strip_suffix(&[0])
            .unwrap()
            .split(|byte| *byte == 0)
            .map(|arg| std::str::from_utf8(arg).unwrap())
            .collect();
        assert_eq!(
            args,
            [
                "❓ Question for you",
                "équipe · API",
                "Choose A or B?",
                "request"
            ]
        );
        assert!(rig.notifier.shown().is_empty());
    });
}

#[test]
fn native_pr_headings_cover_each_state_and_grouped_updates_without_changing_sounds() {
    run(async {
        let left = "👀 Ready for review · 2 remarks to read";
        for (kind, merged, remarks, title, sound) in [
            (EventKind::Ready, false, 0, "👀 Ready for review", "done"),
            (EventKind::Ready, false, 2, left, "done"),
            (EventKind::Approved, false, 0, "✅ PR approved", "done"),
            (
                EventKind::Feedback,
                false,
                0,
                "💬 Review feedback",
                "request",
            ),
            (EventKind::Red, false, 0, "❌ CI failed", "request"),
            (EventKind::Ended, true, 0, "🎉 PR merged", "done"),
            (EventKind::Ended, false, 0, "📪 PR closed", "done"),
        ] {
            let seeded = seeded();
            let storage = &seeded.storage;
            if kind == EventKind::Ended {
                let previous = storage
                    .apply_events(
                        &EventChanges {
                            events: vec![NewEvent {
                                kind: EventKind::Ready,
                                subject: "o/r#7".to_string(),
                                body: json!({"repo":"o/r", "number":7}),
                                thread: None,
                            }],
                            ..EventChanges::default()
                        },
                        &iso(now()),
                    )
                    .expect("prior observed PR");
                let keys: Vec<_> = previous.iter().map(|id| format!("event:{id}")).collect();
                storage
                    .record_interruptions(
                        &keys.iter().map(String::as_str).collect::<Vec<_>>(),
                        &iso(now()),
                    )
                    .expect("prior notification delivered");
            }
            storage.apply_events(&EventChanges {
                events: vec![NewEvent {
                    kind,
                    subject: "o/r#7".to_string(),
                    body: json!({"repo":"o/r", "number":7, "title":"Fix", "url":"https://github.com/o/r/pull/7", "merged":merged, "remarks":remarks, "items": [{"who":"owner", "text":"Please update"}], "checks": ["test"]}),
                    thread: None,
                }],
                ..EventChanges::default()
            }, &iso(now())).expect("event");
            let native = seeded._dir.path().join("native");
            fs::write(&native, "#!/bin/sh\nprintf '%s\\0' \"$@\" > \"$0.log\"\n")
                .expect("recorder");
            fs::set_permissions(&native, fs::Permissions::from_mode(0o755)).expect("chmod");
            let rig = rig_configured(storage, None, Some(native.clone()));
            rig.interruptions.sweep().await;
            let bytes = fs::read(native.with_extension("log")).unwrap_or_else(|error| {
                panic!(
                    "{kind:?}: {error}; logs={:?}; events={:?}",
                    rig.lines(),
                    storage.events_to_show(&iso(now() - 24 * HOUR)).unwrap()
                )
            });
            let args: Vec<_> = bytes
                .strip_suffix(&[0])
                .unwrap()
                .split(|byte| *byte == 0)
                .map(|arg| std::str::from_utf8(arg).unwrap())
                .collect();
            assert_eq!(args[0], title);
            assert_eq!(args[1], "PR #7 · o/r");
            assert_eq!(args[3], sound);
            assert_eq!(args[4..], ["https://github.com/o/r/pull/7"], "{kind:?}");
            if kind == EventKind::Ready {
                storage.apply_events(&EventChanges {
                    events: vec![NewEvent { kind: EventKind::Feedback, subject: "o/r#7".to_string(), body: json!({"repo":"o/r", "number":7, "url":"https://github.com/o/r/pull/7"}), thread: None }, NewEvent { kind: EventKind::Red, subject: "o/r#7".to_string(), body: json!({"repo":"o/r", "number":7, "url":"https://github.com/o/r/pull/7", "checks":["test"]}), thread: None }],
                    ..EventChanges::default()
                }, &iso(now())).expect("grouped events");
                rig.interruptions.sweep().await;
                let bytes = fs::read(native.with_extension("log")).expect("grouped call");
                let args: Vec<_> = bytes
                    .strip_suffix(&[0])
                    .unwrap()
                    .split(|byte| *byte == 0)
                    .map(|arg| std::str::from_utf8(arg).unwrap())
                    .collect();
                assert_eq!(&args[..2], ["📬 2 updates", "PR #7 · o/r"]);
                assert_eq!(args[3], "request");
                assert_eq!(args[4..], ["https://github.com/o/r/pull/7"]);
                assert!(args[2].contains("CI failed"));
                assert!(args[2].contains("review feedback"));
            }
        }
    });
}

#[test]
fn native_stuck_work_headings_keep_the_actual_subject_and_attention_sound() {
    run(async {
        for (case, title, subtitle) in [
            ("failed", "❌ Thread failed", "s-work"),
            ("order", "✋ Order waits for you", "sum"),
            ("ticket", "⚠️ Ticket failed", "ENG-9"),
            ("blocked", "🚧 Pane blocked", "ex"),
            ("idle", "⏳ Thread idle", "work-pane"),
            ("budget", "⏱️ Thread over budget", "s-work"),
        ] {
            let seeded = seeded();
            let storage = &seeded.storage;
            match case {
                "failed" => budget_thread(&seeded, "work", ThreadState::Failed),
                "order" => {
                    let held = NewEvent {
                        kind: EventKind::Thread,
                        subject: "order:o1".into(),
                        body: json!({"why": "order", "slug": "sum", "error": "its PR is closed"}),
                        thread: None,
                    };
                    let changes = EventChanges {
                        events: vec![held],
                        ..EventChanges::default()
                    };
                    let at = fleet::time::iso_string(now());
                    storage.apply_events(&changes, &at).expect("event");
                }
                "ticket" => ticket(storage, "eng-9", "Restore build", TicketState::Failed, None),
                "idle" | "budget" => {
                    budget_thread(&seeded, "work", ThreadState::Working);
                    pane_span(
                        &seeded,
                        "work",
                        "work-pane",
                        now() - if case == "budget" { 4 * HOUR } else { 0 },
                        None,
                    );
                }
                _ => {}
            }
            let native = seeded._dir.path().join("native");
            fs::write(&native, "#!/bin/sh\nprintf '%s\\0' \"$@\" > \"$0.log\"\n")
                .expect("recorder");
            fs::set_permissions(&native, fs::Permissions::from_mode(0o755)).expect("chmod");
            let rig = rig_configured(storage, None, Some(native.clone()));
            if case == "blocked" {
                rig.set("ex", State::Status(AgentStatus::Blocked));
            }
            rig.interruptions.sweep().await;
            if case == "blocked" || case == "idle" {
                rig.clock.set(now() + 30 * MINUTE);
                rig.interruptions.sweep().await;
            }
            let bytes = fs::read(native.with_extension("log")).expect("native call");
            let args: Vec<_> = bytes
                .strip_suffix(&[0])
                .unwrap()
                .split(|byte| *byte == 0)
                .map(|arg| std::str::from_utf8(arg).unwrap())
                .collect();
            assert_eq!(args[0], title, "{case}");
            assert_eq!(args[1], subtitle, "{case}");
            assert_eq!(args[3], "request", "{case}");
            assert_eq!(args.len(), 4, "{case}: only PR banners carry a link");
            assert!(rig.notifier.shown().is_empty());
        }
    });
}

#[test]
fn native_links_need_one_https_pr_for_the_whole_banner() {
    run(async {
        for (urls, expected) in [
            (
                vec![
                    "https://github.com/o/r/pull/7",
                    "https://github.com/o/r/pull/8",
                ],
                None,
            ),
            (vec!["https://github.com/o/r/pull/7", ""], None),
            (vec!["", "https://github.com/o/r/pull/7"], None),
            (vec!["http://github.com/o/r/pull/7"], None),
            (vec!["https://github.com/o/r/pull/7 x"], None),
            (vec!["javascript:alert(1)"], None),
            (
                vec!["https://github.com/o/r/pull/7"; 2],
                Some("https://github.com/o/r/pull/7"),
            ),
        ] {
            let seeded = seeded();
            let storage = &seeded.storage;
            thread(storage, "link-thread", "links", None);
            storage
                .apply_events(
                    &EventChanges {
                        events: urls
                            .iter()
                            .enumerate()
                            .map(|(index, url)| NewEvent {
                                kind: if index == 0 {
                                    EventKind::Red
                                } else {
                                    EventKind::Conflict
                                },
                                subject: format!("o/r#{}", 7 + index),
                                body: json!({"repo":"o/r", "number":7 + index, "url":url}),
                                thread: Some("link-thread".to_string()),
                            })
                            .collect(),
                        ..EventChanges::default()
                    },
                    &iso(now()),
                )
                .expect("events");
            let native = seeded._dir.path().join("native");
            fs::write(&native, "#!/bin/sh\nprintf '%s\\0' \"$@\" > \"$0.log\"\n")
                .expect("recorder");
            fs::set_permissions(&native, fs::Permissions::from_mode(0o755)).expect("chmod");
            let rig = rig_configured(storage, None, Some(native.clone()));
            rig.interruptions.sweep().await;
            let bytes = fs::read(native.with_extension("log")).expect("native call");
            let args: Vec<_> = bytes
                .strip_suffix(&[0])
                .unwrap()
                .split(|byte| *byte == 0)
                .map(|arg| std::str::from_utf8(arg).unwrap())
                .collect();
            assert_eq!(args.get(4).copied(), expected, "{urls:?}: {args:?}");
            assert!(args.len() <= 5);
        }
    });
}

const DAY: i64 = 24 * HOUR;

struct Spending {
    seeded: Seeded,
    home: TempDir,
    work: TempDir,
}

fn at_iso(text: &str) -> i64 {
    fleet::time::parse_ms(text).expect("time")
}

fn spending() -> Spending {
    Spending {
        seeded: seeded(),
        home: temp_dir(),
        work: temp_dir(),
    }
}

impl Spending {
    fn homes(&self) -> Homes {
        let at = |name: &str| self.home.path().join(name).to_string_lossy().into_owned();
        Homes {
            claude: at("claude"),
            codex: at("codex"),
            pi: at("pi"),
        }
    }

    fn rig(&self, timezone: &str, threshold: u64) -> Rig {
        self.rig_with_budget(timezone, threshold, Budget::default())
    }

    fn rig_with_budget(&self, timezone: &str, threshold: u64, budget: Budget) -> Rig {
        let lock = Rc::new(tokio::sync::Mutex::new(()));
        rig_full(
            &self.seeded.storage,
            None,
            None,
            Some(SpendOptions {
                homes: self.homes(),
                timezone: timezone.to_string(),
                threshold,
                budget,
                lock,
            }),
        )
    }

    fn cwd(&self, name: &str) -> String {
        let path = fs::canonicalize(self.work.path()).expect("real").join(name);
        fs::create_dir_all(&path).expect("cwd");
        path.to_string_lossy().into_owned()
    }

    fn pane(&self, thread: &str, id: &str, harness: &str, cwd: &str, start: i64) {
        let run_id = self
            .seeded
            .storage
            .session("ex")
            .expect("read")
            .expect("ex")
            .run_id;
        self.seeded
            .storage
            .begin_session(
                id,
                run_id,
                harness,
                Some(&PaneFields {
                    agent_name: id.to_string(),
                    cwd: cwd.to_string(),
                    thread: Some(thread.to_string()),
                }),
                None,
                None,
                None,
            )
            .expect("session");
        sql(
            &self.seeded.path,
            &format!(
                "UPDATE sessions SET started_at = '{}' WHERE id = '{id}'",
                iso(start)
            ),
        );
    }

    fn write(&self, path: PathBuf, lines: &[Value]) {
        fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
        let body: String = lines.iter().map(|line| format!("{line}\n")).collect();
        fs::write(&path, body).expect("write");
        let file = fs::File::options().write(true).open(&path).expect("open");
        file.set_modified(
            std::time::UNIX_EPOCH
                + Duration::from_millis(at_iso("2027-01-01T00:00:00.000Z") as u64),
        )
        .expect("mtime");
    }

    fn claude(&self, cwd: &str, name: &str, calls: &[(&str, &str, [u64; 4])]) {
        let folder: String = cwd
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect();
        let lines: Vec<Value> = calls
            .iter()
            .map(|(id, at, [input, created, read, output])| {
                json!({
                    "type": "assistant", "cwd": cwd, "timestamp": at,
                    "message": {"id": id, "role": "assistant", "usage": {
                        "input_tokens": input, "cache_creation_input_tokens": created,
                        "cache_read_input_tokens": read, "output_tokens": output}},
                })
            })
            .collect();
        self.write(
            PathBuf::from(self.homes().claude)
                .join("projects")
                .join(folder)
                .join(format!("{name}.jsonl")),
            &lines,
        );
    }
}

fn spend_events(storage: &Storage) -> Vec<fleet::storage::db::OwnerEvent> {
    storage
        .open_events()
        .expect("events")
        .into_iter()
        .filter(|event| event.kind == EventKind::Spend)
        .collect()
}

fn spend_rows(seeded: &Seeded) -> i64 {
    rusqlite::Connection::open(&seeded.path)
        .expect("open")
        .query_row(
            "SELECT count(*) FROM owner_events WHERE kind = 'spend'",
            [],
            |row| row.get(0),
        )
        .expect("count")
}

#[test]
fn raises_one_spend_event_per_thread_and_day_over_a_threshold_without_cache_reads() {
    run(async {
        let spending = spending();
        let seeded = &spending.seeded;
        let storage = &seeded.storage;
        let cwd = spending.cwd("a");
        budget_thread(seeded, "t1", ThreadState::Working);
        spending.pane("t1", "p1", "claude", &cwd, now() - 3 * HOUR);
        let calls = [
            ("m1", "2026-10-17T08:00:00.000Z", [50, 20, 10_000, 10]),
            ("m2", "2026-10-17T08:30:00.000Z", [10, 0, 20_000, 10]),
        ];
        spending.claude(&cwd, "s1", &calls);
        let rig = spending.rig("UTC", 100);
        rig.interruptions.sweep().await;
        assert_eq!(spend_rows(seeded), 0);
        spending.claude(
            &cwd,
            "s1",
            &[
                calls[0],
                calls[1],
                ("m3", "2026-10-17T09:00:00.000Z", [0, 0, 5, 1]),
            ],
        );
        rig.clock.set(now() + 9 * MINUTE);
        rig.interruptions.sweep().await;
        assert_eq!(spend_rows(seeded), 0);
        rig.clock.set(now() + 10 * MINUTE);
        rig.interruptions.sweep().await;
        let open = spend_events(storage);
        assert_eq!(open.len(), 1);
        assert_eq!(open[0].subject, "t1:2026-10-17");
        assert_eq!(open[0].thread.as_deref(), Some("t1"));
        assert_eq!(open[0].body["tokens"], json!(101));
        assert_eq!(open[0].body["threshold"], json!(100));
        assert_eq!(open[0].body["slug"], json!("s-t1"));
        assert!(rig.notifier.shown().contains(&entry(
            "fleet: thread over its daily tokens · s-t1",
            "101 fresh tokens today, threshold 100"
        )));
        rig.clock.set(now() + 25 * MINUTE);
        rig.interruptions.sweep().await;
        assert_eq!(spend_rows(seeded), 1);
        storage
            .close_event(&open[0].id, "Dismissed", &iso(now() + 25 * MINUTE))
            .expect("dismiss");
        rig.clock.set(now() + 40 * MINUTE);
        rig.interruptions.sweep().await;
        assert_eq!(spend_rows(seeded), 1);
        let restarted = spending.rig("UTC", 100);
        restarted.clock.set(now() + 60 * MINUTE);
        restarted.interruptions.sweep().await;
        assert_eq!(spend_rows(seeded), 1);
        spending.claude(
            &cwd,
            "s1",
            &[("n1", "2026-10-18T01:00:00.000Z", [101, 0, 7, 0])],
        );
        restarted.clock.set(now() + DAY);
        restarted.interruptions.sweep().await;
        let next = spend_events(storage);
        assert_eq!(next.len(), 1);
        assert_eq!(next[0].subject, "t1:2026-10-18");
        assert_eq!(spend_rows(seeded), 2);
    });
}

#[test]
fn closes_a_spend_event_when_the_thread_resolves_or_the_day_ends_and_off_raises_none() {
    run(async {
        let spending = spending();
        let seeded = &spending.seeded;
        let storage = &seeded.storage;
        let cwd = spending.cwd("a");
        for id in ["t1", "t2"] {
            budget_thread(seeded, id, ThreadState::Working);
        }
        spending.pane("t1", "p1", "claude", &cwd, now() - 3 * HOUR);
        let other = spending.cwd("b");
        spending.pane("t2", "p2", "claude", &other, now() - 3 * HOUR);
        let big = [("m1", "2026-10-17T08:00:00.000Z", [500, 0, 0, 0])];
        spending.claude(&cwd, "s1", &big);
        spending.claude(&other, "s2", &big);
        let off = spending.rig("UTC", 0);
        off.interruptions.sweep().await;
        assert_eq!(spend_rows(seeded), 0);
        let rig = spending.rig("UTC", 100);
        rig.interruptions.sweep().await;
        assert_eq!(spend_events(storage).len(), 2);
        storage
            .set_thread_state("t1", ThreadState::Resolved, &ThreadFields::default())
            .expect("resolve");
        rig.clock.set(now() + MINUTE);
        rig.interruptions.sweep().await;
        let left = spend_events(storage);
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].thread.as_deref(), Some("t2"));
        rig.clock.set(now() + DAY);
        rig.interruptions.sweep().await;
        assert!(spend_events(storage).is_empty());
        let closed = storage.event(&left[0].id).expect("event").expect("row");
        assert_eq!(closed.outcome.as_deref(), Some("Day ended"));
    });
}

#[test]
fn counts_fresh_tokens_per_harness_and_only_since_local_midnight() {
    run(async {
        let spending = spending();
        let seeded = &spending.seeded;
        let storage = &seeded.storage;
        let (claude, codex, pi) = (spending.cwd("c"), spending.cwd("x"), spending.cwd("p"));
        for (id, cwd, harness) in [
            ("tc", &claude, "claude"),
            ("tx", &codex, "codex"),
            ("tp", &pi, "pi"),
        ] {
            budget_thread(seeded, id, ThreadState::Working);
            spending.pane(
                id,
                &format!("p-{id}"),
                harness,
                cwd,
                at_iso("2026-10-16T22:00:00.000Z"),
            );
        }
        spending.claude(
            &claude,
            "s1",
            &[
                ("m0", "2026-10-16T23:00:00.000Z", [900, 0, 0, 0]),
                ("m1", "2026-10-17T08:00:00.000Z", [10, 5, 500, 20]),
            ],
        );
        let meta = |cwd: &str| json!({"type": "session_meta", "timestamp": "2026-10-16T22:00:01.000Z", "payload": {"id": "r1", "cwd": cwd, "source": "cli"}});
        let total = |at: &str, input: u64, cached: u64, output: u64| json!({"timestamp": at, "type": "event_msg", "payload": {"type": "token_count", "info": {"total_token_usage": {"input_tokens": input, "cached_input_tokens": cached, "output_tokens": output}}}});
        spending.write(
            PathBuf::from(spending.homes().codex).join("sessions/2026/10/16/rollout-a.jsonl"),
            &[
                meta(&codex),
                total("2026-10-16T23:00:00.000Z", 1000, 400, 100),
                total("2026-10-17T00:30:00.000Z", 1300, 500, 150),
            ],
        );
        let folder = format!(
            "--{}--",
            pi.trim_start_matches('/').replace(['/', ':'], "-")
        );
        let message = |id: &str, at: &str, input: u64, output: u64| json!({"type": "message", "id": id, "timestamp": at, "message": {"role": "assistant", "usage": {"input": input, "output": output, "cacheRead": 200, "cacheWrite": 20}}});
        spending.write(
            PathBuf::from(spending.homes().pi)
                .join("sessions")
                .join(folder)
                .join("a.jsonl"),
            &[
                json!({"type": "session", "cwd": pi, "timestamp": "2026-10-16T22:00:01.000Z"}),
                message("a0", "2026-10-16T23:00:00.000Z", 900, 0),
                message("a1", "2026-10-17T08:00:00.000Z", 10, 5),
            ],
        );
        let rig = spending.rig("UTC", 30);
        rig.interruptions.sweep().await;
        let tokens: std::collections::BTreeMap<String, u64> = spend_events(storage)
            .into_iter()
            .map(|event| (event.subject, event.body["tokens"].as_u64().unwrap_or(0)))
            .collect();
        assert_eq!(
            tokens,
            [
                ("tc:2026-10-17".to_string(), 35),
                ("tp:2026-10-17".to_string(), 35),
                ("tx:2026-10-17".to_string(), 250),
            ]
            .into_iter()
            .collect()
        );
    });
}

#[test]
fn gives_a_shared_cwd_entry_to_the_latest_started_session_before_counting() {
    run(async {
        let spending = spending();
        let seeded = &spending.seeded;
        let cwd = spending.cwd("a");
        for id in ["t1", "t2"] {
            budget_thread(seeded, id, ThreadState::Working);
        }
        spending.pane("t1", "p1", "claude", &cwd, now() - 4 * HOUR);
        spending.pane("t2", "p2", "claude", &cwd, now() - 2 * HOUR);
        spending.claude(
            &cwd,
            "s1",
            &[
                ("m1", "2026-10-17T06:30:00.000Z", [20, 0, 0, 0]),
                ("m2", "2026-10-17T08:30:00.000Z", [5, 0, 0, 0]),
            ],
        );
        let rig = spending.rig("UTC", 22);
        rig.interruptions.sweep().await;
        assert_eq!(spend_rows(seeded), 0);
        let low = spending.rig("UTC", 19);
        low.interruptions.sweep().await;
        let open = spend_events(&seeded.storage);
        assert_eq!(open.len(), 1);
        assert_eq!(open[0].subject, "t1:2026-10-17");
        assert_eq!(open[0].body["tokens"], json!(20));
    });
}

#[test]
fn starts_the_day_at_local_midnight_on_a_day_with_a_time_change() {
    run(async {
        let spending = spending();
        let seeded = &spending.seeded;
        let cwd = spending.cwd("a");
        budget_thread(seeded, "t1", ThreadState::Working);
        spending.pane(
            "t1",
            "p1",
            "claude",
            &cwd,
            at_iso("2026-10-24T20:00:00.000Z"),
        );
        spending.claude(
            &cwd,
            "s1",
            &[
                ("m0", "2026-10-24T21:30:00.000Z", [500, 0, 0, 0]),
                ("m1", "2026-10-24T22:15:00.000Z", [60, 0, 0, 0]),
            ],
        );
        let rig = spending.rig("Europe/Paris", 50);
        rig.clock.set(at_iso("2026-10-25T22:30:00.000Z"));
        rig.interruptions.sweep().await;
        let open = spend_events(&seeded.storage);
        assert_eq!(open.len(), 1);
        assert_eq!(open[0].subject, "t1:2026-10-25");
        assert_eq!(open[0].body["tokens"], json!(60));
    });
}

#[test]
fn alerts_the_second_thread_of_a_shared_cwd_once_the_first_was_alerted() {
    run(async {
        let spending = spending();
        let seeded = &spending.seeded;
        let cwd = spending.cwd("a");
        for id in ["t1", "t2"] {
            budget_thread(seeded, id, ThreadState::Working);
        }
        spending.pane("t1", "p1", "claude", &cwd, now() - 4 * HOUR);
        spending.pane("t2", "p2", "claude", &cwd, now() - 2 * HOUR);
        let first = ("m1", "2026-10-17T06:30:00.000Z", [20, 0, 0, 0]);
        spending.claude(
            &cwd,
            "s1",
            &[first, ("m2", "2026-10-17T08:30:00.000Z", [5, 0, 0, 0])],
        );
        let rig = spending.rig("UTC", 10);
        rig.interruptions.sweep().await;
        let open = spend_events(&seeded.storage);
        assert_eq!(open.len(), 1);
        assert_eq!(open[0].subject, "t1:2026-10-17");
        seeded
            .storage
            .close_event(&open[0].id, "Dismissed", &iso(now()))
            .expect("dismiss");
        spending.claude(
            &cwd,
            "s1",
            &[first, ("m2", "2026-10-17T08:30:00.000Z", [15, 0, 0, 0])],
        );
        rig.clock.set(now() + 10 * MINUTE);
        rig.interruptions.sweep().await;
        let open = spend_events(&seeded.storage);
        assert_eq!(open.len(), 1);
        assert_eq!(open[0].subject, "t2:2026-10-17");
        assert_eq!(open[0].body["tokens"], json!(15));
        assert_eq!(spend_rows(seeded), 2);
        rig.clock.set(now() + 20 * MINUTE);
        rig.interruptions.sweep().await;
        assert_eq!(spend_rows(seeded), 2);
    });
}

#[test]
fn says_a_read_past_the_file_cap_is_partial_and_logs_it_once_under_the_threshold() {
    run(async {
        let spending = spending();
        let seeded = &spending.seeded;
        let cwd = spending.cwd("a");
        budget_thread(seeded, "t1", ThreadState::Working);
        spending.pane("t1", "p1", "claude", &cwd, now() - 3 * HOUR);
        let calls = [
            ("m1", "2026-10-17T08:00:00.000Z", [150, 0, 0, 0]),
            ("m2", "2026-10-17T08:30:00.000Z", [50, 0, 0, 0]),
        ];
        spending.claude(&cwd, "s1", &calls);
        let folder: String = cwd
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect();
        let file = PathBuf::from(spending.homes().claude)
            .join("projects")
            .join(folder)
            .join("s1.jsonl");
        let first_line = fs::read_to_string(&file)
            .expect("read")
            .lines()
            .next()
            .expect("line")
            .len();
        let capped = || Budget {
            file_bytes: first_line as u64 + 1,
            ..Budget::default()
        };
        let low = spending.rig_with_budget("UTC", 300, capped());
        low.interruptions.sweep().await;
        low.clock.set(now() + 10 * MINUTE);
        low.interruptions.sweep().await;
        assert_eq!(spend_rows(seeded), 0);
        let logged: Vec<_> = low
            .lines()
            .into_iter()
            .filter(|line| line.contains("not fully read, 150 fresh tokens seen"))
            .collect();
        assert_eq!(logged.len(), 1, "{:?}", low.lines());
        let high = spending.rig_with_budget("UTC", 100, capped());
        high.interruptions.sweep().await;
        let open = spend_events(&seeded.storage);
        assert_eq!(open.len(), 1);
        assert_eq!(open[0].body["partial"], json!(true));
        assert_eq!(open[0].body["tokens"], json!(150));
        assert!(high.notifier.shown().contains(&entry(
            "fleet: thread over its daily tokens · s-t1",
            "150 fresh tokens today, threshold 100 (partial read)"
        )));
    });
}

fn watched(seed: &Seeded, due: i64) -> rusqlite::Connection {
    thread(&seed.storage, "t", "zendesk", None);
    let raw = rusqlite::Connection::open(&seed.path).unwrap();
    raw.execute(
        "INSERT INTO desktop_conversations(id,label,root,created) VALUES ('m','Zendesk','t',0)",
        [],
    )
    .unwrap();
    raw.execute("INSERT INTO desktop_watches VALUES ('m','t','Zendesk',?,'Ticket Z-1','Valider le contenu',0,0,'active')",[due]).unwrap();
    seed.storage.set_desktop_quiet(true).unwrap();
    raw
}

#[test]
fn desktop_hour_keeps_requests_quiet_and_one_risk_survives_restart() {
    run(async {
        let seed = seeded();
        let db = &seed.storage;
        let due = now() + 61 * MINUTE;
        let raw = watched(&seed, due);
        let first = rig(db);
        for id in ["q1", "q2"] {
            ask_escalated(db, &asked(id, Some("ex"), now()), "ordinary");
            first.interruptions.sweep().await;
        }
        assert!(first.notifier.shown().is_empty());
        db.set_thread_state("t", ThreadState::Blocked, &ThreadFields::default())
            .unwrap();
        db.set_paused(true).unwrap();
        first.clock.set(now() + 59 * MINUTE);
        first.interruptions.sweep().await;
        let shown = first.notifier.shown();
        assert_eq!(shown.len(), 1);
        assert!(shown[0]["title"].as_str().unwrap().contains("Zendesk"));
        assert!(
            shown[0]["body"]
                .as_str()
                .unwrap()
                .contains("Ticket Z-1 · Valider le contenu")
        );
        ticket(db, "T", "Product", TicketState::Started, Some("t"));
        let reopened = Rc::new(open_storage(&seed.path).unwrap());
        let again = rig(&reopened);
        again.clock.set(now() + 60 * MINUTE);
        again.interruptions.sweep().await;
        assert!(again.notifier.shown().is_empty());
        let status = || {
            raw.query_row(
                "SELECT state,success,checked FROM desktop_watches",
                [],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, i64>(1)?,
                        r.get::<_, i64>(2)?,
                    ))
                },
            )
            .unwrap()
        };
        raw.execute("UPDATE threads SET state='failed' WHERE id='t'", [])
            .unwrap();
        again.clock.set(now() + 60 * MINUTE + 2000);
        again.interruptions.sweep().await;
        assert_eq!(
            status(),
            (
                "failed".into(),
                now() + 60 * MINUTE,
                now() + 60 * MINUTE + 2000
            )
        );
        raw.execute("UPDATE desktop_watches SET thread='removed'", [])
            .unwrap();
        again.clock.set(now() + 61 * MINUTE);
        again.interruptions.sweep().await;
        assert_eq!(
            status(),
            ("missing".into(), now() + 60 * MINUTE, now() + 61 * MINUTE)
        );
        reopened.set_desktop_quiet(false).unwrap();
        again.interruptions.sweep().await;
        assert!(interrupted(db, "question:q1") && interrupted(db, "question:q2"));
    });
}

#[test]
fn desktop_workday_remembers_the_deadline_and_restores_ordinary_notifications_once() {
    run(async {
        let seed = seeded();
        let db = &seed.storage;
        let raw = watched(&seed, now() + MINUTE);
        db.set_thread_state("t", ThreadState::Blocked, &ThreadFields::default())
            .unwrap();
        ask_escalated(db, &asked("routine", Some("ex"), now()), "ordinary");
        let morning = rig(db);
        morning.interruptions.sweep().await;
        assert_eq!(morning.notifier.shown().len(), 1);
        assert!(
            morning.notifier.shown()[0]["title"]
                .as_str()
                .unwrap()
                .contains("Zendesk")
        );

        let resumed = Rc::new(open_storage(&seed.path).unwrap());
        let next = rig(&resumed);
        next.clock.set(now() + 30_000);
        next.interruptions.sweep().await;
        assert!(next.notifier.shown().is_empty());
        for hour in 1..=4 {
            morning.clock.set(now() + hour * HOUR);
            morning.interruptions.sweep().await;
        }
        assert_eq!(morning.notifier.shown().len(), 1);
        let reopened = Rc::new(open_storage(&seed.path).unwrap());
        let evening = rig(&reopened);
        evening.clock.set(now() + 10 * HOUR);
        for _ in 0..2 {
            evening.interruptions.sweep().await;
        }
        assert!(evening.notifier.shown().is_empty());
        raw.execute(
            "UPDATE desktop_watches SET deadline=?",
            [now() + 10 * HOUR + MINUTE],
        )
        .unwrap();
        for _ in 0..2 {
            evening.interruptions.sweep().await;
        }
        assert_eq!(evening.notifier.shown().len(), 1);
        assert!(
            evening.notifier.shown()[0]["title"]
                .as_str()
                .unwrap()
                .contains("Zendesk")
        );
        assert!(!interrupted(db, "question:routine"));
        reopened.set_desktop_quiet(false).unwrap();
        evening.interruptions.sweep().await;
        assert!(interrupted(db, "question:routine"));
        let restored = evening.notifier.shown();
        assert!(restored.len() > 1);
        evening.interruptions.sweep().await;
        assert_eq!(evening.notifier.shown(), restored);
    });
}

#[test]
fn desktop_retries_only_a_definite_refusal() {
    run(async {
        for (code, expected) in [
            ("refused", 1),
            ("notification_not_started", 1),
            ("timeout", 0),
            ("herdr_failed", 0),
            ("notification_failed", 0),
        ] {
            let seed = seeded();
            let raw = watched(&seed, now() + MINUTE);
            raw.execute("UPDATE threads SET state='blocked' WHERE id='t'", [])
                .unwrap();
            let rig = rig(&seed.storage);
            fs::write(rig.notifier.path("code"), code).unwrap();
            rig.interruptions.sweep().await;
            fs::remove_file(rig.notifier.path("code")).unwrap();
            rig.interruptions.sweep().await;
            rig.interruptions.sweep().await;
            assert_eq!(rig.notifier.shown().len(), expected, "{code}");
            assert_eq!(rig.notifier.started(), 1 + expected);
        }
    })
}

#[test]
fn suppressed_reminder_does_not_inflate_failed_budget_delivery() {
    run(async {
        let seed = seeded();
        let db = &seed.storage;
        db.ask_question(&asked("Q1", Some("ex"), now() - 5 * MINUTE), false, true)
            .unwrap();
        escalate(db, "Q1", "Approve the plan?");
        db.remind_plan_questions(&iso(now()), &iso(now())).unwrap();
        db.set_desktop_quiet(true).unwrap();
        budget_thread(&seed, "t1", ThreadState::Working);
        pane_span(&seed, "t1", "b1", now() - 5 * HOUR, None);
        let rig = rig(db);
        rig.notifier.down(Some("offline"));
        rig.interruptions.sweep().await;
        assert_eq!(
            rig.lines(),
            vec!["interruptions: 1 not shown, retried next sweep: offline"]
        );
    });
}

#[test]
fn shutdown_finishes_one_alert_without_reserving_another() {
    run(async {
        let seed = seeded();
        let raw = watched(&seed, now() + MINUTE);
        thread(&seed.storage, "u", "mcp", None);
        raw.execute_batch("UPDATE threads SET state='blocked' WHERE id IN ('t','u');
            INSERT INTO desktop_conversations(id,label,root,created) VALUES ('n','MCP','u',0);
            INSERT INTO desktop_watches SELECT 'n','u','MCP',deadline,source,action,checked,success,state FROM desktop_watches WHERE conversation='m'").unwrap();
        let rig = rig(&seed.storage);
        rig.notifier.hold(true);
        rig.interruptions.start();
        wait_for(|| rig.notifier.started() == 1, 10_000).await;
        tokio::join!(biased; rig.interruptions.stop(), async {rig.notifier.hold(false);});
        assert_eq!(rig.notifier.started(), 1);
        let counts: (i64, i64) = raw
            .query_row(
                "SELECT count(*),sum(outcome='sent') FROM desktop_alerts",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(counts, (1, 1));
    });
}

#[test]
fn muted_during_delivery_does_not_log_a_retry() {
    mute_during_delivery(false, "interruptions: delivery failed, now muted: offline");
}

#[test]
fn muted_during_delivery_still_counts_the_budget_retry() {
    mute_during_delivery(
        true,
        "interruptions: 1 not shown, retried next sweep: offline",
    );
}

fn mute_during_delivery(operational: bool, expected: &str) {
    run(async {
        let seed = seeded();
        let db = &seed.storage;
        ask_escalated(db, &asked("Q1", Some("ex"), now()), "ordinary");
        if operational {
            budget_thread(&seed, "t1", ThreadState::Working);
            pane_span(&seed, "t1", "b1", now() - 5 * HOUR, None);
        }
        let rig = rig(db);
        rig.notifier.down(Some("offline"));
        rig.notifier.hold(true);
        tokio::join!(rig.interruptions.sweep(), async {
            wait_for(|| rig.notifier.started() == 1, 10_000).await;
            db.set_desktop_quiet(true).unwrap();
            rig.notifier.hold(false);
        });
        assert_eq!(rig.lines(), vec![expected]);
    });
}

fn waiting(storage: &Storage) -> Vec<String> {
    waiting_for_owner(storage, now()).expect("waiting")
}

fn ids(storage: &Storage) -> BTreeSet<String> {
    waiting(storage).into_iter().collect()
}

fn answer(storage: &Storage, id: &str) {
    let answer = QuestionAnswer {
        key: None,
        text: Some("yes".to_string()),
        at: iso(now()),
    };
    assert!(storage.answer_question(id, &answer).expect("answer"));
}

fn left_to_the_owner(storage: &Storage, proposal: &str) {
    storage
        .mark_decider(&[], &[proposal.to_string()], &[], &iso(now()))
        .expect("the decider leaves it");
}

/// Nobody knows whether an approved proposal was done.
fn lose(storage: &Storage, proposal: &str) {
    storage.begin_effect(proposal).expect("begin effect");
    let lost = fleet::storage::db::EffectEnd::Unknown;
    storage
        .end_effect(proposal, lost, &Default::default(), &iso(now()))
        .expect("end effect");
}

fn settle(storage: &Storage, proposal: &str) {
    let settled = storage.settle_proposal(proposal, ProposalStatus::Done, &iso(now()), "cli");
    assert!(settled.expect("settle"));
}

fn event(kind: EventKind, subject: &str, body: Value) -> NewEvent {
    NewEvent {
        kind,
        subject: subject.to_string(),
        body,
        thread: None,
    }
}

/// Tells that an order waits for its owner, in the place of what was told of it before.
fn hold_order(storage: &Storage, why: Option<&str>) {
    let told = storage.open_events().expect("events").into_iter();
    let body = |why| json!({"why": "order", "slug": "sum", "project": "p1", "error": why});
    let changes = EventChanges {
        closes: told
            .filter(|event| event.subject == "order:o1")
            .map(|event| (event.id, "Order goes on".to_string()))
            .collect(),
        events: Vec::from_iter(why.map(|why| event(EventKind::Thread, "order:o1", body(why)))),
        ..EventChanges::default()
    };
    storage.apply_events(&changes, &iso(now())).expect("events");
}

type Step = fn(&Storage);

/// Each kind of request that waits for the owner, and what settles it.
const REQUESTS: [(&str, Step, Step); 5] = [
    (
        "an escalated question",
        |db| ask_escalated(db, &asked("Q1", Some("ex"), now()), "really?"),
        |db| answer(db, "Q1"),
    ),
    (
        "a question open for 15 minutes",
        |db| {
            let old = asked("Q2", Some("ex"), now() - 15 * MINUTE);
            db.record_question(&old).expect("question");
        },
        |db| answer(db, "Q2"),
    ),
    (
        "a proposal left to the owner",
        |db| {
            db.record_proposal(&proposal("P1")).expect("proposal");
            left_to_the_owner(db, "P1");
        },
        |db| {
            let rejected = decision(Some(RejectReason::Wrong));
            db.decide_proposal("P1", ProposalStatus::Rejected, &rejected)
                .expect("reject");
        },
    ),
    (
        "an effect whose outcome is unknown",
        |db| {
            ended(db, "U1", "unknown");
            left_to_the_owner(db, "U1");
        },
        |db| settle(db, "U1"),
    ),
    (
        "an order held for the owner",
        |db| hold_order(db, Some("its PR is closed")),
        |db| hold_order(db, None),
    ),
];

#[test]
fn a_phone_hears_of_what_the_owner_can_settle_and_of_nothing_else() {
    let seeded = seeded();
    let storage = &*seeded.storage;
    storage
        .record_question(&asked("young", Some("ex"), now() - 14 * MINUTE))
        .expect("question");
    ask_escalated(storage, &asked("answered", Some("ex"), now()), "really?");
    answer(storage, "answered");
    storage
        .record_proposal(&proposal("with the decider"))
        .expect("proposal");
    ended(storage, "lost, with the decider", "unknown");
    let pr = json!({"repo": "o/r", "number": 7, "url": "https://github.com/o/r/pull/7", "title": "Fix it"});
    let news = EventChanges {
        events: vec![
            event(EventKind::Red, "o/r#7", pr.clone()),
            event(EventKind::Ready, "o/r#8", pr),
            event(EventKind::Report, "report:day", json!({"text": "done"})),
            event(EventKind::Thread, "thread:t1", json!({"why": "failed"})),
        ],
        ..EventChanges::default()
    };
    let told = storage.apply_events(&news, &iso(now())).expect("events");
    assert_eq!(told.len(), 4);
    assert_eq!(waiting(storage), Vec::<String>::new());

    let mut known = BTreeSet::new();
    for (what, ask, _) in REQUESTS {
        ask(storage);
        let all = ids(storage);
        assert_eq!(all.len(), known.len() + 1, "{what}");
        assert!(all.is_superset(&known), "{what} changes no other id");
        known = all;
    }
    for id in &known {
        let is_opaque = id.len() == 16 && id.bytes().all(|b| b"0123456789abcdef".contains(&b));
        assert!(is_opaque, "{id}");
    }
    for (what, _, settle) in REQUESTS {
        settle(storage);
        let rest = ids(storage);
        assert_eq!(rest.len(), known.len() - 1, "{what}");
        assert!(rest.is_subset(&known), "{what} changes no other id");
        known = rest;
    }
}

#[test]
fn silence_leaves_a_phone_an_incident_and_an_unknown_outcome() {
    let seeded = seeded();
    let storage = &*seeded.storage;
    for (_, ask, _) in REQUESTS {
        ask(storage);
    }
    let incident = NewQuestion {
        chain: "review-failed".to_string(),
        ..asked("I1", Some("ex"), now())
    };
    ask_escalated(storage, &incident, "the review failed");
    let all = ids(storage);
    storage.set_desktop_quiet(true).expect("silence");
    assert_eq!(ids(storage).len(), 2);
    answer(storage, "I1");
    assert_eq!(ids(storage).len(), 1);
    settle(storage, "U1");
    assert_eq!(ids(storage).len(), 0);
    storage.set_desktop_quiet(false).expect("no silence");
    let back = ids(storage);
    assert_eq!(back.len(), all.len() - 2);
    assert!(back.is_subset(&all), "what waited keeps its id");
}

#[test]
fn an_id_changes_when_the_owner_has_to_be_told_again() {
    let seeded = seeded();
    let storage = &*seeded.storage;
    let only = || {
        let ids = waiting(storage);
        assert_eq!(ids.len(), 1);
        ids[0].clone()
    };
    ask_escalated(storage, &asked("Q1", Some("ex"), now()), "first");
    let asked_once = only();
    let later = waiting_for_owner(storage, now() + 48 * HOUR).expect("waiting");
    assert_eq!(later, std::slice::from_ref(&asked_once), "it still waits");
    assert!(storage.withdraw_question("Q1").expect("withdraw"));
    assert_eq!(waiting(storage), Vec::<String>::new());
    storage
        .ask_question(&asked("Q1", Some("ex"), now()), false, false)
        .expect("ask again");
    escalate(storage, "Q1", "second");
    assert_ne!(only(), asked_once);
    answer(storage, "Q1");

    storage.record_proposal(&proposal("P1")).expect("proposal");
    left_to_the_owner(storage, "P1");
    let proposed = only();
    storage
        .decide_proposal("P1", ProposalStatus::Approved, &decision(None))
        .expect("approve");
    assert_eq!(waiting(storage), Vec::<String>::new());
    lose(storage, "P1");
    assert_ne!(only(), proposed);
    settle(storage, "P1");

    hold_order(storage, Some("its PR is closed"));
    let held = only();
    hold_order(storage, Some("no review can run"));
    assert_ne!(only(), held);
}

/// All of them are a day old. They reach the owner one after the other.
#[test]
fn a_phone_hears_of_the_hundred_newest_requests_in_their_order() {
    let seeded = seeded();
    let storage = &*seeded.storage;
    storage.record_proposal(&proposal("P1")).expect("proposal");
    storage
        .mark_decider(&[], &["P1".to_string()], &[], &iso(now() - 3 * HOUR))
        .expect("the decider leaves it");
    let oldest = waiting(storage);
    for seconds in 1..=100 {
        let question = asked(&format!("Q{seconds}"), Some("ex"), now() - DAY);
        storage.record_question(&question).expect("question");
        let at = iso(now() - seconds * 1000);
        let left = storage.escalate_question(&question.id, "really?", None, &at);
        assert!(left.expect("escalate"));
    }
    let first = waiting(storage);
    assert_eq!(first.len(), 100);
    assert!(!first.contains(&oldest[0]), "a proposal left hours ago");

    storage.record_proposal(&proposal("P2")).expect("proposal");
    left_to_the_owner(storage, "P2");
    let next = waiting(storage);
    assert_eq!(next.len(), 100);
    assert_eq!(next[..99], first[1..], "the oldest leaves");
    assert!(!first.contains(&next[99]), "the newest comes in last");

    let alone = asked("Q-alone", Some("ex"), now() - 15 * MINUTE);
    storage.record_question(&alone).expect("question");
    let late = waiting(storage);
    assert_eq!(late[..99], next[1..]);
    assert!(!next.contains(&late[99]), "its quarter of an hour is over");

    storage
        .decide_proposal(
            "P2",
            ProposalStatus::Rejected,
            &decision(Some(RejectReason::Wrong)),
        )
        .expect("reject");
    answer(storage, "Q-alone");
    answer(storage, "Q50");
    let last = waiting(storage);
    assert_eq!(last.len(), 100);
    assert_eq!(last[0], oldest[0], "it comes back once there is room");

    let approved = ProposalDecision {
        at: iso(now() - 2 * HOUR),
        ..decision(None)
    };
    storage
        .decide_proposal("P1", ProposalStatus::Approved, &approved)
        .expect("approve");
    lose(storage, "P1");
    let lost = waiting(storage);
    assert_eq!(lost[..99], last[1..]);
    assert!(!last.contains(&lost[99]), "its effect got lost just now");
}
