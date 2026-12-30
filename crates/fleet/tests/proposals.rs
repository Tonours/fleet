//! Port of `test/proposals.test.ts`. The group driven through the `fleet` CLI
//! runs the real `fleet` binary through the daemon's wrapper.

mod common;
#[path = "common/fixtures.rs"]
mod fixtures;
#[path = "common/platform.rs"]
mod platform;
#[path = "common/sessions.rs"]
mod sessions;

use common::database::open_storage;
use common::support::{Setup, call, run};
use common::{
    FleetFixture, agent_file_default, files, inert_effect, project_file_default, temp_dir,
    write_fleet,
};
use fixtures::subset as fixtures_subset;
use fleet::config::schema::{
    AgentSpec, AutonomyLevel, FleetSpec, HarnessKind, HarnessProfile, ProjectSpec, Rules,
};
use fleet::daemon::asks::{Asks, AsksOptions, create_asks};
use fleet::daemon::daemon::{Daemon, start_daemon};
use fleet::daemon::proposals::{Proposals, ProposalsOptions, create_proposals, proposal_digest};
use fleet::json::sha256_hex;
use fleet::peer::caller::Caller;
use fleet::storage::db::{
    MemoryChange, MemoryScope, NewThread, PaneFields, ProposalDecision, ProposalStatus, SessionEnd,
    SessionOutcome, Storage, ThreadFields, ThreadState,
};
use fleet::time::parse_ms;
use fleet::tools::registry::{ToolEntry, ToolRegistry};
use platform::{install_fake_harness, node_path};
use regex::Regex;
use serde_json::{Value, json};
use sessions::{Files, Ran, argv, owner, session};
use std::cell::Cell;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

const HOUR: i64 = 60 * 60 * 1000;

fn registry() -> Rc<ToolRegistry> {
    let mut registry: ToolRegistry = HashMap::new();
    for name in ["gh.comment", "gh.merge", "fleet.evil"] {
        registry.insert(
            name.to_string(),
            ToolEntry::Effect(Rc::new(inert_effect(name, true))),
        );
    }
    registry.insert(
        "gh.read".to_string(),
        ToolEntry::Read {
            name: "gh.read".to_string(),
        },
    );
    Rc::new(registry)
}

fn claude() -> HarnessProfile {
    HarnessProfile {
        kind: HarnessKind::Claude,
        model: None,
        args: None,
        context_limit: None,
    }
}

fn agent(
    name: &str,
    tools: &[&str],
    autonomy: &[(&str, AutonomyLevel)],
    project: Option<&str>,
) -> AgentSpec {
    AgentSpec {
        harness_profile: None,
        pane_profile: None,
        specialist: None,
        slack: false,
        name: name.into(),
        role: "r".into(),
        harness: claude(),
        project: project.map(str::to_string),
        triggers: Vec::new(),
        tools: tools.iter().map(|tool| (*tool).to_string()).collect(),
        autonomy: autonomy
            .iter()
            .map(|(tool, level)| ((*tool).to_string(), *level))
            .collect(),
        can_ask: Vec::new(),
        allow: Vec::new(),
    }
}

fn spec() -> FleetSpec {
    FleetSpec {
        timezone: "Europe/Paris".into(),
        agents: vec![
            agent(
                "alpha",
                &["gh.comment", "gh.merge", "gh.read", "fleet.evil"],
                &[
                    ("gh.comment", AutonomyLevel::Propose),
                    ("gh.merge", AutonomyLevel::Act),
                    ("fleet.evil", AutonomyLevel::Propose),
                ],
                Some("p1"),
            ),
            agent("beta", &["gh.comment"], &[], Some("p1")),
            agent("ops", &[], &[], None),
            agent(
                "gamma",
                &["gh.comment"],
                &[("gh.comment", AutonomyLevel::Propose)],
                None,
            ),
        ],
        projects: vec![ProjectSpec {
            slug: "p1".into(),
            goal: "goal of p1".into(),
            dir: "/w/p1".into(),
            repos: Vec::new(),
            instructions: String::new(),
            thread_harness: claude(),
            follow_up_profile: None,
            relay: None,
            rules: Rules::default(),
            can_ask: Vec::new(),
            linear: None,
            setup: None,
            worktree: Default::default(),
            queue: None,
            orders: false,
        }]
        .into(),
    }
}

struct Unit {
    storage: Rc<Storage>,
    proposals: Rc<Proposals>,
    asks: Rc<Asks>,
    clock: Rc<Cell<i64>>,
    path: std::path::PathBuf,
    _dir: tempfile::TempDir,
}

impl Unit {
    fn set_status(&self, id: &str, status: &str) {
        let raw = rusqlite::Connection::open(&self.path).expect("open");
        raw.execute(
            "UPDATE proposals SET status = ? WHERE id = ?",
            rusqlite::params![status, id],
        )
        .expect("update");
    }

    fn propose(&self, session: &str, params: Value) -> Result<Value, String> {
        self.proposals
            .propose(session, Some(&params))
            .map(|created| created.to_value())
            .map_err(|error| error.message().to_string())
    }

    fn ok(&self, session: &str, params: Value) -> Value {
        self.propose(session, params).expect("propose")
    }

    fn remember(&self, session: &str, params: Value) -> Result<Value, String> {
        self.proposals
            .remember(session, Some(&params))
            .map(|created| created.to_value())
            .map_err(|error| error.message().to_string())
    }

    fn approve(&self, params: Value) -> Result<Value, String> {
        self.proposals
            .approve(&Caller::Owner, Some(&params))
            .map(|record| serde_json::to_value(record).expect("json"))
            .map_err(|error| error.message().to_string())
    }

    fn reject(&self, params: Value) -> Result<Value, String> {
        self.proposals
            .reject(&Caller::Owner, Some(&params))
            .map(|record| serde_json::to_value(record).expect("json"))
            .map_err(|error| error.message().to_string())
    }

    fn settle(&self, params: Value) -> Result<Value, String> {
        self.proposals
            .settle(&Caller::Owner, Some(&params))
            .map(|record| serde_json::to_value(record).expect("json"))
            .map_err(|error| error.message().to_string())
    }

    fn context(&self, caller: &Caller, params: Value) -> Value {
        self.asks.context(caller, Some(&params)).expect("context")
    }

    fn memory(&self, scope: MemoryScope, owner: &str) -> Vec<Value> {
        self.storage
            .memory(scope, owner, 10)
            .expect("memory")
            .iter()
            .map(|entry| serde_json::to_value(entry).expect("json"))
            .collect()
    }
}

fn unit(ttl_ms: Option<i64>) -> Unit {
    let dir = temp_dir();
    let path = dir.path().join("fleet.sqlite");
    let storage = Rc::new(open_storage(&path).expect("open"));
    let (run, _) = storage.begin_run(1).expect("run");
    for name in ["alpha", "beta", "gamma", "ops"] {
        storage
            .begin_session(name, run.id, "claude", None, Some(name), None, None)
            .expect("session");
    }
    storage
        .begin_session("none", run.id, "claude", None, None, None, None)
        .expect("session");
    let clock = Rc::new(Cell::new(fleet::time::now_ms()));
    let now = {
        let clock = Rc::clone(&clock);
        Rc::new(move || clock.get()) as Rc<dyn Fn() -> i64>
    };
    let mut options = ProposalsOptions::new(Rc::clone(&storage), spec(), registry());
    options.ttl_ms = ttl_ms;
    options.now = Some(Rc::clone(&now));
    let mut asks = AsksOptions::new(Rc::clone(&storage), spec());
    asks.now = Some(now);
    Unit {
        proposals: create_proposals(options),
        asks: create_asks(asks),
        storage,
        clock,
        path,
        _dir: dir,
    }
}

fn comment() -> Value {
    json!({"tool": "gh.comment", "args": {"body": "hi"}, "summary": "Say hi"})
}

fn with(base: Value, extra: Value) -> Value {
    let mut merged = base;
    for (key, value) in extra.as_object().expect("object") {
        merged[key] = value.clone();
    }
    merged
}

fn pr_head() -> Value {
    json!({"kind": "pr-head", "repo": "o/r", "number": 1, "sha": "a".repeat(40)})
}

fn pr_open() -> Value {
    json!({"kind": "pr-open", "repo": "o.x/r_y-z", "number": 2})
}

fn ticket() -> Value {
    json!({"kind": "ticket-updated", "key": "T-1", "updatedAt": "2026-10-16T10:00:00Z"})
}

fn id_of(value: &Value) -> String {
    value["id"].as_str().expect("id").to_string()
}

