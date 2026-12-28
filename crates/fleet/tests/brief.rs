//! Port of `test/brief.test.ts`. Two differences, both because the TS fakes
//! a method of the concrete `Storage` (`ownerSeenAt`): the storage error is a
//! renamed `fleet_state` table, and the plain error that `sweep` logs is a
//! `cwd` that refuses (the only non-storage error the brief code can meet).

mod common;
#[path = "common/fixtures.rs"]
mod fixtures;
#[path = "common/platform.rs"]
mod platform;

use common::database::open_storage;
use common::support::{Setup, call, run};
use common::{FleetFixture, agent_file, files, temp_dir, write_fleet};
use fixtures::{bound_herdr, storage_error, subset};
use fleet::config::schema::{AgentSpec, HarnessKind, HarnessProfile};
use fleet::daemon::brief::{
    BriefDeps, Briefs, HidIdle, changelog, create_briefs, synthesis_of, synthesis_prompt,
};
use fleet::daemon::daemon::{DaemonOneShotResult, OneShotRequest, start_daemon};
use fleet::daemon::exchange::INTERLOCUTOR;
use fleet::daemon::socket::{CallError, CallResult};
use fleet::daemon::ticks::RunOneShot;
use fleet::harness::run::{OneShotOutcome, OneShotResult};
use fleet::host::idle::parse_idle;
use fleet::storage::db::{
    BriefRecord, BriefStatus, BriefSynthesis, EffectEnd, EffectFields, NewBrief, NewProposal,
    NewQuestion, NewThread, NewTick, PrState, ProposalDecision, ProposalStatus, QuestionAnswer,
    QuestionFrom, QuestionOption, RejectReason, Resolved, Storage, ThreadFields, ThreadPr,
    ThreadResolution, ThreadState, TickOutcome,
};
use fleet::time::{iso_string, parse_ms};
use platform::{fake_herdr, install_fake_harness, wait_for};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;
use tempfile::TempDir;
use tokio::sync::oneshot;

const HOUR: i64 = 3_600_000;
const ROLE: &str = "You are my chief of staff.";
const REPLY: &str = "First line.\n\n  Second\tline.  \nThird line.\nFourth line.";

fn now() -> i64 {
    parse_ms("2026-10-17T10:00:00.000Z").expect("time")
}

fn iso(ms: i64) -> String {
    iso_string(ms)
}

fn agent() -> AgentSpec {
    AgentSpec {
        harness_profile: None,
        pane_profile: None,
        specialist: None,
        slack: false,
        name: INTERLOCUTOR.to_string(),
        role: ROLE.to_string(),
        harness: HarnessProfile {
            kind: HarnessKind::Claude,
            model: None,
            args: None,
            context_limit: None,
        },
        project: None,
        triggers: Vec::new(),
        tools: Vec::new(),
        autonomy: Vec::new(),
        can_ask: Vec::new(),
        allow: Vec::new(),
    }
}

#[derive(Clone)]
struct Db {
    storage: Rc<Storage>,
    path: PathBuf,
    _dir: Rc<TempDir>,
}

fn fresh() -> Db {
    let dir = temp_dir();
    let path = dir.path().join("fleet.sqlite");
    Db {
        storage: Rc::new(open_storage(&path).expect("open")),
        path,
        _dir: Rc::new(dir),
    }
}

fn ended_tick(storage: &Storage, n: i64, agent: &str, outcome: TickOutcome, at: i64) {
    let tick = NewTick {
        id: format!("tick:{agent}:brief:{n}"),
        agent: agent.to_string(),
        trigger: "brief".to_string(),
        slot: n.to_string(),
        admitted_at: iso(at - 1000),
    };
    storage
        .advance_schedule(agent, "brief", &tick.admitted_at, Some(&tick))
        .expect("advance");
    storage
        .end_tick(&tick.id, outcome, None, &iso(at))
        .expect("end tick");
}

fn proposal(storage: &Storage, id: &str, agent: &str, summary: &str) {
    let (run, _) = storage.begin_run(1).expect("run");
    storage
        .begin_session(
            &format!("s-{id}"),
            run.id,
            "claude",
            None,
            Some(agent),
            None,
            None,
        )
        .expect("session");
    storage
        .record_proposal(&NewProposal {
            id: id.to_string(),
            agent: agent.to_string(),
            project: None,
            chain: format!("s-{id}"),
            digest: id.to_string(),
            session_id: format!("s-{id}"),
            tool: "gh.comment".to_string(),
            args: json!({}),
            summary: summary.to_string(),
            preconditions: Vec::new(),
            status: ProposalStatus::Pending,
            created_at: iso(now() - 10 * HOUR),
            expires_at: iso(now() + 10 * HOUR),
            decision: None,
        })
        .expect("proposal");
}

fn decision(at: i64, reason: Option<RejectReason>) -> ProposalDecision {
    ProposalDecision {
        at: iso(at),
        via: "cli".to_string(),
        reason,
        note: None,
    }
}

fn question(storage: &Storage, id: &str, from: &str, chain: &str, text: &str, keys: &[&str]) {
    storage
        .record_question(&NewQuestion {
            id: id.to_string(),
            from: QuestionFrom::Agent(from.to_string()),
            project: None,
            chain: chain.to_string(),
            digest: id.to_string(),
            session_id: None,
            text: text.to_string(),
            options: keys
                .iter()
                .map(|key| QuestionOption {
                    key: key.to_string(),
                    label: {
                        let mut label = key.to_string();
                        label[..1].make_ascii_uppercase();
                        label
                    },
                })
                .collect(),
            created_at: iso(now() - 7 * HOUR),
        })
        .expect("question");
}

