mod common;

use common::database::open_storage;
use common::support::run;
use fleet::daemon::socket::CallError;
use fleet::daemon::threads::cost::Cost;
use fleet::harness::transcripts::{Budget, Homes};
use fleet::peer::caller::Caller;
use fleet::storage::db::{NewThread, PaneFields, Storage, ThreadFields, ThreadState};
use fleet::time::{iso_string, now_ms};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::fs;
use std::path::Path;
use std::rc::Rc;
use tempfile::TempDir;
use tokio::sync::Mutex;

struct T {
    _root: TempDir,
    cwd: String,
    homes: Homes,
    storage: Rc<Storage>,
    db: Connection,
    run: i64,
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn setup() -> T {
    let root = tempfile::tempdir().expect("temp dir");
    let real = fs::canonicalize(root.path()).expect("real path");
    let cwd = text(&real.join("work"));
    fs::create_dir_all(&cwd).expect("cwd");
    let homes = Homes {
        claude: text(&real.join("claude")),
        codex: text(&real.join("codex")),
        pi: text(&real.join("pi")),
    };
    fs::create_dir_all(&homes.claude).expect("claude home");
    let path = real.join("fleet.sqlite");
    let storage = Rc::new(open_storage(&path).expect("open storage"));
    let (run, _) = storage.begin_run(1).expect("run");
    for id in ["t1", "t2"] {
        storage.record_thread(&thread(id, &cwd)).expect("thread");
    }
    let db = Connection::open(&path).expect("open raw");
    T {
        _root: root,
        cwd,
        homes,
        storage,
        db,
        run: run.id,
    }
}

fn thread(id: &str, cwd: &str) -> NewThread {
    NewThread {
        id: id.to_string(),
        project: "p1".to_string(),
        slug: id.to_string(),
        repo: None,
        dir: cwd.to_string(),
        task: "do it".to_string(),
        created_by: "owner".to_string(),
        kind: None,
        parent: None,
        model: None,
        effort: None,
        harness: None,
        profile: None,
        done_when: None,
    }
}

/// A pane session (with a thread) or a one-shot (with stored tokens).
struct Row<'a> {
    id: &'a str,
    harness: &'a str,
    thread: Option<&'a str>,
    chain: Option<&'a str>,
    window: (&'a str, Option<&'a str>),
    label: (Option<&'a str>, Option<&'a str>),
    tokens: Option<(i64, i64, i64)>,
}

impl T {
    fn session(&self, row: Row<'_>) {
        let kind = if row.thread.is_some() {
            "pane"
        } else {
            "one-shot"
        };
        let cwd = row.thread.map(|_| self.cwd.clone());
        let tokens = row.tokens;
        self.db
            .execute(
                "INSERT INTO sessions (id, run_id, kind, harness, cwd, thread, chain, started_at, ended_at, profile, stage, input_tokens, cached_input_tokens, output_tokens) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                params![
                    row.id,
                    self.run,
                    kind,
                    row.harness,
                    cwd,
                    row.thread,
                    row.chain,
                    row.window.0,
                    row.window.1,
                    row.label.0,
                    row.label.1,
                    tokens.map(|t| t.0),
                    tokens.map(|t| t.1),
                    tokens.map(|t| t.2),
                ],
            )
            .expect("insert session");
    }

    fn pane(
        &self,
        id: &str,
        harness: &str,
        window: (&str, Option<&str>),
        label: (Option<&str>, Option<&str>),
    ) {
        self.session(Row {
            id,
            harness,
            thread: Some("t1"),
            chain: None,
            window,
            label,
            tokens: None,
        });
    }

    fn judge(&self, id: &str, chain: &str, profile: &str, tokens: Option<(i64, i64, i64)>) {
        self.session(Row {
            id,
            harness: "codex",
            thread: None,
            chain: Some(chain),
            window: ("2026-11-13T10:30:00.000Z", Some("2026-11-13T10:31:00.000Z")),
            label: (Some(profile), Some("adversary")),
            tokens,
        });
    }

    fn claude_transcript(&self, name: &str, lines: &[Value]) {
        let folder: String = self
            .cwd
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect();
        let dir = Path::new(&self.homes.claude).join("projects").join(folder);
        fs::create_dir_all(&dir).expect("folder");
        let body: String = lines.iter().map(|line| format!("{line}\n")).collect();
        fs::write(dir.join(name), body).expect("transcript");
    }

    fn cost(&self, budget: Budget) -> Cost {
        Cost {
            storage: Rc::clone(&self.storage),
            homes: self.homes.clone(),
            lock: std::rc::Rc::new(Mutex::new(())),
            budget,
        }
    }

    fn call_with(&self, budget: Budget, params: Value) -> Result<Value, CallError> {
        self.call_as(Caller::Owner, budget, params)
    }

    fn call_as(&self, caller: Caller, budget: Budget, params: Value) -> Result<Value, CallError> {
        let cost = self.cost(budget);
        run(async { cost.call(&caller, Some(&params)).await })
    }

    fn call(&self) -> Value {
        self.call_with(Budget::default(), json!({"id": "t1"}))
            .expect("thread-cost")
    }
}