fn ms(value: &Value, field: &str) -> i64 {
    parse_ms(value[field].as_str().expect("field")).expect("date")
}

fn nest(depth: usize) -> Value {
    let mut value = json!(1);
    for _ in 0..depth {
        value = Value::Array(vec![value]);
    }
    value
}

fn subset(actual: &Value, expected: Value) {
    match (&expected, actual) {
        (Value::Object(want), Value::Object(have)) => {
            for (key, value) in want {
                subset(have.get(key).unwrap_or(&Value::Null), value.clone());
            }
        }
        _ => assert_eq!(actual, &expected),
    }
}

fn ids(value: &Value) -> Vec<String> {
    value["proposals"]
        .as_array()
        .expect("proposals")
        .iter()
        .map(id_of)
        .collect()
}

// it: checks propose in order: session, paused, tool, level, args, summary, preconditions
#[test]
fn checks_propose_in_order_session_paused_tool_level_args_summary_preconditions() {
    let unit = unit(None);
    let fail = |session: &str, params: Value| unit.propose(session, params).unwrap_err();
    assert_eq!(fail("none", json!({})), "session none runs no fleet agent");
    assert_eq!(
        fail("ghost", json!({})),
        "session ghost runs no fleet agent"
    );
    unit.storage.set_paused(true).expect("pause");
    assert_eq!(fail("alpha", json!({})), "fleet is paused");
    assert_eq!(fail("alpha", json!([])), "fleet is paused");
    unit.storage.set_paused(false).expect("resume");
    assert_eq!(fail("alpha", json!({})), "tool must be a string");
    assert_eq!(
        fail("alpha", json!({"tool": "fleet.evil"})),
        "tool fleet.evil is reserved"
    );
    assert_eq!(
        fail("alpha", json!({"tool": "fleet.remember"})),
        "tool fleet.remember is reserved"
    );
    assert_eq!(
        fail("alpha", json!({"tool": "gh.read"})),
        "alpha has no effect tool gh.read"
    );
    assert_eq!(
        fail("alpha", json!({"tool": "gh.close"})),
        "alpha has no effect tool gh.close"
    );
    assert_eq!(
        fail("beta", json!({"tool": "gh.merge"})),
        "beta has no effect tool gh.merge"
    );
    assert_eq!(
        fail("beta", json!({"tool": "gh.comment"})),
        "gh.comment is at prepare for beta; it cannot be proposed"
    );
    let args_error = "proposal args must be 1 to 131072 bytes";
    assert_eq!(fail("alpha", json!({"tool": "gh.comment"})), args_error);
    assert_eq!(
        fail(
            "alpha",
            json!({"tool": "gh.comment", "args": "x".repeat(131071)})
        ),
        args_error
    );
    assert_eq!(
        fail(
            "alpha",
            json!({"tool": "gh.comment", "args": "x".repeat(131070)})
        ),
        "summary must be a string"
    );
    let summary_error =
        "summary must be one line of 1 to 200 characters without control characters";
    for summary in [
        "".to_string(),
        "é".repeat(201),
        "a\rb".into(),
        "a\nb".into(),
        "a\tb".into(),
        "\u{1b}[31mred".into(),
        "a\u{7f}b".into(),
        "a\u{0}b".into(),
    ] {
        assert_eq!(
            fail("alpha", with(comment(), json!({"summary": summary}))),
            summary_error,
            "{summary:?}"
        );
    }
    let long = unit.ok(
        "alpha",
        with(comment(), json!({"summary": "é".repeat(200)})),
    );
    assert_eq!(long["created"], json!(true));
    let big = unit.ok(
        "alpha",
        json!({"tool": "gh.comment", "args": "x".repeat(131070), "summary": "big"}),
    );
    assert_eq!(big["created"], json!(true));
    assert_eq!(
        fail("alpha", with(comment(), json!({"preconditions": {}}))),
        "preconditions must be an array"
    );
    assert_eq!(
        fail(
            "alpha",
            with(comment(), json!({"summary": "", "preconditions": {}}))
        ),
        summary_error
    );
}

// it: refuses args nested deeper than 32 levels without recursion
#[test]
fn refuses_args_nested_deeper_than_32_levels_without_recursion() {
    std::thread::Builder::new()
        .stack_size(512 * 1024 * 1024)
        .spawn(|| {
            let unit = unit(None);
            let stored = unit.ok("alpha", with(comment(), json!({"args": {"a": nest(31)}})));
            assert_eq!(stored["status"], json!("pending"));
            let deep = "proposal args nest deeper than 32 levels";
            for args in [nest(33), json!({"a": nest(32)}), nest(20_000)] {
                assert_eq!(
                    unit.propose("alpha", with(comment(), json!({"args": args}))),
                    Err(deep.into())
                );
            }
        })
        .expect("spawn")
        .join()
        .expect("the test body");
}

// it: validates each precondition kind and field, with its index
#[test]
fn validates_each_precondition_kind_and_field_with_its_index() {
    let unit = unit(None);
    let propose = |preconditions: Value| {
        unit.propose(
            "alpha",
            with(comment(), json!({"preconditions": preconditions})),
        )
    };
    let long_key = with(ticket(), json!({"key": "k".repeat(100)}));
    let all = json!([pr_head(), pr_open(), ticket(), long_key]);
    let stored = propose(all.clone()).expect("stored");
    assert_eq!(stored["preconditions"], all);
    let ten = propose(json!(vec![pr_open(); 10])).expect("ten");
    assert_eq!(ten["created"], json!(true));
    assert_eq!(
        propose(json!(vec![pr_open(); 11])),
        Err("a proposal has at most 10 preconditions".into())
    );
    let repo = |length: usize| {
        with(
            pr_open(),
            json!({"repo": format!("o/{}", "r".repeat(length))}),
        )
    };
    let fits = 131072
        - serde_json::to_string(&json!([repo(0)]))
            .expect("json")
            .len();
    assert_eq!(
        propose(json!([repo(fits)])).expect("fits")["created"],
        json!(true)
    );
    assert_eq!(
        propose(json!([repo(fits + 1)])),
        Err("preconditions must be 1 to 131072 bytes".into())
    );
    let cases: Vec<(Value, &str)> = vec![
        (Value::Null, "must be an object"),
        (json!([]), "must be an object"),
        (json!("pr-open"), "must be an object"),
        (
            json!({"kind": "pr-closed"}),
            "kind must be pr-head, pr-open or ticket-updated",
        ),
        (
            with(pr_head(), json!({"repo": "o"})),
            "repo must be <owner>/<name>",
        ),
        (
            with(pr_head(), json!({"repo": "o/r/x"})),
            "repo must be <owner>/<name>",
        ),
        (
            with(pr_head(), json!({"repo": "o /r"})),
            "repo must be <owner>/<name>",
        ),
        (
            with(pr_head(), json!({"repo": 1})),
            "repo must be <owner>/<name>",
        ),
        (
            with(pr_head(), json!({"number": 0})),
            "number must be a positive integer",
        ),
        (
            with(pr_head(), json!({"number": 1.5})),
            "number must be a positive integer",
        ),
        (
            with(pr_head(), json!({"number": "1"})),
            "number must be a positive integer",
        ),
        (
            with(pr_open(), json!({"number": 9_007_199_254_740_992u64})),
            "number must be a positive integer",
        ),
        (
            with(pr_head(), json!({"sha": "A".repeat(40)})),
            "sha must be 40 lowercase hex characters",
        ),
        (
            with(pr_head(), json!({"sha": "a".repeat(39)})),
            "sha must be 40 lowercase hex characters",
        ),
        (
            with(pr_head(), json!({"sha": "g".repeat(40)})),
            "sha must be 40 lowercase hex characters",
        ),
        (
            with(ticket(), json!({"key": ""})),
            "key must be 1 to 100 characters",
        ),
        (
            with(ticket(), json!({"key": "k".repeat(101)})),
            "key must be 1 to 100 characters",
        ),
        (
            with(ticket(), json!({"updatedAt": "yesterday"})),
            "updatedAt must be a date",
        ),
        (
            with(ticket(), json!({"updatedAt": 5})),
            "updatedAt must be a date",
        ),
        (
            with(pr_open(), json!({"sha": "a".repeat(40)})),
            "unexpected field sha",
        ),
        (
            with(pr_head(), json!({"extra": true})),
            "unexpected field extra",
        ),
        (
            with(ticket(), json!({"repo": "o/r"})),
            "unexpected field repo",
        ),
    ];
    for (entry, reason) in cases {
        assert_eq!(
            propose(json!([pr_open(), entry.clone()])),
            Err(format!("precondition 1: {reason}")),
            "{entry}"
        );
    }
}