fn answer(storage: &Storage, id: &str, key: Option<&str>, text: Option<&str>, at: i64) {
    storage
        .answer_question(
            id,
            &QuestionAnswer {
                key: key.map(str::to_string),
                text: text.map(str::to_string),
                at: iso(at),
            },
        )
        .expect("answer");
}

fn result(
    outcome: OneShotOutcome,
    exit_code: Option<i32>,
    text: Option<&str>,
    error: Option<&str>,
) -> DaemonOneShotResult {
    DaemonOneShotResult::Done {
        result: OneShotResult {
            outcome,
            exit_code,
            text: text.map(str::to_string),
            usage: None,
            error: error.map(str::to_string),
        },
        session_id: None,
    }
}

fn ok_reply() -> DaemonOneShotResult {
    result(OneShotOutcome::Ok, Some(0), Some(REPLY), None)
}

fn replying(outcome: CallResult<DaemonOneShotResult>) -> RunOneShot {
    Rc::new(move |_| {
        let outcome = outcome.clone();
        Box::pin(async move { outcome })
    })
}

#[derive(Default)]
struct Opts {
    no_agent: bool,
    hid: Option<HidIdle>,
    sweep_ms: Option<u64>,
    cwd_error: Option<&'static str>,
}

struct Harness {
    db: Db,
    log: Rc<RefCell<Vec<String>>>,
    fatal: Rc<RefCell<Vec<String>>>,
    requests: Rc<RefCell<Vec<OneShotRequest>>>,
    clock: Rc<Cell<i64>>,
    idle: Rc<RefCell<Result<i64, String>>>,
    reply: Rc<RefCell<RunOneShot>>,
    release: Rc<RefCell<Option<oneshot::Sender<DaemonOneShotResult>>>>,
    briefs: Rc<Briefs>,
}

impl Harness {
    fn storage(&self) -> &Storage {
        &self.db.storage
    }

    fn set_idle(&self, ms: i64) {
        *self.idle.borrow_mut() = Ok(ms);
    }

    fn set_idle_error(&self, text: &str) {
        *self.idle.borrow_mut() = Err(text.to_string());
    }

    fn reply_with(&self, reply: RunOneShot) {
        *self.reply.borrow_mut() = reply;
    }

    /// A reply that waits for [`Harness::release`].
    fn hold(&self) {
        let slot = Rc::clone(&self.release);
        self.reply_with(Rc::new(move |_| {
            let (sender, receiver) = oneshot::channel();
            *slot.borrow_mut() = Some(sender);
            Box::pin(async move { Ok(receiver.await.expect("released")) })
        }));
    }

    fn release(&self, result: DaemonOneShotResult) {
        let sender = self.release.borrow_mut().take().expect("a held request");
        assert!(sender.send(result).is_ok(), "the request is gone");
    }

    fn requests(&self) -> usize {
        self.requests.borrow().len()
    }

    fn latest(&self) -> BriefRecord {
        self.storage()
            .latest_brief()
            .expect("latest brief")
            .expect("a brief")
    }

    fn logged(&self) -> Vec<String> {
        self.log.borrow().clone()
    }
}

fn harness_on(db: &Db, opts: Opts) -> Harness {
    let log = Rc::new(RefCell::new(Vec::<String>::new()));
    let fatal = Rc::new(RefCell::new(Vec::<String>::new()));
    let requests = Rc::new(RefCell::new(Vec::<OneShotRequest>::new()));
    let clock = Rc::new(Cell::new(now()));
    let idle = Rc::new(RefCell::new(Ok(0)));
    let reply: Rc<RefCell<RunOneShot>> = Rc::new(RefCell::new(replying(Ok(ok_reply()))));
    let hid: HidIdle = opts.hid.unwrap_or_else(|| {
        let idle = Rc::clone(&idle);
        Rc::new(move || {
            let idle = idle.borrow().clone();
            Box::pin(async move { idle })
        })
    });
    let cwd_error = opts.cwd_error;
    let briefs = create_briefs(BriefDeps {
        storage: Rc::clone(&db.storage),
        agent: if opts.no_agent { None } else { Some(agent()) },
        cwd: Rc::new(move |spec| match cwd_error {
            Some(text) => Err(text.to_string()),
            None => Ok(format!("/agents/{}", spec.name)),
        }),
        run_one_shot: {
            let requests = Rc::clone(&requests);
            let reply = Rc::clone(&reply);
            Rc::new(move |request| {
                requests.borrow_mut().push(request.clone());
                let reply = reply.borrow().clone();
                reply(request)
            })
        },
        hid_idle: hid,
        log: {
            let log = Rc::clone(&log);
            Rc::new(move |line| log.borrow_mut().push(line.to_string()))
        },
        on_fatal: {
            let fatal = Rc::clone(&fatal);
            Rc::new(move |error| fatal.borrow_mut().push(error.message().to_string()))
        },
        sweep_ms: opts.sweep_ms,
        away_ms: None,
        now: {
            let clock = Rc::clone(&clock);
            Some(Rc::new(move || clock.get()))
        },
    });
    Harness {
        db: db.clone(),
        log,
        fatal,
        requests,
        clock,
        idle,
        reply,
        release: Rc::new(RefCell::new(None)),
        briefs,
    }
}

fn harness() -> Harness {
    harness_on(&fresh(), Opts::default())
}

async fn settled() {
    tokio::time::sleep(Duration::from_millis(50)).await;
}

fn texts(lines: &[&str]) -> Vec<String> {
    lines.iter().map(|line| line.to_string()).collect()
}