/// A Claude call of `input` uncached, 10 cache writes and 20 cache reads.
fn call(cwd: &str, id: &str, at: &str, input: u64, output: u64) -> Value {
    json!({
        "type": "assistant",
        "cwd": cwd,
        "timestamp": at,
        "message": {"id": id, "usage": {
            "input_tokens": input,
            "cache_creation_input_tokens": 10,
            "cache_read_input_tokens": 20,
            "output_tokens": output,
        }},
    })
}

fn tokens(input: u64, cached: u64, output: u64) -> Value {
    json!({"input": input, "cached": cached, "output": output, "total": input + output})
}

/// it: gives each entry to the latest-started session whose half-open
/// window holds it, by stage and profile, with the adversaries' stored tokens
#[test]
fn reads_a_thread_cost_for_the_owner_and_a_session_that_controls_the_thread_only() {
    {
        let t = setup();
        t.storage
            .begin_session("s-other", t.run, "claude", None, None, None, None)
            .expect("session");
        t.storage
            .begin_session(
                "s-own",
                t.run,
                "claude",
                Some(&PaneFields {
                    agent_name: "worker".into(),
                    cwd: t.cwd.clone(),
                    thread: Some("t1".into()),
                }),
                None,
                None,
                None,
            )
            .expect("session");
        t.storage
            .set_thread_state(
                "t1",
                ThreadState::Working,
                &ThreadFields {
                    session_id: Some("s-own".into()),
                    error: None,
                },
            )
            .expect("working");
        for id in ["t1", "nope"] {
            let refused = t
                .call_as(
                    Caller::Session {
                        session_id: "s-other".into(),
                    },
                    Budget::default(),
                    json!({ "id": id }),
                )
                .expect_err("refused");
            assert_eq!(
                refused.message(),
                format!(
                    "thread-cost refused: only the owner, chief-of-staff or a thread that controls {id} reads its cost"
                )
            );
        }
        assert_eq!(
            t.call_as(Caller::Owner, Budget::default(), json!({ "id": "t1" }))
                .expect("owner")["thread"],
            json!("t1")
        );
        assert_eq!(
            t.call_as(
                Caller::Session {
                    session_id: "s-own".into(),
                },
                Budget::default(),
                json!({ "id": "t1" })
            )
            .expect("own session")["thread"],
            json!("t1")
        );
    }
}