// it: stores a proposal pending, an act proposal approved, and dedupes retries whatever their status
#[test]
fn stores_a_proposal_pending_an_act_proposal_approved_and_dedupes_retries_whatever_their_status() {
    let unit = unit(Some(5000));
    let with_pre = with(comment(), json!({"preconditions": [pr_open()]}));
    let first = unit.ok("alpha", with_pre.clone());
    let ulid = Regex::new("^[0-9A-HJKMNP-TV-Z]{26}$").expect("valid pattern");
    assert!(ulid.is_match(first["id"].as_str().expect("id")));
    assert_eq!(ms(&first, "expiresAt"), ms(&first, "createdAt") + 5000);
    assert_eq!(
        first,
        json!({
            "id": first["id"],
            "agent": "alpha",
            "project": "p1",
            "tool": "gh.comment",
            "args": {"body": "hi"},
            "summary": "Say hi",
            "preconditions": [pr_open()],
            "status": "pending",
            "createdAt": first["createdAt"],
            "expiresAt": first["expiresAt"],
            "decision": null,
            "attempts": 0,
            "externalRef": null,
            "settledAt": null,
            "failure": null,
            "created": true,
        })
    );
    let retry = unit.ok(
        "alpha",
        with(with_pre.clone(), json!({"summary": "Say hi again"})),
    );
    let mut expected = first.clone();
    expected["created"] = json!(false);
    assert_eq!(retry, expected);
    assert_ne!(unit.ok("alpha", comment())["id"], first["id"]);
    let acted = unit.ok(
        "alpha",
        json!({"tool": "gh.merge", "args": {"pr": 1}, "summary": "Merge"}),
    );
    subset(
        &acted,
        json!({
            "status": "approved",
            "decision": {"at": acted["createdAt"], "via": "act"},
            "created": true,
        }),
    );
    let gamma = unit.ok("gamma", comment());
    subset(&gamma, json!({"project": null, "created": true}));
    unit.reject(json!({"id": first["id"], "reason": "wrong"}))
        .expect("reject");
    let again = unit.ok("alpha", with_pre);
    subset(
        &again,
        json!({"id": first["id"], "status": "rejected", "created": false}),
    );
}

// it: defaults the expiry to 24 hours
#[test]
fn defaults_the_expiry_to_24_hours() {
    let unit = unit(None);
    let stored = unit.ok("alpha", comment());
    assert_eq!(
        ms(&stored, "expiresAt") - ms(&stored, "createdAt"),
        24 * HOUR
    );
}

// it: stores a memory change as a pending fleet.remember proposal, also while paused
#[test]
fn stores_a_memory_change_as_a_pending_fleet_remember_proposal_also_while_paused() {
    let unit = unit(None);
    let fail = |session: &str, params: Value| unit.remember(session, params).unwrap_err();
    assert_eq!(
        fail("none", json!({"text": "x"})),
        "session none runs no fleet agent"
    );
    let text_error = "memory text must be 1 to 4096 bytes";
    assert_eq!(fail("alpha", json!({"text": ""})), text_error);
    assert_eq!(fail("alpha", json!({"text": "x".repeat(4097)})), text_error);
    assert_eq!(fail("alpha", json!({})), "text must be a string");
    assert_eq!(
        fail("alpha", json!({"text": "x", "scope": "fleet"})),
        "scope must be agent, project or shared"
    );
    assert_eq!(
        fail("gamma", json!({"text": "x", "scope": "project"})),
        "gamma has no project"
    );
    unit.storage.set_paused(true).expect("pause");
    let stored = unit
        .remember("alpha", json!({"text": "x".repeat(4096)}))
        .expect("stored");
    subset(
        &stored,
        json!({
            "agent": "alpha",
            "project": "p1",
            "tool": "fleet.remember",
            "args": {"scope": "agent", "owner": "alpha", "text": "x".repeat(4096)},
            "summary": format!("remember for agent alpha: {}…", "x".repeat(80)),
            "preconditions": [],
            "status": "pending",
            "decision": null,
            "created": true,
        }),
    );
    let mut expected = stored.clone();
    expected["created"] = json!(false);
    assert_eq!(
        unit.remember("alpha", json!({"text": "x".repeat(4096), "scope": "agent"}))
            .expect("again"),
        expected
    );
    subset(
        &unit
            .remember("alpha", json!({"text": "p", "scope": "project"}))
            .expect("project"),
        json!({
            "args": {"scope": "project", "owner": "p1", "text": "p"},
            "summary": "remember for project p1: p",
        }),
    );
    subset(
        &unit.remember("gamma", json!({"text": "g"})).expect("gamma"),
        json!({"project": null, "args": {"scope": "agent", "owner": "gamma", "text": "g"}}),
    );
}

fn thread_with_session(unit: &Unit, id: &str, parent: Option<&str>, session: &str) {
    let run = unit
        .storage
        .session("alpha")
        .expect("read")
        .expect("alpha")
        .run_id;
    unit.storage
        .record_thread(&NewThread {
            id: id.into(),
            project: "p1".into(),
            slug: id.into(),
            repo: None,
            dir: format!("/w/{id}"),
            task: "t".into(),
            created_by: "owner".into(),
            kind: None,
            parent: parent.map(String::from),
            model: None,
            effort: None,
            harness: None,
            profile: None,
            done_when: None,
        })
        .expect("record");
    unit.storage.prepare_thread(id, None).expect("prepare");
    for name in [format!("{session}-old"), session.to_string()] {
        unit.storage
            .begin_session(
                &name,
                run,
                "claude",
                Some(&PaneFields {
                    agent_name: id.into(),
                    cwd: format!("/w/{id}"),
                    thread: Some(id.into()),
                }),
                None,
                None,
                None,
            )
            .expect("session");
    }
    unit.storage
        .set_thread_state(
            id,
            ThreadState::Working,
            &ThreadFields {
                session_id: Some(session.into()),
                error: None,
            },
        )
        .expect("state");
}

// it: lists what a proposal holds only to who may decide or recall it
#[test]
fn lists_what_a_proposal_holds_only_to_who_may_decide_or_recall_it() {
    let unit = unit(None);
    unit.storage
        .set_specialists([("ops".to_string(), Vec::new())]);
    thread_with_session(&unit, "c1", None, "cs");
    thread_with_session(&unit, "w1", Some("c1"), "ws");
    let run = unit.storage.session("alpha").expect("read").expect("alpha");
    unit.storage
        .begin_session(
            "chief",
            run.run_id,
            "claude",
            None,
            Some(fleet::daemon::exchange::INTERLOCUTOR),
            None,
            None,
        )
        .expect("chief");
    let held = unit.ok(
        "alpha",
        with(
            comment(),
            json!({"args": {"body": "held back"}, "preconditions": [pr_open()]}),
        ),
    );
    let session = |id: &str| Caller::Session {
        session_id: id.into(),
    };
    let list = |caller: &Caller| unit.context(caller, json!({}))["proposals"][0].clone();
    for caller in [
        Caller::Owner,
        session("chief"),
        session("ops"),
        session("cs"),
        session("alpha"),
    ] {
        let row = list(&caller);
        assert_eq!(row["args"], json!({"body": "held back"}), "{caller:?}");
        assert_eq!(row["preconditions"], json!([pr_open()]), "{caller:?}");
        assert!(row.get("private").is_none(), "{caller:?}");
    }
    let hidden = |caller: &Caller| {
        let whole = unit.context(caller, json!({}));
        assert!(!whole.to_string().contains("held back"), "{caller:?}");
        let row = &whole["proposals"][0];
        assert_eq!(row["private"], json!(true), "{caller:?}");
        assert_eq!(row["id"], held["id"]);
        assert_eq!(row["summary"], json!("Say hi"));
        for key in ["args", "preconditions", "shows", "failure"] {
            assert_eq!(row[key], Value::Null, "{caller:?} {key}");
        }
    };
    for id in ["gamma", "ws", "cs-old", "none"] {
        hidden(&session(id));
    }
    unit.storage
        .set_specialists([("ops".to_string(), Vec::new()), ("beta".into(), Vec::new())]);
    let shared = unit
        .remember("ops", json!({"text": "for all", "scope": "shared"}))
        .expect("shared");
    assert_eq!(shared["status"], json!("pending"));
    for (caller, sees) in [
        (Caller::Owner, true),
        (session("chief"), true),
        (session("ops"), true),
        (session("beta"), false),
        (session("cs"), false),
    ] {
        let whole = unit.context(&caller, json!({}));
        let row = &whole["proposals"][0];
        assert_eq!(row["id"], shared["id"]);
        assert_eq!(row["args"].is_object(), sees, "{caller:?}");
        assert_eq!(row["shows"].is_string(), sees, "{caller:?}");
        assert_eq!(whole.to_string().contains("for all"), sees, "{caller:?}");
    }
}