fn resolved_thread(
    storage: &Storage,
    id: &str,
    slug: &str,
    pr: Option<i64>,
    resolution: ThreadResolution,
) -> String {
    storage
        .record_thread(&NewThread {
            id: id.into(),
            project: "p1".into(),
            slug: slug.into(),
            repo: None,
            dir: "/d".into(),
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
        .expect("thread");
    storage
        .set_thread_state(id, ThreadState::Working, &ThreadFields::default())
        .expect("working");
    if let Some(number) = pr {
        storage
            .set_thread_pr(
                id,
                Some(&ThreadPr {
                    number,
                    url: format!("https://github.com/o/r/pull/{number}"),
                    state: PrState::Merged,
                    waiting: None,
                }),
            )
            .expect("pr");
    }
    std::thread::sleep(Duration::from_millis(3));
    storage
        .resolve_thread(
            id,
            &Resolved {
                resolution,
                head: None,
                kept: None,
            },
        )
        .expect("resolve")
        .expect("resolved")
        .resolved_at
        .expect("resolved at")
}

// it: lists the threads resolved in the window, oldest first, with their resolution and PR
#[test]
fn lists_the_threads_resolved_in_the_window_oldest_first_with_their_resolution_and_pr() {
    let db = fresh();
    let storage = &*db.storage;
    let since = resolved_thread(storage, "t0", "before", None, ThreadResolution::Done);
    resolved_thread(storage, "t1", "login", Some(12), ThreadResolution::Merged);
    resolved_thread(storage, "t2", "docs", None, ThreadResolution::Owner);
    let until = resolved_thread(storage, "t3", "spike", None, ThreadResolution::Done);
    resolved_thread(storage, "t4", "after", None, ThreadResolution::Closed);
    let lines = changelog(storage, &since, &until).expect("changelog");
    assert_eq!(
        lines,
        texts(&[
            "p1/login: merged, PR #12",
            "p1/docs: owner",
            "p1/spike: done"
        ])
    );
}

// it: names a thread asker of an answered question as project/slug in the changelog
#[test]
fn names_a_thread_asker_of_an_answered_question_as_project_slug() {
    let db = fresh();
    let storage = &*db.storage;
    storage
        .record_thread(&NewThread {
            id: "t1".into(),
            project: "p1".into(),
            slug: "login".into(),
            repo: None,
            dir: "/d".into(),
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
        .expect("thread");
    question(storage, "q1", "alpha", "c1", "Ship it?", &[]);
    storage
        .record_question(&NewQuestion {
            id: "q2".into(),
            from: QuestionFrom::Thread("t1".into()),
            project: None,
            chain: "c2".into(),
            digest: "q2".into(),
            session_id: None,
            text: "Which?".into(),
            options: Vec::new(),
            created_at: iso(now() - 7 * HOUR),
        })
        .expect("question");
    answer(storage, "q1", Some("yes"), None, now() - 3 * HOUR);
    answer(storage, "q2", None, Some("this"), now() - 2 * HOUR);
    let lines = changelog(storage, &iso(now() - 8 * HOUR), &iso(now())).expect("changelog");
    assert_eq!(
        lines,
        vec![
            "alpha: answered — Ship it? → yes".to_string(),
            "p1/login: answered — Which? → this".to_string(),
        ]
    );
}

// it: lists decided proposals, answered questions and tick counts, oldest first, cleaned and cut
#[test]
fn lists_decided_proposals_answered_questions_and_tick_counts_oldest_first_cleaned_and_cut() {
    let db = fresh();
    let storage = &*db.storage;
    let since = iso(now() - 8 * HOUR);
    let until = iso(now());
    proposal(storage, "p-ok", "alpha", "post p-ok");
    proposal(
        storage,
        "p-no",
        "beta",
        &format!("a\u{7}\n{}", "long ".repeat(60)),
    );
    proposal(storage, "p-fail", "alpha", "post p-fail");
    storage
        .decide_proposal(
            "p-no",
            ProposalStatus::Rejected,
            &decision(now() - 6 * HOUR, Some(RejectReason::Wrong)),
        )
        .expect("decide");
    storage
        .decide_proposal(
            "p-ok",
            ProposalStatus::Approved,
            &decision(now() - 5 * HOUR, None),
        )
        .expect("decide");
    storage
        .decide_proposal(
            "p-fail",
            ProposalStatus::Approved,
            &decision(now() - 9 * HOUR, None),
        )
        .expect("decide");
    storage.begin_effect("p-fail").expect("begin effect");
    storage
        .end_effect(
            "p-fail",
            EffectEnd::Failed,
            &EffectFields {
                external_ref: None,
                failure: Some("HTTP 500".to_string()),
            },
            &iso(now() - 4 * HOUR),
        )
        .expect("end effect");
    question(storage, "q1", "alpha", "c1", "Ship it?", &["yes"]);
    question(storage, "q2", "beta", "c2", "Why?", &[]);
    question(
        storage,
        "b1",
        "alpha",
        "breaker:brief",
        "Pause alpha?",
        &["continue"],
    );
    question(storage, "q3", "beta", "c3", "Seen?", &[]);
    answer(storage, "q3", None, None, now() - HOUR);
    answer(storage, "q2", None, Some("because"), now() - 2 * HOUR);
    answer(storage, "q1", Some("yes"), None, now() - 3 * HOUR);
    answer(storage, "b1", Some("continue"), None, now() - 3 * HOUR);
    ended_tick(storage, 1, "beta", TickOutcome::Timeout, now() - 4 * HOUR);
    ended_tick(storage, 2, "alpha", TickOutcome::Error, now() - 3 * HOUR);
    ended_tick(storage, 3, "alpha", TickOutcome::Ok, now() - 2 * HOUR);
    ended_tick(
        storage,
        4,
        "alpha",
        TickOutcome::OutputTooLarge,
        now() - HOUR,
    );
    ended_tick(storage, 5, "alpha", TickOutcome::Ok, now() - HOUR);
    ended_tick(storage, 6, "alpha", TickOutcome::Ok, now() - 9 * HOUR);
    let lines = changelog(storage, &since, &until).expect("changelog");
    let long: String = "long ".repeat(40).chars().take(198).collect();
    assert_eq!(
        lines,
        vec![
            format!("beta: rejected gh.comment p-no — a {long} (wrong)"),
            "alpha: approved gh.comment p-ok — post p-ok".to_string(),
            "alpha: failed gh.comment p-fail — post p-fail: HTTP 500".to_string(),
            "alpha: answered — Ship it? → yes".to_string(),
            "beta: answered — Why? → because".to_string(),
            "beta: answered — Seen? → ".to_string(),
            "beta: 1 ticks (1 timeout)".to_string(),
            "alpha: 4 ticks (2 ok, 1 error, 1 output-too-large)".to_string(),
        ]
    );
    assert_eq!(
        changelog(storage, &until, &iso(now() + HOUR)).expect("changelog"),
        Vec::<String>::new()
    );
}

// it: cuts each list to 100 lines with the rest counted
#[test]
fn cuts_each_list_to_100_lines_with_the_rest_counted() {
    let db = fresh();
    let storage = &*db.storage;
    for n in 0..102_i64 {
        let id = format!("p{n:03}");
        proposal(storage, &id, "alpha", &format!("post {id}"));
        storage
            .decide_proposal(
                &id,
                ProposalStatus::Approved,
                &decision(now() - HOUR + n * 1000, None),
            )
            .expect("decide");
        question(
            storage,
            &format!("q{n}"),
            "alpha",
            &format!("c{n}"),
            &format!("question {n}"),
            &[],
        );
        answer(
            storage,
            &format!("q{n}"),
            None,
            Some("ok"),
            now() - HOUR + n * 1000,
        );
        ended_tick(
            storage,
            n,
            &format!("agent{n:03}"),
            TickOutcome::Ok,
            now() - HOUR,
        );
    }
    let lines = changelog(storage, &iso(now() - 2 * HOUR), &iso(now())).expect("changelog");
    assert_eq!(lines.len(), 303);
    assert_eq!(lines[0], "alpha: approved gh.comment p000 — post p000");
    assert_eq!(lines[99], "alpha: approved gh.comment p099 — post p099");
    assert_eq!(lines[100], "… and 2 more");
    assert_eq!(lines[101], "alpha: answered — question 0 → ok");
    assert_eq!(lines[201], "… and 2 more");
    assert_eq!(lines[202], "agent000: 1 ticks (1 ok)");
    assert_eq!(lines[301], "agent099: 1 ticks (1 ok)");
    assert_eq!(lines[302], "… and 2 more");
}

// it: asks chief-of-staff for three lines over the changes as JSON, after its role
#[test]
fn asks_chief_of_staff_for_three_lines_over_the_changes_as_json_after_its_role() {
    let prompt = synthesis_prompt(
        ROLE,
        &BriefRecord {
            id: "b1".to_string(),
            since: iso(now() - 30 * HOUR),
            until: iso(now()),
            created_at: iso(now()),
            changes: texts(&["alpha: 1 ticks (1 ok)"]),
            synthesis: None,
            status: BriefStatus::Pending,
            note: Some("synthesis pending".to_string()),
        },
    );
    let lines: Vec<&str> = prompt.split('\n').collect();
    assert_eq!(
        lines,
        vec![
            ROLE,
            "",
            &format!(
                "You are chief-of-staff, writing the brief for the owner, back after 30 h away (since {}).",
                iso(now() - 30 * HOUR)
            ),
            "Write exactly three short lines that synthesize the changes below for the owner: plain text, no heading, no list markers.",
            "Reply with the three lines only; do not run commands.",
            "Changes, as JSON: [\"alpha: 1 ticks (1 ok)\"]",
        ]
    );
}

fn synthesis(
    status: BriefStatus,
    synthesis: Option<Vec<String>>,
    note: Option<&str>,
) -> BriefSynthesis {
    BriefSynthesis {
        status,
        synthesis,
        note: note.map(str::to_string),
    }
}

// it: keeps the first three non-empty lines of a reply, fails on an empty reply or an error, and waits on a pause or a stop
#[test]
fn keeps_the_first_three_non_empty_lines_of_a_reply_fails_on_an_empty_reply_or_an_error_and_waits_on_a_pause_or_a_stop()
 {
    let long_reply = format!("{REPLY}\n{}", "x".repeat(300));
    assert_eq!(
        synthesis_of(&result(
            OneShotOutcome::Ok,
            Some(0),
            Some(&long_reply),
            None
        )),
        synthesis(
            BriefStatus::Done,
            Some(texts(&["First line.", "Second line.", "Third line."])),
            None
        )
    );
    assert_eq!(
        synthesis_of(&result(
            OneShotOutcome::Ok,
            Some(0),
            Some(&"x".repeat(300)),
            None
        ))
        .synthesis,
        Some(vec!["x".repeat(200)])
    );
    for reply in [
        result(OneShotOutcome::Ok, Some(0), Some(" \n\u{7}\n"), None),
        result(OneShotOutcome::Ok, Some(0), None, None),
    ] {
        assert_eq!(
            synthesis_of(&reply),
            synthesis(
                BriefStatus::Failed,
                None,
                Some("synthesis failed: empty reply")
            )
        );
    }
    assert_eq!(
        synthesis_of(&result(OneShotOutcome::Timeout, None, None, None)),
        synthesis(BriefStatus::Failed, None, Some("synthesis failed: timeout"))
    );
    assert_eq!(
        synthesis_of(&result(
            OneShotOutcome::Error,
            Some(1),
            None,
            Some("exit 1")
        ))
        .note,
        Some("synthesis failed: error: exit 1".to_string())
    );
    assert_eq!(
        synthesis_of(&DaemonOneShotResult::Paused),
        synthesis(
            BriefStatus::Retry,
            None,
            Some("synthesis waits: the fleet is paused")
        )
    );
    assert_eq!(
        synthesis_of(&result(OneShotOutcome::Interrupted, None, None, None)),
        synthesis(
            BriefStatus::Retry,
            None,
            Some("synthesis waits: the daemon stopped")
        )
    );
}

// it: stores the first input time, moves it forward only, and records a brief on a return of 4 hours with its synthesis
#[test]
fn stores_the_first_input_time_moves_it_forward_only_and_records_a_brief_on_a_return_of_4_hours_with_its_synthesis()
 {
    run(async {
        let h = harness();
        let seen = || h.storage().owner_seen_at().expect("seen");
        h.set_idle(HOUR);
        h.briefs.sweep().await;
        assert_eq!(seen(), Some(iso(now() - HOUR)));
        assert_eq!(h.storage().latest_brief().expect("brief"), None);
        h.clock.set(now() + HOUR);
        h.set_idle(3 * HOUR);
        h.briefs.sweep().await;
        assert_eq!(seen(), Some(iso(now() - HOUR)));
        h.set_idle(HOUR);
        h.briefs.sweep().await;
        assert_eq!(seen(), Some(iso(now())));
        ended_tick(h.storage(), 1, "alpha", TickOutcome::Ok, now() + 2 * HOUR);
        h.clock.set(now() + 4 * HOUR);
        h.set_idle(1);
        h.briefs.sweep().await;
        assert_eq!(h.storage().latest_brief().expect("brief"), None);
        assert_eq!(seen(), Some(iso(now() + 4 * HOUR - 1)));
        ended_tick(h.storage(), 2, "alpha", TickOutcome::Ok, now() + 5 * HOUR);
        h.hold();
        h.clock.set(now() + 9 * HOUR);
        h.set_idle(0);
        h.briefs.sweep().await;
        let recorded = h.latest();
        assert_eq!(
            recorded,
            BriefRecord {
                id: recorded.id.clone(),
                since: iso(now() + 4 * HOUR - 1),
                until: iso(now() + 9 * HOUR),
                created_at: iso(now() + 9 * HOUR),
                changes: texts(&["alpha: 1 ticks (1 ok)"]),
                synthesis: None,
                status: BriefStatus::Pending,
                note: Some("synthesis pending".to_string()),
            }
        );
        assert_eq!(seen(), Some(iso(now() + 9 * HOUR)));
        assert!(
            h.logged()
                .contains(&format!("brief {}: back after 5 h, 1 changes", recorded.id))
        );
        h.briefs.sweep().await;
        assert_eq!(h.requests(), 1);
        {
            let requests = h.requests.borrow();
            let request = &requests[0];
            assert_eq!(request.harness, agent().harness);
            assert_eq!(request.prompt, synthesis_prompt(ROLE, &recorded));
            assert_eq!(request.cwd, format!("/agents/{INTERLOCUTOR}"));
            assert_eq!(request.timeout_ms, 120_000);
            assert_eq!(request.agent.as_deref(), Some(INTERLOCUTOR));
            assert_eq!(request.chain.as_deref(), Some(recorded.id.as_str()));
            assert_eq!(request.stack, None);
        }
        h.release(ok_reply());
        wait_for(|| h.latest().status == BriefStatus::Done, 5_000).await;
        let done = h.latest();
        assert_eq!(
            done.synthesis,
            Some(texts(&["First line.", "Second line.", "Third line."]))
        );
        assert_eq!(done.note, None);
        assert_eq!(
            h.logged().last().cloned(),
            Some(format!("brief {}: synthesis done", recorded.id))
        );
        h.briefs.sweep().await;
        assert_eq!(h.requests(), 1);
        assert!(h.fatal.borrow().is_empty());
    });
}

/// A harness whose idle time is what `logind` says at the time of its clock.
fn harness_with_hint() -> (Harness, Rc<RefCell<String>>) {
    let hint = Rc::new(RefCell::new(hint("no", 0)));
    let clock: Rc<RefCell<Option<Rc<Cell<i64>>>>> = Rc::default();
    let h = harness_on(
        &fresh(),
        Opts {
            hid: Some({
                let (hint, clock) = (Rc::clone(&hint), Rc::clone(&clock));
                Rc::new(move || {
                    let now = clock.borrow().as_ref().expect("clock").get();
                    let idle = parse_idle(&hint.borrow(), now);
                    Box::pin(async move { idle })
                })
            }),
            ..Opts::default()
        },
    );
    *clock.borrow_mut() = Some(Rc::clone(&h.clock));
    (h, hint)
}

fn hint(idle: &str, since: i64) -> String {
    format!("IdleHint={idle}\nIdleSinceHint={}\n", since * 1000)
}

#[test]
fn the_hint_of_logind_records_one_brief_when_the_owner_comes_back() {
    run(async {
        let (h, logind) = harness_with_hint();
        let seen = || h.storage().owner_seen_at().expect("seen");
        let brief = || h.storage().latest_brief().expect("brief");
        h.briefs.sweep().await;
        assert_eq!(seen(), Some(iso(now())));

        *logind.borrow_mut() = hint("yes", now() + HOUR);
        h.clock.set(now() + 6 * HOUR);
        h.briefs.sweep().await;
        assert_eq!(seen(), Some(iso(now() + HOUR)));
        assert_eq!(brief(), None, "still away");

        *logind.borrow_mut() = hint("yes", 0);
        h.briefs.sweep().await;
        assert_eq!(seen(), Some(iso(now() + HOUR)));
        assert_eq!(brief(), None);

        *logind.borrow_mut() = hint("no", now() + 7 * HOUR);
        h.clock.set(now() + 7 * HOUR);
        h.briefs.sweep().await;
        let recorded = h.latest();
        assert_eq!(recorded.since, iso(now() + HOUR));
        assert_eq!(recorded.until, iso(now() + 7 * HOUR));
        h.briefs.sweep().await;
        assert_eq!(h.latest().id, recorded.id);
        assert!(h.fatal.borrow().is_empty());
    });
}

#[test]
fn a_clock_step_while_away_skips_a_sample_or_gives_one_early_brief() {
    run(async {
        let (h, logind) = harness_with_hint();
        let seen = || h.storage().owner_seen_at().expect("seen");
        let brief = || h.storage().latest_brief().expect("brief");
        h.briefs.sweep().await;

        *logind.borrow_mut() = hint("yes", now() + HOUR);
        h.clock.set(now() - HOUR);
        h.briefs.sweep().await;
        assert_eq!(seen(), Some(iso(now())));
        assert_eq!(brief(), None);
        assert!(
            h.logged()
                .iter()
                .any(|line| line.contains("logind's idle hint is in the future"))
        );

        h.clock.set(now() + 6 * HOUR);
        h.briefs.sweep().await;
        assert_eq!(brief(), None);
        *logind.borrow_mut() = hint("no", 0);
        h.briefs.sweep().await;
        let early = h.latest();
        h.clock.set(now() + 2 * HOUR);
        h.briefs.sweep().await;
        h.clock.set(now() + 7 * HOUR);
        h.briefs.sweep().await;
        assert_eq!(h.latest().id, early.id);
        assert!(h.fatal.borrow().is_empty());
    });
}

// it: records an empty brief as done with no one-shot
#[test]
fn records_an_empty_brief_as_done_with_no_one_shot() {
    run(async {
        let h = harness();
        h.storage()
            .set_owner_seen_at(&iso(now() - 30 * 24 * HOUR))
            .expect("seen");
        h.briefs.sweep().await;
        let brief = h.latest();
        assert_eq!(brief.changes, Vec::<String>::new());
        assert_eq!(brief.status, BriefStatus::Done);
        assert_eq!(brief.synthesis, None);
        assert_eq!(
            brief.note.as_deref(),
            Some("Nothing changed while you were away.")
        );
        assert_eq!(h.requests(), 0);
    });
}

// it: waits without an interlocutor or while paused, then resumes the synthesis, and keeps a failure final
#[test]
fn waits_without_an_interlocutor_or_while_paused_then_resumes_the_synthesis_and_keeps_a_failure_final()
 {
    run(async {
        let db = fresh();
        let storage = &*db.storage;
        storage
            .set_owner_seen_at(&iso(now() - 5 * HOUR))
            .expect("seen");
        ended_tick(storage, 1, "alpha", TickOutcome::Ok, now() - HOUR);
        let alone = harness_on(
            &db,
            Opts {
                no_agent: true,
                ..Opts::default()
            },
        );
        alone.briefs.sweep().await;
        let brief = alone.latest();
        assert_eq!(brief.status, BriefStatus::Retry);
        assert_eq!(
            brief.note.as_deref(),
            Some("no synthesis: add agents/chief-of-staff.md")
        );
        alone.briefs.sweep().await;
        assert_eq!(alone.requests(), 0);
        alone.briefs.stop().await;
        let h = harness_on(&db, Opts::default());
        storage.set_paused(true).expect("pause");
        h.briefs.sweep().await;
        let brief = h.latest();
        assert_eq!(brief.status, BriefStatus::Retry);
        assert_eq!(
            brief.note.as_deref(),
            Some("synthesis waits: the fleet is paused")
        );
        h.briefs.sweep().await;
        assert_eq!(h.requests(), 0);
        storage.set_paused(false).expect("resume");
        h.reply_with(replying(Ok(DaemonOneShotResult::Paused)));
        h.briefs.sweep().await;
        settled().await;
        assert_eq!(h.requests(), 1);
        assert_eq!(
            h.latest().note.as_deref(),
            Some("synthesis waits: the fleet is paused")
        );
        h.reply_with(replying(Ok(result(
            OneShotOutcome::Interrupted,
            None,
            None,
            None,
        ))));
        h.briefs.sweep().await;
        settled().await;
        let brief = h.latest();
        assert_eq!(brief.status, BriefStatus::Retry);
        assert_eq!(
            brief.note.as_deref(),
            Some("synthesis waits: the daemon stopped")
        );
        h.reply_with(replying(Err(CallError::other("spawn refused"))));
        h.briefs.sweep().await;
        settled().await;
        let brief = h.latest();
        assert_eq!(brief.status, BriefStatus::Failed);
        assert_eq!(brief.synthesis, None);
        assert_eq!(
            brief.note.as_deref(),
            Some("synthesis failed: error: spawn refused")
        );
        h.briefs.sweep().await;
        settled().await;
        assert_eq!(h.requests(), 3);
    });
}

// it: resumes a pending synthesis left by a daemon that died
#[test]
fn resumes_a_pending_synthesis_left_by_a_daemon_that_died() {
    run(async {
        let db = fresh();
        db.storage
            .record_brief(&NewBrief {
                id: "b1".to_string(),
                since: iso(now() - 9 * HOUR),
                until: iso(now() - HOUR),
                created_at: iso(now() - HOUR),
                changes: texts(&["alpha: 1 ticks (1 ok)"]),
                status: BriefStatus::Pending,
                note: "synthesis pending".to_string(),
                seen_at: iso(now() - HOUR),
            })
            .expect("brief");
        let h = harness_on(&db, Opts::default());
        h.briefs.sweep().await;
        settled().await;
        let chains: Vec<Option<String>> = h
            .requests
            .borrow()
            .iter()
            .map(|request| request.chain.clone())
            .collect();
        assert_eq!(chains, vec![Some("b1".to_string())]);
        assert_eq!(h.latest().status, BriefStatus::Done);
    });
}

// it: logs an unreadable idle time once per error in a row and skips the sample
#[test]
fn logs_an_unreadable_idle_time_once_per_error_in_a_row_and_skips_the_sample() {
    run(async {
        let h = harness();
        h.set_idle_error("no HIDIdleTime in the ioreg output");
        h.briefs.sweep().await;
        h.briefs.sweep().await;
        h.set_idle_error("ioreg timed out after 5000 ms");
        h.briefs.sweep().await;
        h.set_idle(0);
        h.briefs.sweep().await;
        h.set_idle_error("ioreg timed out after 5000 ms");
        h.briefs.sweep().await;
        assert_eq!(
            h.logged(),
            texts(&[
                "brief: cannot read the idle time: no HIDIdleTime in the ioreg output",
                "brief: cannot read the idle time: ioreg timed out after 5000 ms",
                "brief: cannot read the idle time: ioreg timed out after 5000 ms",
            ])
        );
        assert_eq!(h.storage().owner_seen_at().expect("seen"), Some(iso(now())));
    });
}

/// Run `sql` on a second connection to the database of `db`.
fn sql(db: &Db, statement: &str) {
    rusqlite::Connection::open(&db.path)
        .expect("open")
        .execute_batch(statement)
        .expect("sql");
}

// it: passes a storage error to onFatal and stops, logs any other error, and sweeps on its timer until stopped
#[test]
fn passes_a_storage_error_to_on_fatal_and_stops_logs_any_other_error_and_sweeps_on_its_timer_until_stopped()
 {
    run(async {
        // The TS throws a `TypeError` from `ownerSeenAt`; here the one error
        // that is not a storage error is a `cwd` that refuses.
        let other = fresh();
        other
            .storage
            .set_owner_seen_at(&iso(now() - 5 * HOUR))
            .expect("seen");
        ended_tick(&other.storage, 1, "alpha", TickOutcome::Ok, now() - HOUR);
        let plain = harness_on(
            &other,
            Opts {
                cwd_error: Some("not a storage error"),
                ..Opts::default()
            },
        );
        plain.briefs.sweep().await;
        settled().await;
        assert_eq!(
            plain.logged().last().map(String::as_str),
            Some("brief: not a storage error")
        );
        assert!(plain.fatal.borrow().is_empty());

        let broken = fresh();
        let h = harness_on(&broken, Opts::default());
        sql(&broken, "ALTER TABLE fleet_state RENAME TO fleet_state_off");
        h.briefs.sweep().await;
        assert_eq!(h.fatal.borrow().len(), 1);
        sql(&broken, "ALTER TABLE fleet_state_off RENAME TO fleet_state");
        h.briefs.sweep().await;
        assert_eq!(h.storage().owner_seen_at().expect("seen"), None);

        let failing = harness();
        failing
            .storage()
            .set_owner_seen_at(&iso(now() - 5 * HOUR))
            .expect("seen");
        ended_tick(failing.storage(), 1, "alpha", TickOutcome::Ok, now() - HOUR);
        failing.reply_with(replying(Err(storage_error())));
        failing.briefs.sweep().await;
        settled().await;
        assert_eq!(failing.fatal.borrow().len(), 1);

        let samples = Rc::new(Cell::new(0_usize));
        let counter = Rc::clone(&samples);
        let timed = harness_on(
            &fresh(),
            Opts {
                sweep_ms: Some(5),
                hid: Some(Rc::new(move || {
                    counter.set(counter.get() + 1);
                    Box::pin(async { Ok(0) })
                })),
                ..Opts::default()
            },
        );
        timed.briefs.start();
        wait_for(|| samples.get() >= 3, 5_000).await;
        timed.briefs.stop().await;
        let count = samples.get();
        tokio::time::sleep(Duration::from_millis(30)).await;
        assert_eq!(samples.get(), count);
        timed.briefs.sweep().await;
        assert_eq!(samples.get(), count);
    });
}

// it: waits for a running synthesis on stop and writes its result
#[test]
fn waits_for_a_running_synthesis_on_stop_and_writes_its_result() {
    run(async {
        let h = harness();
        h.storage()
            .set_owner_seen_at(&iso(now() - 5 * HOUR))
            .expect("seen");
        ended_tick(h.storage(), 1, "alpha", TickOutcome::Ok, now() - HOUR);
        h.hold();
        h.briefs.sweep().await;
        let stopping = h.briefs.stop();
        h.release(result(OneShotOutcome::Interrupted, None, None, None));
        stopping.await;
        assert_eq!(
            h.latest().note.as_deref(),
            Some("synthesis waits: the daemon stopped")
        );
    });
}

// it: resumes a waiting synthesis while the idle time is unreadable, notes a pause that interrupts it, and logs only a synthesis it wrote
#[test]
fn resumes_a_waiting_synthesis_while_the_idle_time_is_unreadable_notes_a_pause_that_interrupts_it_and_logs_only_a_synthesis_it_wrote()
 {
    run(async {
        let h = harness();
        h.storage()
            .set_owner_seen_at(&iso(now() - 5 * HOUR))
            .expect("seen");
        ended_tick(h.storage(), 1, "alpha", TickOutcome::Ok, now() - HOUR);
        h.hold();
        h.briefs.sweep().await;
        let id = h.latest().id;
        h.storage().set_paused(true).expect("pause");
        h.release(result(OneShotOutcome::Interrupted, None, None, None));
        settled().await;
        let brief = h.latest();
        assert_eq!(brief.status, BriefStatus::Retry);
        assert_eq!(
            brief.note.as_deref(),
            Some("synthesis waits: the fleet is paused")
        );
        h.storage().set_paused(false).expect("resume");
        h.set_idle_error("ioreg timed out after 5000 ms");
        h.briefs.sweep().await;
        assert_eq!(h.requests(), 2);
        h.storage()
            .set_brief_synthesis(
                &id,
                &synthesis(BriefStatus::Failed, None, Some("set elsewhere")),
            )
            .expect("set elsewhere");
        let logged = h.logged().len();
        h.release(ok_reply());
        settled().await;
        assert_eq!(h.latest().note.as_deref(), Some("set elsewhere"));
        assert_eq!(h.logged().len(), logged);
    });
}

// it: skips a sample whose idle time lands after a stop
#[test]
fn skips_a_sample_whose_idle_time_lands_after_a_stop() {
    run(async {
        let pending: Rc<RefCell<Option<oneshot::Sender<i64>>>> = Rc::new(RefCell::new(None));
        let slot = Rc::clone(&pending);
        let h = harness_on(
            &fresh(),
            Opts {
                hid: Some(Rc::new(move || {
                    let (sender, receiver) = oneshot::channel();
                    *slot.borrow_mut() = Some(sender);
                    Box::pin(async move { receiver.await.map_err(|error| error.to_string()) })
                })),
                ..Opts::default()
            },
        );
        // Rust futures are lazy: each call runs on its own task, in order.
        let sweeping = {
            let briefs = Rc::clone(&h.briefs);
            tokio::task::spawn_local(async move { briefs.sweep().await })
        };
        wait_for(|| pending.borrow().is_some(), 5_000).await;
        let stopping = {
            let briefs = Rc::clone(&h.briefs);
            tokio::task::spawn_local(async move { briefs.stop().await })
        };
        settled().await;
        let sender = pending.borrow_mut().take().expect("the idle request");
        assert!(sender.send(0).is_ok());
        sweeping.await.expect("sweep");
        stopping.await.expect("stop");
        assert_eq!(h.storage().owner_seen_at().expect("seen"), None);
    });
}

// it: shows the changelog and chief-of-staff's synthesis on the board after a return
#[test]
fn shows_the_changelog_and_chief_of_staffs_synthesis_on_the_board_after_a_return() {
    run(async {
        let fake = fake_herdr();
        let harness_dir = temp_dir();
        let fake_harness = install_fake_harness(harness_dir.path());
        let herdr = bound_herdr(&fake.binary, &fake.dir);
        let fleet = write_fleet(FleetFixture {
            toml: Some(format!(
                "timezone = \"Europe/Paris\"\n[binaries]\nnode = \"{}\"\nherdr = \"{}\"\nclaude = \"{}\"\n",
                platform::node_path().display(),
                herdr.display(),
                fake_harness.display()
            )),
            agents: files(&[(
                &format!("{INTERLOCUTOR}.md"),
                &agent_file(
                    "harness:\n  kind: claude",
                    "brief You are my chief of staff.",
                ),
            )]),
            projects: None,
        });
        let setup = Setup::with_fleet(fleet);
        let lines = Rc::new(RefCell::new(Vec::<String>::new()));
        let options = || {
            let mut options = setup.options();
            let sink = Rc::clone(&lines);
            options.log = Some(Rc::new(move |line| {
                sink.borrow_mut().push(line.to_string())
            }));
            options.hid_idle = Some(Rc::new(|| Box::pin(async { Ok(0) })));
            options.brief_sweep_ms = Some(60_000);
            options.brief_away_ms = Some(HOUR);
            options
        };
        let first = start_daemon(options()).await.expect("start");
        wait_for(
            || lines.borrow().iter().any(|line| line.contains("started")),
            10_000,
        )
        .await;
        first.stop().await.expect("stop");
        let storage = open_storage(setup.data_dir().join("fleet.sqlite")).expect("open");
        assert!(storage.owner_seen_at().expect("seen").is_some());
        let current = fleet::time::now_ms();
        let away = iso(current - 2 * HOUR);
        storage.set_owner_seen_at(&away).expect("seen");
        ended_tick(&storage, 1, "alpha", TickOutcome::Ok, current - HOUR);
        storage.close().expect("close");
        let daemon = start_daemon(options()).await.expect("start");
        wait_for(
            || {
                lines
                    .borrow()
                    .iter()
                    .any(|line| line.ends_with(": synthesis done"))
            },
            20_000,
        )
        .await;
        let board = call(&daemon.socket_path, json!({"method": "board"})).await;
        assert_eq!(board["ok"], Value::Bool(true));
        subset(
            &board["result"]["brief"],
            &json!({
                "since": away,
                "changes": ["alpha: 1 ticks (1 ok)"],
                "synthesis": [
                    "The fleet kept working while you were away.",
                    "1 changes: alpha: 1 ticks (1 ok).",
                    "Nothing needs you urgently.",
                ],
                "note": null,
            }),
        );
        daemon.stop().await.expect("stop");
    });
}