#[test]
fn sums_a_threads_sessions_by_stage_and_profile() {
    let t = setup();
    t.pane(
        "s0",
        "claude",
        ("2026-11-13T09:00:00.000Z", Some("2026-11-13T09:30:00.000Z")),
        (None, None),
    );
    t.pane(
        "s1",
        "claude",
        ("2026-11-13T10:00:00.000Z", Some("2026-11-13T11:00:30.000Z")),
        (Some("fable"), Some("plan")),
    );
    t.pane(
        "s2",
        "claude",
        ("2026-11-13T11:00:00.000Z", None),
        (Some("sonnet"), Some("implement")),
    );
    t.judge("j1", "plan-adversary:t1", "sol", Some((100, 40, 10)));
    t.judge("j2", "plan-adversary:t1", "glm", None);
    t.judge("other", "plan-adversary:t2", "sol", Some((9, 9, 9)));
    let cwd = t.cwd.clone();
    t.claude_transcript(
        "a.jsonl",
        &[
            call(&cwd, "end", "2026-11-13T09:30:00.000Z", 500, 500),
            call(&cwd, "before", "2026-11-13T09:59:59.999Z", 1000, 1000),
            call(&cwd, "start", "2026-11-13T10:00:00.000Z", 1, 1),
            call(&cwd, "offset", "2026-11-13T12:30:00.000+02:00", 2, 2),
            call(&cwd, "bound", "2026-11-13T11:00:00.000Z", 4, 4),
        ],
    );
    t.claude_transcript(
        "b.jsonl",
        &[call(&cwd, "overlap", "2026-11-13T11:00:10.000Z", 8, 8)],
    );
    let cost = t.call();
    assert_eq!(cost["thread"], "t1");
    assert!(cost["asOf"].as_str().is_some_and(|at| at.ends_with('Z')));
    let sessions = cost["sessions"].as_array().expect("sessions");
    assert_eq!(sessions.len(), 3);
    assert_eq!(sessions[0]["id"], "s0");
    assert_eq!(sessions[0]["profile"], Value::Null);
    assert_eq!(sessions[0]["tokens"], tokens(0, 0, 0));
    assert_eq!(sessions[0]["status"], "missing");
    assert_eq!(sessions[1]["id"], "s1");
    assert_eq!(sessions[1]["profile"], "fable");
    assert_eq!(sessions[1]["stage"], "plan");
    assert_eq!(sessions[1]["tokens"], tokens(1 + 2 + 60, 40, 3));
    assert_eq!(sessions[1]["status"], "complete");
    assert_eq!(sessions[2]["id"], "s2");
    assert_eq!(sessions[2]["tokens"], tokens(4 + 8 + 60, 40, 12));
    assert_eq!(sessions[2]["status"], "complete");
    let adversaries = cost["adversaries"].as_array().expect("adversaries");
    let ids: Vec<&str> = adversaries
        .iter()
        .map(|judge| judge["id"].as_str().unwrap_or_default())
        .collect();
    assert_eq!(ids, ["j1", "j2"]);
    assert_eq!(adversaries[0]["tokens"], tokens(100, 40, 10));
    assert_eq!(adversaries[0]["status"], "complete");
    assert_eq!(adversaries[1]["tokens"], tokens(0, 0, 0));
    assert_eq!(adversaries[1]["status"], "missing");
    assert_eq!(
        cost["byStage"],
        json!({
            "adversary": tokens(100, 40, 10),
            "implement": tokens(72, 40, 12),
            "plan": tokens(63, 40, 3),
            "unknown": tokens(0, 0, 0),
        })
    );
    assert_eq!(
        cost["byProfile"],
        json!({
            "fable": tokens(63, 40, 3),
            "glm": tokens(0, 0, 0),
            "sol": tokens(100, 40, 10),
            "sonnet": tokens(72, 40, 12),
            "unknown": tokens(0, 0, 0),
        })
    );
    assert_eq!(cost["total"], tokens(235, 120, 25));
    assert_eq!(cost["status"], "missing");
}

/// it: marks a session complete when an owned transcript has a line in its
/// window (zero usage included), missing otherwise, partial past a cap
#[test]
fn marks_each_session_complete_partial_or_missing() {
    let t = setup();
    t.pane(
        "old",
        "claude",
        ("2026-11-13T08:00:00.000Z", Some("2026-11-13T09:00:00.000Z")),
        (None, None),
    );
    t.pane(
        "gap",
        "claude",
        ("2026-11-13T09:00:00.000Z", Some("2026-11-13T10:00:00.000Z")),
        (None, None),
    );
    t.pane("pi", "pi", ("2026-11-13T10:00:00.000Z", None), (None, None));
    let cwd = t.cwd.clone();
    t.claude_transcript(
        "a.jsonl",
        &[json!({"type": "user", "cwd": cwd, "timestamp": "2026-11-13T08:30:00.000Z"})],
    );
    let cost = t.call();
    let statuses: Vec<(&str, &str)> = cost["sessions"]
        .as_array()
        .expect("sessions")
        .iter()
        .map(|s| {
            (
                s["id"].as_str().unwrap_or_default(),
                s["status"].as_str().unwrap_or_default(),
            )
        })
        .collect();
    assert_eq!(
        statuses,
        [("old", "complete"), ("gap", "missing"), ("pi", "missing")]
    );
    assert_eq!(cost["sessions"][0]["tokens"], tokens(0, 0, 0));
    assert_eq!(cost["byStage"], json!({"unknown": tokens(0, 0, 0)}));
    assert_eq!(cost["byProfile"], json!({"unknown": tokens(0, 0, 0)}));
    assert_eq!(cost["status"], "missing");
    let capped = t
        .call_with(
            Budget {
                file_bytes: 8,
                left: 1024,
            },
            json!({"id": "t1"}),
        )
        .expect("thread-cost");
    assert_eq!(capped["sessions"][0]["status"], "partial");
    assert_eq!(capped["sessions"][1]["status"], "partial");
}