// it: takes a thread's memory line as its project's lesson, from its current session only
#[test]
fn takes_a_threads_memory_line_as_its_projects_lesson_from_its_current_session_only() {
    let unit = unit(None);
    thread_with_session(&unit, "c1", None, "cs");
    thread_with_session(&unit, "w1", Some("c1"), "ws");
    let worker = unit
        .remember("ws", json!({"text": "Keep one cache."}))
        .expect("worker");
    subset(
        &worker,
        json!({
            "agent": "w1",
            "project": "p1",
            "args": {"scope": "project", "owner": "p1", "text": "Keep one cache."},
            "status": "pending",
        }),
    );
    let lead = unit
        .remember("cs", json!({"text": "Split by PR.", "scope": "project"}))
        .expect("coordinator");
    subset(&lead, json!({"agent": "c1", "status": "done"}));
    let texts: Vec<Value> = unit
        .memory(MemoryScope::Project, "p1")
        .iter()
        .map(|entry| entry["text"].clone())
        .collect();
    assert_eq!(texts, vec![json!("Split by PR.")]);
    let refused = unit
        .remember("ws", json!({"text": "Agent scope.", "scope": "agent"}))
        .expect_err("agent scope");
    assert!(
        refused.ends_with("has no agent: its memory is project p1's, drop scope agent"),
        "{refused}"
    );
    assert_eq!(
        unit.remember("ws", json!({"text": "x", "scope": "shared"})),
        Err("remember refused: only ops writes the shared memory".into())
    );
    assert_eq!(
        unit.remember("ws", json!({"text": "x", "scope": "fleet"})),
        Err("scope must be agent, project or shared".into())
    );
    assert_eq!(
        unit.remember("ws-old", json!({"text": "x"})),
        Err("session ws-old is no longer the session of thread w1".into())
    );
    unit.storage
        .end_session(
            "ws",
            &SessionEnd {
                outcome: SessionOutcome::Ok,
                exit_code: Some(0),
                tokens: None,
            },
        )
        .expect("end");
    assert_eq!(
        unit.remember("ws", json!({"text": "x"})),
        Err("session ws is no longer the session of thread w1".into())
    );
}

// it: stores a lesson of a thread as a pending project memory proposal under the thread, once per chain
#[test]
fn stores_a_lesson_of_a_thread_as_a_pending_project_memory_proposal_under_the_thread_once_per_chain()
 {
    let unit = unit(None);
    let lesson = |session: &str, text: &str| {
        unit.proposals
            .lesson(session, "t1", "p1", text)
            .map(|created| created.to_value())
            .map_err(|error| error.message().to_string())
    };
    assert_eq!(
        lesson("missing", "x"),
        Err("unknown session missing".into())
    );
    assert_eq!(
        lesson("none", ""),
        Err("memory text must be 1 to 4096 bytes".into())
    );
    let stored = lesson("none", "Keep one cache.").expect("stored");
    subset(
        &stored,
        json!({
            "agent": "t1",
            "project": "p1",
            "tool": "fleet.remember",
            "args": {"scope": "project", "owner": "p1", "text": "Keep one cache."},
            "summary": "remember for project p1: Keep one cache.",
            "status": "pending",
            "created": true,
        }),
    );
    assert_eq!(
        lesson("none", "Two\n  lines.").expect("two")["summary"],
        json!("remember for project p1: Two lines.")
    );
    assert_eq!(
        lesson("none", &format!("{}😀b", "a".repeat(79))).expect("emoji")["summary"],
        json!(format!("remember for project p1: {}😀…", "a".repeat(79)))
    );
    let mut expected = stored.clone();
    expected["created"] = json!(false);
    assert_eq!(lesson("alpha", "Keep one cache.").expect("again"), expected);
    unit.approve(json!({"id": stored["id"]})).expect("approve");
    let texts: Vec<Value> = unit
        .memory(MemoryScope::Project, "p1")
        .iter()
        .map(|entry| entry["text"].clone())
        .collect();
    assert_eq!(texts, vec![json!("Keep one cache.")]);
}

// it: approves a pending proposal once, applies a memory change in the same step, and refuses other statuses
#[test]
fn approves_a_pending_proposal_once_applies_a_memory_change_in_the_same_step_and_refuses_other_statuses()
 {
    let unit = unit(None);
    unit.storage.set_paused(true).expect("pause");
    assert_eq!(
        unit.approve(json!({"id": "P"})),
        Err("unknown proposal P".into())
    );
    assert_eq!(unit.approve(json!({})), Err("id must be a string".into()));
    unit.storage.set_paused(false).expect("resume");
    let pending = unit.ok("alpha", comment());
    unit.storage.set_paused(true).expect("pause");
    let approved = unit.approve(json!({"id": pending["id"]})).expect("approve");
    let mut expected = pending.clone();
    expected.as_object_mut().expect("object").remove("created");
    expected["status"] = json!("approved");
    expected["decision"] = approved["decision"].clone();
    assert_eq!(approved, expected);
    assert_eq!(approved["decision"]["via"], json!("cli"));
    assert!(approved["decision"]["at"].is_string());
    let pending_id = id_of(&pending);
    assert_eq!(
        unit.approve(json!({"id": pending_id})),
        Err(format!("proposal {pending_id} is approved"))
    );
    let memory = unit
        .remember("alpha", json!({"text": "be brief"}))
        .expect("remember");
    let done = unit.approve(json!({"id": memory["id"]})).expect("done");
    subset(&done, json!({"status": "done", "decision": {"via": "cli"}}));
    assert_eq!(
        unit.memory(MemoryScope::Agent, "alpha"),
        vec![json!({
            "id": memory["id"],
            "text": "be brief",
            "createdAt": done["decision"]["at"],
        })]
    );
    let memory_id = id_of(&memory);
    assert_eq!(
        unit.approve(json!({"id": memory_id})),
        Err(format!("proposal {memory_id} is done"))
    );
    unit.storage.set_paused(false).expect("resume");
    let boarded = unit.ok("alpha", with(comment(), json!({"args": "board"})));
    assert_eq!(
        unit.approve(json!({"id": boarded["id"], "via": "telegram"})),
        Err("via must be cli or board".into())
    );
    assert_eq!(
        unit.approve(json!({"id": boarded["id"], "via": 1})),
        Err("via must be a string".into())
    );
    let via_board = unit
        .approve(json!({"id": boarded["id"], "via": "board"}))
        .expect("board");
    assert_eq!(via_board["decision"]["via"], json!("board"));
    assert!(via_board["decision"]["at"].is_string());
    for status in ["rejected", "expired", "executing", "failed", "unknown"] {
        unit.storage.set_paused(false).expect("resume");
        let other = unit.ok("alpha", with(comment(), json!({"args": status})));
        unit.set_status(&id_of(&other), status);
        assert_eq!(
            unit.approve(json!({"id": other["id"]})),
            Err(format!("proposal {} is {status}", id_of(&other))),
            "{status}"
        );
    }
}

// it: applies expiry before approving, at the boundary
#[test]
fn applies_expiry_before_approving_at_the_boundary() {
    let unit = unit(Some(1000));
    let start = parse_ms("2026-10-16T10:00:00.000Z").expect("date");
    unit.clock.set(start);
    let early = unit.ok("alpha", comment());
    let late = unit.ok("alpha", with(comment(), json!({"args": "late"})));
    unit.clock.set(start + 999);
    assert_eq!(
        unit.approve(json!({"id": early["id"]})).expect("early")["status"],
        json!("approved")
    );
    unit.clock.set(start + 1000);
    let late_id = id_of(&late);
    assert_eq!(
        unit.approve(json!({"id": late_id})),
        Err(format!("proposal {late_id} is expired"))
    );
    assert_eq!(
        unit.reject(json!({"id": late_id, "reason": "wrong"})),
        Err(format!("proposal {late_id} is expired"))
    );
}

// it: records one decision when two decisions race
#[test]
fn records_one_decision_when_two_decisions_race() {
    let unit = unit(None);
    let effect = unit.ok("alpha", comment());
    let memory = unit
        .remember("alpha", json!({"text": "once"}))
        .expect("memory");
    let decision = ProposalDecision {
        at: "2026-10-16T10:00:00.000Z".into(),
        via: "cli".into(),
        reason: None,
        note: None,
    };
    assert!(
        unit.storage
            .decide_proposal(&id_of(&effect), ProposalStatus::Approved, &decision)
            .expect("decide")
    );
    assert!(
        !unit
            .storage
            .decide_proposal(&id_of(&effect), ProposalStatus::Rejected, &decision)
            .expect("decide")
    );
    let change = MemoryChange {
        scope: MemoryScope::Agent,
        owner: "alpha".into(),
        text: "once".into(),
    };
    assert!(
        unit.storage
            .approve_memory(&id_of(&memory), &decision, &change)
            .expect("approve")
    );
    assert!(
        !unit
            .storage
            .approve_memory(&id_of(&memory), &decision, &change)
            .expect("approve")
    );
    assert_eq!(unit.memory(MemoryScope::Agent, "alpha").len(), 1);
    // not ported: the second half wraps Storage so decide/approve lose a race; Storage is a concrete type here
}

// it: rejects with a known reason and an optional note
#[test]
fn rejects_with_a_known_reason_and_an_optional_note() {
    let unit = unit(None);
    for reason in ["wrong", "unneeded", "style", "other"] {
        let pending = unit.ok("alpha", with(comment(), json!({"args": reason})));
        let rejected = unit
            .reject(json!({"id": pending["id"], "reason": reason}))
            .expect("reject");
        assert_eq!(rejected["status"], json!("rejected"));
        assert_eq!(rejected["decision"]["via"], json!("cli"));
        assert_eq!(rejected["decision"]["reason"], json!(reason));
        assert!(rejected["decision"]["at"].is_string());
        assert_eq!(
            unit.reject(json!({"id": pending["id"], "reason": reason})),
            Err(format!("proposal {} is rejected", id_of(&pending)))
        );
    }
    let noted = unit.ok("alpha", comment());
    let reason_error = "reason must be one of wrong, unneeded, style, other";
    assert_eq!(
        unit.reject(json!({"id": noted["id"], "reason": "meh"})),
        Err(reason_error.into())
    );
    assert_eq!(
        unit.reject(json!({"id": "P", "reason": "meh"})),
        Err(reason_error.into())
    );
    assert_eq!(
        unit.reject(json!({"id": noted["id"]})),
        Err("reason must be a string".into())
    );
    let note_error = "note must be 1 to 1000 characters";
    for note in ["".to_string(), "é".repeat(1001)] {
        assert_eq!(
            unit.reject(json!({"id": noted["id"], "reason": "style", "note": note})),
            Err(note_error.into())
        );
    }
    assert_eq!(
        unit.reject(json!({"id": "P", "reason": "style"})),
        Err("unknown proposal P".into())
    );
    let with_note = unit
        .reject(json!({"id": noted["id"], "reason": "style", "note": "é".repeat(1000)}))
        .expect("note");
    assert_eq!(with_note["decision"]["via"], json!("cli"));
    assert_eq!(with_note["decision"]["reason"], json!("style"));
    assert_eq!(with_note["decision"]["note"], json!("é".repeat(1000)));
    assert!(with_note["decision"]["at"].is_string());
    let memory = unit
        .remember("alpha", json!({"text": "no"}))
        .expect("memory");
    assert_eq!(
        unit.reject(json!({"id": memory["id"], "reason": "unneeded"}))
            .expect("reject")["status"],
        json!("rejected")
    );
    let boarded = unit.ok("alpha", with(comment(), json!({"args": "board"})));
    assert_eq!(
        unit.reject(json!({"id": boarded["id"], "reason": "wrong", "via": "x"})),
        Err("via must be cli or board".into())
    );
    let via_board = unit
        .reject(json!({"id": boarded["id"], "reason": "wrong", "via": "board"}))
        .expect("board");
    assert_eq!(via_board["decision"]["via"], json!("board"));
    assert_eq!(via_board["decision"]["reason"], json!("wrong"));
    assert!(via_board["decision"].get("note").is_none());
}

// it: settles only an unknown effect proposal
#[test]
fn settles_only_an_unknown_effect_proposal() {
    let unit = unit(None);
    assert_eq!(
        unit.settle(json!({"id": "P", "outcome": "maybe"})),
        Err("outcome must be done or failed".into())
    );
    assert_eq!(
        unit.settle(json!({"id": "P", "outcome": "done"})),
        Err("unknown proposal P".into())
    );
    for outcome in ["done", "failed"] {
        let unknown = unit.ok("alpha", with(comment(), json!({"args": outcome})));
        unit.set_status(&id_of(&unknown), "unknown");
        let settled = unit
            .settle(json!({"id": unknown["id"], "outcome": outcome}))
            .expect("settle");
        subset(&settled, json!({"status": outcome, "decision": null}));
        assert!(parse_ms(settled["settledAt"].as_str().expect("settledAt")).is_some());
        assert_eq!(
            unit.settle(json!({"id": unknown["id"], "outcome": outcome})),
            Err(format!(
                "proposal {} is {outcome}; only unknown proposals can be settled",
                id_of(&unknown)
            ))
        );
    }
    let pending = unit.ok("alpha", comment());
    assert_eq!(
        unit.settle(json!({"id": pending["id"], "outcome": "done"})),
        Err(format!(
            "proposal {} is pending; only unknown proposals can be settled",
            id_of(&pending)
        ))
    );
    let memory = unit
        .remember("alpha", json!({"text": "m"}))
        .expect("memory");
    unit.set_status(&id_of(&memory), "unknown");
    assert_eq!(
        unit.settle(json!({"id": memory["id"], "outcome": "done"})),
        Err(format!(
            "proposal {} is a fleet.remember proposal; it cannot be settled",
            id_of(&memory)
        ))
    );
}

#[test]
fn chief_approve_reject_and_settle_record_confirmed_autonomous_journal_entries() {
    let unit = unit(None);
    let run_id = unit.storage.latest_run().expect("run").expect("some").id;
    unit.storage
        .begin_session(
            "chief-s1",
            run_id,
            "one-shot",
            None,
            Some("chief-of-staff"),
            Some("decider"),
            None,
        )
        .expect("chief session");
    let chief = Caller::Session {
        session_id: "chief-s1".into(),
    };
    let p_approve = unit.ok("alpha", with(comment(), json!({"args": "a"})));
    let p_reject = unit.ok("alpha", with(comment(), json!({"args": "r"})));
    let p_settle = unit.ok("alpha", with(comment(), json!({"args": "s"})));
    unit.set_status(&id_of(&p_settle), "unknown");

    unit.proposals
        .approve(&chief, Some(&json!({"id": p_approve["id"]})))
        .expect("chief approve");
    unit.proposals
        .reject(
            &chief,
            Some(&json!({"id": p_reject["id"], "reason": "wrong"})),
        )
        .expect("chief reject");
    unit.proposals
        .settle(
            &chief,
            Some(&json!({"id": p_settle["id"], "outcome": "done"})),
        )
        .expect("chief settle");

    let conn = rusqlite::Connection::open(&unit.path).expect("open db");
    let autonomous: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM journal WHERE kind = 'autonomous'",
            [],
            |r| r.get(0),
        )
        .expect("count autonomous");
    assert_eq!(
        autonomous, 3,
        "Chief approve, reject, and settle must each record one autonomous journal entry"
    );
}