/// it: gives an entry at a session's end to the session starting there, a
/// streamed call to the session of its first snapshot, and nothing past `asOf`
#[test]
fn assigns_touching_windows_straddling_calls_and_stops_at_as_of() {
    let t = setup();
    t.pane(
        "a",
        "claude",
        ("2026-11-13T10:00:00.000Z", Some("2026-11-13T11:00:00.000Z")),
        (None, None),
    );
    t.pane(
        "b",
        "claude",
        ("2026-11-13T11:00:00.000Z", Some("2099-06-01T00:00:00.000Z")),
        (None, None),
    );
    let cwd = t.cwd.clone();
    t.claude_transcript(
        "a.jsonl",
        &[
            call(&cwd, "edge", "2026-11-13T11:00:00.000Z", 1, 1),
            call(&cwd, "streamed", "2026-11-13T11:00:30.000Z", 2, 5),
            call(&cwd, "streamed", "2026-11-13T10:59:00.000Z", 2, 1),
            call(&cwd, "future", "2099-01-01T00:00:00.000Z", 100, 100),
        ],
    );
    let cost = t.call();
    assert_eq!(cost["sessions"][0]["tokens"], tokens(2 + 30, 20, 5));
    assert_eq!(cost["sessions"][1]["tokens"], tokens(1 + 30, 20, 1));
}

/// it: marks partial every session of a group with an unreadable transcript
#[test]
fn marks_a_group_with_an_unreadable_transcript_partial() {
    use std::os::unix::fs::PermissionsExt;
    let t = setup();
    t.pane(
        "a",
        "claude",
        ("2026-11-13T10:00:00.000Z", None),
        (None, None),
    );
    let cwd = t.cwd.clone();
    t.claude_transcript(
        "a.jsonl",
        &[call(&cwd, "m", "2026-11-13T10:00:01.000Z", 1, 1)],
    );
    t.claude_transcript(
        "b.jsonl",
        &[call(&cwd, "n", "2026-11-13T10:00:02.000Z", 1, 1)],
    );
    let folder = Path::new(&t.homes.claude).join("projects");
    let locked = fs::read_dir(&folder)
        .expect("projects")
        .next()
        .expect("folder")
        .expect("entry")
        .path()
        .join("b.jsonl");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).expect("chmod");
    let cost = t.call();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o600)).expect("chmod back");
    assert_eq!(cost["sessions"][0]["tokens"], tokens(31, 20, 1));
    assert_eq!(cost["sessions"][0]["status"], "partial");
    assert_eq!(cost["status"], "partial");
}

/// it: refuses an unknown thread and any parameter but id
#[test]
fn refuses_an_unknown_thread() {
    let t = setup();
    match t.call_with(Budget::default(), json!({"id": "nope"})) {
        Err(CallError::Refused(message)) => assert_eq!(message, "unknown thread: nope"),
        other => panic!("{other:?}"),
    }
    let extra = t.call_with(Budget::default(), json!({"id": "t1", "as": 1}));
    assert!(matches!(extra, Err(CallError::Range(_))), "{extra:?}");
}

/// it: reads the Codex day folder of a session that began days before its
/// thread
#[test]
fn reads_codex_rollouts_of_a_session_older_than_its_thread() {
    let t = setup();
    let start = now_ms() - 5 * 86_400_000;
    let started = iso_string(start);
    let call_at = iso_string(start + 60_000);
    t.pane(
        "old",
        "codex",
        (&started, Some(&iso_string(start + 120_000))),
        (None, None),
    );
    let date = jiff::Timestamp::from_millisecond(start)
        .expect("timestamp")
        .to_zoned(jiff::tz::TimeZone::system())
        .strftime("%Y/%m/%d")
        .to_string();
    let dir = Path::new(&t.homes.codex).join("sessions").join(date);
    fs::create_dir_all(&dir).expect("day folder");
    let lines = [
        json!({"type": "session_meta", "timestamp": started, "payload": {"id": "r1", "cwd": t.cwd, "source": "cli"}}),
        json!({"timestamp": call_at, "type": "event_msg", "payload": {"type": "token_count", "info": {"total_token_usage": {"input_tokens": 100, "cached_input_tokens": 40, "output_tokens": 7, "total_tokens": 107}}}}),
    ];
    let body: String = lines.iter().map(|line| format!("{line}\n")).collect();
    fs::write(dir.join("rollout-old.jsonl"), body).expect("rollout");
    let cost = t.call();
    assert_eq!(cost["sessions"][0]["status"], "complete");
    assert_eq!(cost["sessions"][0]["tokens"], tokens(100, 40, 7));
}