// it: lists the decision queue, the caller's proposals and its memory in the context
#[test]
fn lists_the_decision_queue_the_callers_proposals_and_its_memory_in_the_context() {
    let unit = unit(Some(HOUR));
    let start = parse_ms("2026-10-16T10:00:00.000Z").expect("date");
    unit.clock.set(start);
    let tick = || unit.clock.set(unit.clock.get() + 1);
    let pending = unit.ok("alpha", comment());
    tick();
    let unknown = unit.ok("alpha", with(comment(), json!({"args": "u"})));
    unit.set_status(&id_of(&unknown), "unknown");
    tick();
    let rejected = unit.ok("alpha", with(comment(), json!({"args": "r"})));
    unit.reject(json!({"id": rejected["id"], "reason": "wrong"}))
        .expect("reject");
    tick();
    unit.ok(
        "alpha",
        json!({"tool": "gh.merge", "args": 1, "summary": "m"}),
    );
    tick();
    let outside = unit.ok("gamma", comment());
    tick();
    let agent_memory = unit
        .remember("alpha", json!({"text": "first"}))
        .expect("first");
    unit.approve(json!({"id": agent_memory["id"]}))
        .expect("approve");
    tick();
    let project_memory = unit
        .remember("beta", json!({"text": "shared", "scope": "project"}))
        .expect("shared");
    unit.approve(json!({"id": project_memory["id"]}))
        .expect("approve");
    tick();
    let second = unit
        .remember("alpha", json!({"text": "second"}))
        .expect("second");
    tick();
    unit.approve(json!({"id": second["id"]})).expect("approve");

    let fleet = unit.context(&Caller::Owner, json!({}));
    assert_eq!(
        ids(&fleet),
        vec![id_of(&outside), id_of(&unknown), id_of(&pending)]
    );
    let mut shape = pending.clone();
    shape.as_object_mut().expect("object").remove("created");
    shape["shows"] = Value::Null;
    assert_eq!(fleet["proposals"][2], shape);
    assert_eq!(
        ids(&unit.context(&Caller::Owner, json!({"project": "p1"}))),
        vec![id_of(&unknown), id_of(&pending)]
    );
    let alpha = Caller::Session {
        session_id: "alpha".into(),
    };
    let own = unit.context(&alpha, json!({"project": "p1"}));
    assert_eq!(own["self"]["proposals"].as_array().expect("list").len(), 6);
    assert_eq!(
        own["self"]["memory"],
        json!({
            "agent": [
                {"id": second["id"], "text": "second", "createdAt": "2026-10-16T10:00:00.008Z"},
                {"id": agent_memory["id"], "text": "first", "createdAt": "2026-10-16T10:00:00.005Z"},
            ],
            "project": [
                {"id": project_memory["id"], "text": "shared", "createdAt": "2026-10-16T10:00:00.006Z"},
            ],
            "shared": [],
        })
    );
    let gamma = Caller::Session {
        session_id: "gamma".into(),
    };
    assert_eq!(
        unit.context(&gamma, json!({}))["self"]["memory"],
        json!({"agent": [], "project": null, "shared": []})
    );
    let none = Caller::Session {
        session_id: "none".into(),
    };
    assert_eq!(
        unit.context(&none, json!({}))["self"],
        json!({
            "session": "none",
            "agent": null,
            "asks": [],
            "questions": [],
            "proposals": [],
            "memory": null,
        })
    );
    unit.clock.set(unit.clock.get() + HOUR);
    assert_eq!(
        ids(&unit.context(&Caller::Owner, json!({}))),
        vec![id_of(&unknown)]
    );
}

// it: caps the decision queue, the caller's proposals and its memory at 100
#[test]
fn caps_the_decision_queue_the_callers_proposals_and_its_memory_at_100() {
    let unit = unit(None);
    for index in 0..101 {
        unit.ok("alpha", with(comment(), json!({"args": index})));
        let memory = unit
            .remember("alpha", json!({"text": format!("note {index}")}))
            .expect("memory");
        unit.approve(json!({"id": memory["id"]})).expect("approve");
    }
    let alpha = Caller::Session {
        session_id: "alpha".into(),
    };
    let context = unit.context(&alpha, json!({}));
    assert_eq!(context["proposals"].as_array().expect("list").len(), 100);
    assert_eq!(
        context["self"]["proposals"].as_array().expect("list").len(),
        20
    );
    assert_eq!(
        context["self"]["memory"]["agent"]
            .as_array()
            .expect("list")
            .len(),
        100
    );
}

// The group driven through the `fleet` CLI: sessions of the fake harness run
// the real `fleet` binary through the daemon's wrapper.

struct Live {
    daemon: Rc<Daemon>,
    lines: Rc<RefCell<Vec<String>>>,
    files: Files,
    _setup: Setup,
    _keep: Vec<tempfile::TempDir>,
}

async fn with_fleet() -> Live {
    let fake_dir = temp_dir();
    let fake = install_fake_harness(fake_dir.path());
    let project_dir = temp_dir();
    let fleet = write_fleet(FleetFixture {
        toml: Some(format!(
            "timezone = \"Europe/Paris\"\n[binaries]\nnode = \"{}\"\nherdr = \"{}\"\nclaude = \"{}\"\n",
            node_path().display(),
            fake.display(),
            fake.display()
        )),
        agents: files(&[
            (
                "alpha.md",
                &agent_file_default(
                    "harness:\n  kind: claude\nproject: p1\ntools: [gh.comment, gh.merge]\nautonomy:\n  gh.comment: propose\n  gh.merge: act",
                ),
            ),
            ("gamma.md", &agent_file_default("harness:\n  kind: claude")),
        ]),
        projects: files(&[(
            "p1.md",
            &project_file_default(&format!(
                "goal: First\ndir: {}\nthreadHarness:\n  kind: claude",
                project_dir.path().display()
            )),
        )]),
    });
    let setup = Setup::with_fleet(fleet);
    let lines: Rc<RefCell<Vec<String>>> = Rc::default();
    let sink = Rc::clone(&lines);
    let mut options = setup.options();
    options.registry = Some(registry());
    options.log = Some(Rc::new(move |line: &str| {
        sink.borrow_mut().push(line.to_string())
    }));
    Live {
        daemon: Rc::new(start_daemon(options).await.expect("start")),
        lines,
        files: Files::new(),
        _setup: setup,
        _keep: vec![fake_dir, project_dir],
    }
}

impl Live {
    async fn session(&self, agent: Option<&str>, commands: &[Vec<String>]) -> (Vec<Ran>, String) {
        session(&self.daemon, agent, commands).await
    }

    fn socket(&self) -> std::path::PathBuf {
        self.daemon.socket_path.clone()
    }
}

fn text_of(value: &Value) -> String {
    value.as_str().expect("string").to_string()
}

// it: takes proposals and memory changes from a session, which the owner decides
#[test]
fn takes_proposals_and_memory_changes_from_a_session_which_the_owner_decides() {
    run(async {
        let live = with_fleet().await;
        let pr_open = json!({"kind": "pr-open", "repo": "o.x/r_y-z", "number": 2});
        let args = live.files.file("{\"body\": \"LGTM\"}");
        let preconditions = live.files.file(&json!([pr_open]).to_string());
        let note = live.files.file("Prefer short reviews.");
        let propose = |summary: &str| {
            argv(&[
                "fleet",
                "propose",
                "gh.comment",
                "--args-file",
                &args,
                "--summary",
                summary,
                "--preconditions-file",
                &preconditions,
            ])
        };
        let (ran, session_id) = live
            .session(
                Some("alpha"),
                &[
                    propose("Approve the PR"),
                    propose("Approve it"),
                    argv(&[
                        "fleet",
                        "propose",
                        "gh.merge",
                        "--args-file",
                        &args,
                        "--summary",
                        "Merge",
                    ]),
                    argv(&["fleet", "remember", "--text-file", &note]),
                    argv(&["fleet", "remember", "--text-file", &note, "--project"]),
                    argv(&["fleet", "approve", "P"]),
                    argv(&["fleet", "reject", "P", "--reason", "wrong"]),
                    argv(&["fleet", "settle", "P", "done"]),
                ],
            )
            .await;
        let [proposed, retried, acted, agent_memory, project_memory] =
            <[Value; 5]>::try_from(ran[..5].iter().map(Ran::json).collect::<Vec<_>>())
                .expect("five");
        fixtures_subset(
            &proposed,
            &json!({
                "agent": "alpha", "project": "p1", "tool": "gh.comment",
                "args": {"body": "LGTM"}, "summary": "Approve the PR",
                "preconditions": [pr_open], "status": "pending", "created": true,
            }),
        );
        let mut again = proposed.clone();
        again["created"] = json!(false);
        assert_eq!(retried, again);
        fixtures_subset(
            &acted,
            &json!({
                "tool": "gh.merge", "preconditions": [], "status": "approved",
                "decision": {"via": "act"},
            }),
        );
        fixtures_subset(
            &agent_memory,
            &json!({
                "tool": "fleet.remember",
                "args": {"scope": "agent", "owner": "alpha", "text": "Prefer short reviews."},
            }),
        );
        fixtures_subset(
            &project_memory,
            &json!({"args": {"scope": "project", "owner": "p1"}}),
        );
        let descends = format!(
            "fleet: owner action refused: caller descends from fleet session {session_id}; run it from a terminal outside fleet panes"
        );
        for entry in &ran[5..] {
            assert_eq!((entry.status, entry.err()), (1, descends.as_str()));
        }

        let approved = owner(&live.socket(), &["approve", &text_of(&agent_memory["id"])])
            .await
            .json();
        fixtures_subset(&approved, &json!({"status": "done"}));
        let proposed_id = text_of(&proposed["id"]);
        let rejected = owner(
            &live.socket(),
            &[
                "reject",
                &proposed_id,
                "--reason",
                "style",
                "--note",
                "too long",
            ],
        )
        .await
        .json();
        fixtures_subset(
            &rejected,
            &json!({"status": "rejected", "decision": {"reason": "style", "note": "too long"}}),
        );
        assert_eq!(
            owner(&live.socket(), &["approve", &proposed_id])
                .await
                .stderr,
            format!("fleet: proposal {proposed_id} is rejected\n")
        );
        let acted_id = text_of(&acted["id"]);
        let failed = format!("effect {acted_id} failed: inert test tool");
        platform::wait_for(|| live.lines.borrow().contains(&failed), 5000).await;
        assert_eq!(
            owner(&live.socket(), &["settle", &acted_id, "failed"])
                .await
                .stderr,
            format!(
                "fleet: proposal {acted_id} is failed; only unknown proposals can be settled\n"
            )
        );
        assert_eq!(
            call(
                &live.socket(),
                json!({"method": "settle", "params": {"id": acted_id, "outcome": "maybe"}})
            )
            .await,
            json!({"ok": false, "code": "invalid", "error": "outcome must be done or failed"})
        );

        let (later, _) = live
            .session(Some("alpha"), &[argv(&["fleet", "context"])])
            .await;
        let context = later[0].json();
        let ids: Vec<&Value> = context["proposals"]
            .as_array()
            .expect("proposals")
            .iter()
            .map(|proposal| &proposal["id"])
            .collect();
        assert_eq!(ids, [&project_memory["id"]]);
        assert_eq!(
            context["self"]["memory"],
            json!({
                "agent": [{
                    "id": agent_memory["id"],
                    "text": "Prefer short reviews.",
                    "createdAt": approved["decision"]["at"],
                }],
                "project": [],
                "shared": [],
            })
        );
        live.daemon.stop().await.expect("stop");
    });
}

// it: refuses proposals with the daemon's texts
#[test]
fn refuses_proposals_with_the_daemon_s_texts() {
    run(async {
        let live = with_fleet().await;
        let args = live.files.file("{}");
        let note = live.files.file("n");
        let propose = |tool: &str, summary: &str| {
            argv(&[
                "fleet",
                "propose",
                tool,
                "--args-file",
                &args,
                "--summary",
                summary,
            ])
        };
        let (ran, _) = live
            .session(
                Some("alpha"),
                &[
                    propose("gh.read", "s"),
                    propose("fleet.remember", "s"),
                    propose("gh.comment", "a\tb"),
                ],
            )
            .await;
        let seen: Vec<(i64, &str)> = ran
            .iter()
            .map(|entry| (entry.status, entry.err()))
            .collect();
        assert_eq!(
            seen,
            [
                (1, "fleet: alpha has no effect tool gh.read"),
                (1, "fleet: tool fleet.remember is reserved"),
                (
                    1,
                    "fleet: summary must be one line of 1 to 200 characters without control characters"
                ),
            ]
        );
        let (gamma, _) = live
            .session(
                Some("gamma"),
                &[argv(&[
                    "fleet",
                    "remember",
                    "--text-file",
                    &note,
                    "--project",
                ])],
            )
            .await;
        assert_eq!(gamma[0].err(), "fleet: gamma has no project");
        let (anonymous, anonymous_id) = live
            .session(
                None,
                &[
                    propose("gh.comment", "s"),
                    argv(&["fleet", "remember", "--text-file", &note]),
                ],
            )
            .await;
        let no_agent = format!("session {anonymous_id} runs no fleet agent");
        for entry in &anonymous {
            assert_eq!(entry.err(), format!("fleet: {no_agent}"));
        }
        assert_eq!(
            live.lines
                .borrow()
                .iter()
                .filter(|line| **line == no_agent)
                .count(),
            2
        );
        live.daemon.stop().await.expect("stop");
    });
}

#[test]
fn digest_matches_ts() {
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/digests.json")).expect("fixture");
    let proposals = fixture["proposals"].as_array().expect("proposals");
    assert!(!proposals.is_empty());
    for entry in proposals {
        let args: Value =
            serde_json::from_str(entry["argsJson"].as_str().expect("argsJson")).expect("args");
        let salt = entry["salt"].as_str();
        let digest = proposal_digest("fake.post", &args, &entry["preconditions"], salt);
        assert_eq!(
            Value::String(digest),
            entry["digest"],
            "{}",
            entry["stringified"]
        );
    }
    let asks = fixture["asks"].as_array().expect("asks");
    assert!(!asks.is_empty());
    for entry in asks {
        let text = entry["text"].as_str().expect("text");
        assert_eq!(Value::String(sha256_hex(text)), entry["sha256"], "{text:?}");
    }
}

// New for the Rust build (AC-3): a number in proposal args reaches the digest as
// `JSON.stringify(JSON.parse(text))` prints it, so a repeated proposal finds its row.
#[test]
fn numbers_reach_the_digest_as_json_parse_then_stringify_print_them() {
    for (text, printed) in [
        ("0.9401742797344923", "0.9401742797344923"),
        ("0.12345678901234567", "0.12345678901234566"),
        ("0.84551240822557006", "0.8455124082255701"),
        ("333333333.33333329", "333333333.3333333"),
        ("2.98023223876953125e-8", "2.9802322387695312e-8"),
        ("1e-7", "1e-7"),
        ("5e-324", "5e-324"),
        ("1.7976931348623157e308", "1.7976931348623157e+308"),
    ] {
        let value: serde_json::Value = serde_json::from_str(text).expect("parse");
        assert_eq!(fleet::json::js_stringify(&value), printed, "{text}");
    }
}

#[test]
fn approves_and_answers_only_with_the_line_the_context_shows() {
    let unit = unit(None);
    let memory = unit
        .remember("alpha", json!({"text": "be brief"}))
        .expect("remember");
    let id = id_of(&memory);
    let line = "remember for agent alpha: be brief";
    let comment = unit.ok("alpha", comment());
    let comment_id = id_of(&comment);
    let context = unit.context(&Caller::Owner, json!({}));
    let shows_of = |id: &str| {
        context["proposals"]
            .as_array()
            .expect("proposals")
            .iter()
            .find(|proposal| proposal["id"] == id)
            .expect("listed")["shows"]
            .clone()
    };
    assert_eq!(shows_of(&id), json!(line));
    assert_eq!(shows_of(&comment_id), Value::Null);
    assert_eq!(
        unit.approve(json!({"id": id, "shows": "remember for agent alpha: be"})),
        Err(format!(
            "--shows does not match proposal {id}, which shows: {line}"
        ))
    );
    assert_eq!(
        unit.approve(json!({"id": comment_id, "shows": "x"})),
        Err(format!(
            "proposal {comment_id} has no one-line form; decide it from the CLI after `fleet context`, or in `fleet control`"
        ))
    );
    subset(
        &unit
            .approve(json!({"id": id, "shows": line}))
            .expect("approve"),
        json!({"status": "done"}),
    );

    let asked = unit
        .asks
        .question(
            "alpha",
            Some(&json!({
                "text": "Merge PR 12?",
                "options": [{"key": "ok", "label": "merge it"}, {"key": "no", "label": "wait"}]
            })),
        )
        .expect("question");
    let question = asked["id"].as_str().expect("id").to_string();
    let listed = unit.context(&Caller::Owner, json!({}))["questions"][0].clone();
    assert_eq!(listed["shows"], json!("Merge PR 12?"));
    let options: Vec<(Value, Value)> = listed["options"]
        .as_array()
        .expect("options")
        .iter()
        .map(|option| (option["key"].clone(), option["shows"].clone()))
        .collect();
    assert!(options.contains(&(json!("ok"), json!("Merge PR 12? / ok: merge it"))));
    let answer = |params: Value| {
        unit.asks
            .answer_question(Some(&params))
            .map(|record| serde_json::to_value(record).expect("json"))
            .map_err(|error| error.message().to_string())
    };
    assert_eq!(
        answer(json!({"id": question, "key": "ok", "shows": "Merge PR 12? / no: wait"})),
        Err(format!(
            "--shows does not match question {question}, which shows: Merge PR 12? / ok: merge it"
        ))
    );
    assert_eq!(
        answer(json!({"id": question, "text": "costs $5", "shows": "Merge PR 12?"})),
        Err(format!(
            "question {question} has no one-line form; decide it from the CLI after `fleet context`, or in `fleet control`"
        ))
    );
    subset(
        &answer(json!({"id": question, "key": "ok", "shows": "Merge PR 12? / ok: merge it"}))
            .expect("answer"),
        json!({"status": "answered", "answer": {"key": "ok"}}),
    );

    let rich = unit
        .asks
        .question(
            "alpha",
            Some(&json!({
                "text": "Merge PR 13?\nWhy: `ci` is \"green\".",
                "options": [{"key": "ok", "label": "merge it"}]
            })),
        )
        .expect("question");
    let rich = rich["id"].as_str().expect("id").to_string();
    subset(
        &answer(json!({
            "id": rich,
            "key": "ok",
            "shows": "Merge PR 13? Why: 'ci' is 'green'. / ok: merge it"
        }))
        .expect("answer"),
        json!({"status": "answered", "answer": {"key": "ok"}}),
    );
}

fn chief(unit: &Unit) -> Caller {
    let (run, _) = unit.storage.begin_run(2).expect("run");
    unit.storage
        .begin_session(
            "chief",
            run.id,
            "claude",
            None,
            Some(fleet::daemon::exchange::INTERLOCUTOR),
            None,
            None,
        )
        .expect("session");
    Caller::Session {
        session_id: "chief".into(),
    }
}

// it: approves a memory change of the interlocutor at creation, and leaves a worker agent's pending
#[test]
fn approves_a_memory_change_of_the_interlocutor_at_creation_and_leaves_an_agents_pending() {
    let unit = unit(None);
    chief(&unit);
    let remembered = unit
        .remember("chief", json!({"text": "be brief"}))
        .expect("remember");
    subset(
        &remembered,
        json!({"status": "done", "decision": {"via": "proposer"}, "created": true}),
    );
    assert_eq!(
        unit.memory(MemoryScope::Agent, fleet::daemon::exchange::INTERLOCUTOR)
            .len(),
        1
    );
    let pending = unit
        .remember("alpha", json!({"text": "be loud"}))
        .expect("remember");
    assert_eq!(pending["status"], "pending");
}

// it: records a session's decision as itself whatever via it sends, and the owner's via as sent
#[test]
fn records_a_sessions_decision_as_itself_whatever_via_it_sends() {
    let unit = unit(None);
    let caller = chief(&unit);
    let first = unit
        .remember("alpha", json!({"text": "one"}))
        .expect("remember");
    let approved = unit
        .proposals
        .approve(&caller, Some(&json!({"id": id_of(&first), "via": "board"})))
        .expect("approve");
    assert_eq!(approved.decision.expect("decision").via, "interlocutor");
    let second = unit
        .remember("alpha", json!({"text": "two"}))
        .expect("remember");
    let rejected = unit
        .proposals
        .reject(
            &caller,
            Some(&json!({"id": id_of(&second), "reason": "other", "via": "bogus"})),
        )
        .expect("reject");
    assert_eq!(rejected.decision.expect("decision").via, "interlocutor");
    let third = unit
        .remember("alpha", json!({"text": "three"}))
        .expect("remember");
    let by_owner = unit
        .proposals
        .approve(
            &Caller::Owner,
            Some(&json!({"id": id_of(&third), "via": "board"})),
        )
        .expect("approve");
    assert_eq!(by_owner.decision.expect("decision").via, "board");
    let unknown = unit
        .remember("alpha", json!({"text": "four"}))
        .expect("remember");
    assert_eq!(
        unit.proposals
            .approve(
                &Caller::Owner,
                Some(&json!({"id": id_of(&unknown), "via": "x"}))
            )
            .expect_err("via")
            .message(),
        "via must be cli or board"
    );
}

// it: approves and rejects from Slack with the slack via, and refuses a reason outside the four
#[test]
fn approves_and_rejects_from_slack_with_the_slack_via() {
    let unit = unit(None);
    let approved_id = id_of(&unit.ok("alpha", with(comment(), json!({"args": "a"}))));
    let approved = unit
        .proposals
        .approve_from_slack(&approved_id)
        .expect("approve");
    assert_eq!(approved.status.to_string(), "approved");
    assert_eq!(approved.decision.expect("decision").via, "slack");
    let memory = unit
        .remember("alpha", json!({"text": "be brief"}))
        .expect("remember");
    let done = unit
        .proposals
        .approve_from_slack(&id_of(&memory))
        .expect("memory");
    assert_eq!(done.decision.expect("decision").via, "slack");
    let rejected_id = id_of(&unit.ok("alpha", with(comment(), json!({"args": "b"}))));
    let refused = unit.proposals.reject_from_slack(&rejected_id, "meh");
    assert_eq!(
        refused.map_err(|error| error.message().to_string()),
        Err("reason must be one of wrong, unneeded, style, other".into())
    );
    let rejected = unit
        .proposals
        .reject_from_slack(&rejected_id, "style")
        .expect("reject");
    let decision = rejected.decision.expect("decision");
    assert_eq!(
        (
            rejected.status.to_string(),
            decision.via.as_str(),
            decision.reason.map(|r| r.to_string())
        ),
        ("rejected".to_string(), "slack", Some("style".to_string()))
    );
    assert_eq!(
        unit.proposals
            .approve_from_slack(&rejected_id)
            .map_err(|error| error.message().to_string()),
        Err(format!("proposal {rejected_id} is rejected"))
    );
}

// it: takes a shared memory line from ops only, leaves it to the decider and gives it to every agent
#[test]
fn takes_a_shared_memory_line_from_ops_only_and_leaves_it_to_the_decider() {
    let unit = unit(None);
    unit.storage.set_specialists([
        ("ops".to_string(), Vec::new()),
        ("alpha".to_string(), Vec::new()),
    ]);
    for session in ["alpha", "beta"] {
        assert_eq!(
            unit.remember(session, json!({"text": "x", "scope": "shared"})),
            Err("remember refused: only ops writes the shared memory".to_string())
        );
    }
    let shared = unit
        .remember(
            "ops",
            json!({"text": "deploys freeze on fridays", "scope": "shared"}),
        )
        .expect("remember");
    subset(
        &shared,
        json!({"status": "pending", "tool": "fleet.remember",
            "summary": "remember for shared shared: deploys freeze on fridays",
            "args": {"scope": "shared", "owner": "shared"}}),
    );
    let queued: Vec<String> = unit
        .storage
        .decider_proposals(10)
        .expect("queue")
        .into_iter()
        .map(|proposal| proposal.id)
        .collect();
    assert!(queued.contains(&id_of(&shared)), "the decider sees it");
    let own = unit
        .remember("ops", json!({"text": "own line"}))
        .expect("remember");
    assert_eq!(
        own["status"], "done",
        "its other lines are approved at creation"
    );
    let session = |id: &str| Caller::Session {
        session_id: id.into(),
    };
    for (caller, action) in [("ops", "approve"), ("alpha", "approve"), ("ops", "reject")] {
        let params = json!({"id": id_of(&shared), "reason": "other"});
        let refused = if action == "approve" {
            unit.proposals
                .approve(&session(caller), Some(&params))
                .map(|_| ())
        } else {
            unit.proposals
                .reject(&session(caller), Some(&params))
                .map(|_| ())
        };
        assert_eq!(
            refused.map_err(|error| error.message().to_string()),
            Err(format!(
                "{action} refused: only the decider or the owner decides a shared memory line"
            )),
            "{caller} {action}"
        );
    }
    let other = unit
        .remember("beta", json!({"text": "beta line", "scope": "project"}))
        .expect("remember");
    unit.proposals
        .approve(&session("ops"), Some(&json!({"id": id_of(&other)})))
        .expect("a specialist still decides another line");
    let decider = chief(&unit);
    let approved = unit
        .proposals
        .approve(&decider, Some(&json!({"id": id_of(&shared)})))
        .expect("the decider approves");
    assert_eq!(approved.decision.expect("decision").via, "interlocutor");
    for agent in ["alpha", "gamma", "ops"] {
        let context = unit.context(
            &Caller::Session {
                session_id: agent.into(),
            },
            json!({}),
        );
        let lines = context["self"]["memory"]["shared"]
            .as_array()
            .expect("shared");
        assert_eq!(lines.len(), 1, "{agent}");
        assert_eq!(lines[0]["text"], "deploys freeze on fridays");
    }
}

// it: keeps approval at creation for any proposal but a specialist's definition, whatever its args
#[test]
fn approves_at_creation_a_proposal_whose_args_carry_an_owner_flag() {
    let unit = unit(None);
    unit.storage
        .set_specialists([("alpha".to_string(), Vec::new())]);
    let created = unit.ok(
        "alpha",
        with(comment(), json!({"args": {"body": "hi", "owner": true}})),
    );
    subset(
        &created,
        json!({"status": "approved", "decision": {"via": "proposer"}}),
    );
}
