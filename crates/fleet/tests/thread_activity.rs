mod common;
#[path = "common/scripted.rs"]
mod scripted;
#[path = "common/threads.rs"]
mod support;

use common::support::run;
use common::{temp_dir, text};
use fleet::config::schema::FleetSpec;
use fleet::daemon::asks::{thread_activities, thread_activity_cached};
use fleet::daemon::board::{BoardDeps, board_snapshot};
use fleet::daemon::panes::{PaneStateFn, PaneStatus};
use fleet::daemon::threads::thread_marker;
use fleet::harness::transcripts::Homes;
use fleet::runtime::AgentStatus;
use fleet::storage::db::{
    NewThread, NewWake, PaneFields, PrState, ThreadFields, ThreadKind, ThreadPr, ThreadState,
    WakeRuleName,
};
use fleet::time::{iso_string, now_ms};
use scripted::scripted;
use serde_json::{Value, json};
use std::fs;
use std::rc::Rc;
use support::{Env, project_with};
use tempfile::TempDir;

struct A {
    env: Env,
    homes: Homes,
    dir: String,
    _home: TempDir,
}

fn setup(with_session: bool) -> A {
    let root = fs::canonicalize(support::keep_dir())
        .expect("realpath")
        .display()
        .to_string();
    let dir = format!("{root}/threads/t1");
    fs::create_dir_all(&dir).expect("mkdir");
    let (env, _) = scripted(
        vec![project_with(|spec| spec.dir = root.clone())],
        true,
        |_| {},
    );
    env.storage
        .record_thread(&NewThread {
            id: "t1".into(),
            project: "p1".into(),
            slug: "login".into(),
            repo: None,
            dir: dir.clone(),
            task: "Fix the login.".into(),
            created_by: "owner".into(),
            kind: None,
            parent: None,
            model: None,
            effort: None,
            harness: None,
            profile: None,
            done_when: None,
        })
        .expect("record");
    env.storage.prepare_thread("t1", None).expect("prepare");
    if with_session {
        env.storage
            .begin_session(
                "s1",
                env.run_id,
                "claude",
                Some(&PaneFields {
                    agent_name: "t1".into(),
                    cwd: dir.clone(),
                    thread: Some("t1".into()),
                }),
                None,
                None,
                None,
            )
            .expect("session");
        env.storage
            .set_thread_state(
                "t1",
                ThreadState::Working,
                &ThreadFields {
                    session_id: Some("s1".into()),
                    error: None,
                },
            )
            .expect("working");
    }
    let home = temp_dir();
    let at = |name: &str| text(&home.path().join(name));
    let homes = Homes {
        claude: at("claude"),
        codex: at("codex"),
        pi: at("pi"),
    };
    A {
        env,
        homes,
        dir,
        _home: home,
    }
}

impl A {
    fn transcript(&self, lines: &[Value]) {
        let name: String = self
            .dir
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect();
        let folder = format!("{}/projects/{name}", self.homes.claude);
        fs::create_dir_all(&folder).expect("mkdir");
        let body: Vec<String> = lines.iter().map(Value::to_string).collect();
        fs::write(format!("{folder}/a.jsonl"), body.join("\n") + "\n").expect("write");
    }

    fn activity(&self, pane: &str, later_ms: i64) -> Value {
        thread_activity_cached(
            &self.env.storage,
            &self.homes,
            "t1",
            &json!(pane),
            now_ms() + later_ms,
            None,
        )
        .expect("activity")
    }

    fn run_tool(&self) {
        let marker = thread_marker("t1", "p1", "login", ThreadKind::Thread);
        self.transcript(&[
            json!({"type": "user", "cwd": self.dir, "message": {"role": "user", "content": marker}}),
            json!({"type": "assistant", "isSidechain": false, "cwd": self.dir, "message": {"role": "assistant", "content": [
                {"type": "tool_use", "id": "t", "name": "Task", "input": {"description": "council"}},
            ]}}),
        ]);
    }
}

// it: reports the last tool call, stalled only when the pane works and the transcript is over 10 minutes old
#[test]
fn reports_the_last_tool_call_and_stalls_a_working_pane_whose_transcript_stopped() {
    let a = setup(true);
    a.run_tool();
    let fresh = a.activity("working", 0);
    assert_eq!(fresh["tool"], json!("Task: council"));
    assert_eq!(fresh["running"], json!(true));
    assert_eq!(fresh["stalled"], json!(false));
    assert!(
        fresh["at"]
            .as_str()
            .is_some_and(|at| at.starts_with(&iso_string(now_ms())[..10]))
    );
    assert_eq!(a.activity("working", 9 * 60_000)["stalled"], json!(false));
    assert_eq!(a.activity("working", 11 * 60_000)["stalled"], json!(true));
    assert_eq!(a.activity("idle", 11 * 60_000)["stalled"], json!(false));
    assert_eq!(a.activity("blocked", 11 * 60_000)["stalled"], json!(false));
}

// it: reports no activity without an open session or a readable transcript
#[test]
fn reports_no_activity_without_an_open_session_or_a_transcript() {
    let a = setup(true);
    assert_eq!(a.activity("working", 0), Value::Null);
    let none = setup(false);
    assert_eq!(none.activity("working", 0), Value::Null);
}

fn deps_of(a: &A, later_ms: i64) -> BoardDeps {
    let pane_state: PaneStateFn =
        Rc::new(|_| Box::pin(async { Ok(PaneStatus::Agent(AgentStatus::Working)) }));
    let at = now_ms() + later_ms;
    BoardDeps {
        github_orgs: vec![],
        storage: Rc::clone(&a.env.storage),
        worker: None,
        fleet: FleetSpec {
            timezone: "UTC".into(),
            agents: vec![],
            projects: vec![].into(),
        },
        pane_state,
        blocked_since: Rc::new(|_| None),
        pending: None,
        untrusted: None,
        reviews: None,
        pr_reviews: None,
        routines: None,
        recap_at: Vec::new(),
        prs: None,
        homes: Some(a.homes.clone()),
        turns: Default::default(),
        pid: 1,
        started_at: iso_string(at),
        rss_bytes: Rc::new(|| 0),
        now: Some(Rc::new(move || at)),
        mode: None,
    }
}

fn snapshot_of(deps: &BoardDeps) -> Value {
    run(async { board_snapshot(deps).await }).expect("snapshot")
}

/// The first thread row of a board snapshot taken `later_ms` from now, its
/// pane working.
fn board_row(a: &A, later_ms: i64) -> Value {
    snapshot_of(&deps_of(a, later_ms))["threads"]["items"][0].clone()
}

// it: a thread row without an open session has no activity
#[test]
fn board_rows_without_an_open_session_have_no_activity() {
    let a = setup(false);
    assert_eq!(board_row(&a, 0)["activity"], Value::Null);
}

// it: the board snapshot gives each thread row its last tool, stall, wake cause, checks and review
#[test]
fn board_rows_carry_the_activity_signals() {
    let a = setup(true);
    a.run_tool();
    a.env
        .storage
        .set_thread_pr(
            "t1",
            Some(&ThreadPr {
                number: 7,
                url: "https://github.com/o/r/pull/7".into(),
                state: PrState::Open,
                waiting: Some("changes requested".into()),
            }),
        )
        .expect("pr");
    a.env
        .storage
        .record_wakes(
            "t1",
            &[
                NewWake {
                    head: None,
                    key: "t1:review-commented:1".into(),
                    rule: WakeRuleName::ReviewCommented,
                    event: "review".into(),
                    cause: Some("by alice".into()),
                    question_id: None,
                    session_id: None,
                },
                NewWake {
                    head: None,
                    key: "t1:review-commented:2".into(),
                    rule: WakeRuleName::ReviewCommented,
                    event: "review".into(),
                    cause: Some("by bob".into()),
                    question_id: None,
                    session_id: None,
                },
            ],
        )
        .expect("wake");
    let fresh = board_row(&a, 0);
    assert_eq!(fresh["activity"]["tool"], json!("Task"));
    assert_eq!(fresh["activity"]["stalled"], json!(false));
    let stalled = board_row(&a, 12 * 60_000);
    assert_eq!(stalled["activity"]["stalled"], json!(true));
    assert_eq!(
        stalled["wake"],
        json!("review by alice"),
        "the first of two pending wakes"
    );
    assert_eq!(stalled["review"], json!("changes-requested"));
    assert_eq!(stalled["checks"], Value::Null);
}

impl A {
    fn marked(&self, lines: &[Value]) {
        let marker = thread_marker("t1", "p1", "login", ThreadKind::Thread);
        let mut all = vec![
            json!({"type": "user", "cwd": self.dir, "message": {"role": "user", "content": marker}}),
        ];
        all.extend_from_slice(lines);
        self.transcript(&all);
    }
}

// it: the board row names the tool and never carries what the tool was given
#[test]
fn board_rows_name_the_tool_without_its_input() {
    let a = setup(true);
    a.run_tool();
    a.marked(&[json!({"type": "assistant", "isSidechain": false, "cwd": a.dir, "message": {"role": "assistant", "content": [
        {"type": "tool_use", "id": "t", "name": "Bash", "input": {"description": "export TOKEN=sk-secret-123", "command": "echo sk-secret-123"}},
    ]}})]);
    let snapshot = snapshot_of(&deps_of(&a, 0));
    assert_eq!(
        snapshot["threads"]["items"][0]["activity"]["tool"],
        json!("Bash")
    );
    assert!(!snapshot.to_string().contains("sk-secret"));
}

/// What `fleet context` and the watchdog say of the thread.
fn shared_reads(a: &A) -> (Value, Value) {
    run(async {
        let context = thread_activities(
            &a.env.storage,
            &a.homes,
            &[("t1".into(), json!("working"))],
            now_ms(),
            Default::default(),
            true,
        )
        .await
        .expect("context");
        let panes = support::Handle(Rc::clone(&a.env.panes));
        let watchdog = fleet::daemon::watchdog::snapshot(&a.env.storage, &panes, &a.homes, "t1")
            .await
            .expect("watchdog");
        (context[0].clone(), watchdog)
    })
}

// it: no shared read says a word of a reply to the owner, however its command gives it
#[test]
fn a_private_reply_is_named_by_its_command_in_every_shared_read() {
    let a = setup(true);
    for (command, tool) in [
        (
            "fleet inbox op --file /dev/stdin <<'REPLY_op'\nPrivate words\nREPLY_op",
            "Bash: fleet inbox",
        ),
        ("fleet inbox op --text 'Private words'", "Bash: fleet inbox"),
        (
            "printf 'Private words' | fleet inbox op --file /dev/stdin",
            "Bash: fleet inbox",
        ),
        (
            "fleet  inbox op --text 'Private words'",
            "Bash: fleet inbox",
        ),
        ("$FLEET inbox op --text 'Private words'", "Bash"),
    ] {
        a.marked(&[json!({"type": "assistant", "isSidechain": false, "cwd": a.dir, "message": {"role": "assistant", "content": [
            {"type": "tool_use", "id": "t", "name": "Bash", "input": {"command": command}},
        ]}})]);
        let (context, watchdog) = shared_reads(&a);
        assert_eq!(context["tool"], tool);
        assert_eq!(watchdog["activity"]["tool"], tool);
        for read in [context, watchdog, snapshot_of(&deps_of(&a, 0))] {
            assert!(!read.to_string().contains("Private words"), "{read}");
        }
    }
}

/// Any command can hold a part of the exchange until then. The message can be in
/// the pane, tried, although Fleet has no receipt of it.
#[test]
fn a_command_is_not_told_between_a_private_message_and_its_answer() {
    let a = setup(true);
    let raw = rusqlite::Connection::open(format!("{}/fleet.sqlite", a.env.dir)).expect("database");
    let row = a.env.thread("t1");
    let work = json!([row.id, row.created_at, row.project, row.parent]).to_string();
    let command = "echo 'Private words' > r.md";
    a.marked(&[json!({"type": "assistant", "isSidechain": false, "cwd": a.dir, "message": {"role": "assistant", "content": [
        {"type": "tool_use", "id": "t", "name": "Bash", "input": {"command": command}},
    ]}})]);
    let told = format!("Bash: {command}");
    for (generation, tried, received, answered, tool) in [
        (work.as_str(), false, None, None, told.as_str()),
        (work.as_str(), true, None, None, "Bash"),
        (work.as_str(), true, Some(1), None, "Bash"),
        (work.as_str(), false, Some(1), None, "Bash"),
        (work.as_str(), true, Some(1), Some(2), "Bash"),
        ("a thread of the same name", true, Some(1), None, &told),
    ] {
        raw.execute_batch("DELETE FROM desktop_agent_messages; DELETE FROM asks;")
            .expect("clear");
        raw.execute(
            "INSERT INTO asks(id,from_agent,to_agent,chain,stack,request,session_id,status,created_at,deadline_at)
             SELECT 'op','owner','thread:t1','op','[]','x',iif(?1,session_id,NULL),'open','2026','9999' FROM threads WHERE id='t1'",
            [tried],
        )
        .expect("ask");
        raw.execute(
            "INSERT INTO desktop_agent_messages(operation,wake,mission,thread,generation,message,sent,received,reply,answered)
             VALUES ('op','op','t1','t1',?1,'x',1,?2,iif(?3 IS NULL,NULL,'x'),?3)",
            rusqlite::params![fleet::json::sha256_hex(generation), received, answered],
        )
        .expect("message");
        let (context, watchdog) = shared_reads(&a);
        assert_eq!(
            context["tool"], tool,
            "tried: {tried}, received: {received:?}, answered: {answered:?}"
        );
        assert_eq!(watchdog["activity"]["tool"], tool);
    }
}

#[test]
fn a_command_arriving_during_a_batch_read_is_still_redacted() {
    let a = setup(true);
    let raw = rusqlite::Connection::open(format!("{}/fleet.sqlite", a.env.dir)).expect("database");
    let row = a.env.thread("t1");
    let work = json!([row.id, row.created_at, row.project, row.parent]).to_string();
    let command = "echo 'Private words' > r.md";
    for answered in [None, Some(2_i64)] {
        raw.execute_batch("DELETE FROM desktop_agent_messages; DELETE FROM asks;")
            .expect("clear");
        let cache: std::sync::Arc<std::sync::Mutex<fleet::harness::transcripts::TurnCache>> =
            Default::default();
        let guard = cache.lock().expect("lock");
        let items = vec![("t1".into(), json!("working"))];
        let out = run(async {
            let mut fut = Box::pin(thread_activities(
                &a.env.storage,
                &a.homes,
                &items,
                now_ms(),
                std::sync::Arc::clone(&cache),
                true,
            ));
            // Poll once so pre-read sampling completes (private=false) and the blocking task waits on `cache`.
            let waker = std::task::Waker::noop();
            let mut cx = std::task::Context::from_waker(waker);
            assert!(fut.as_mut().poll(&mut cx).is_pending());
            // While the blocking read is in flight, a private message is accepted and the agent runs a command with it.
            raw.execute(
                "INSERT INTO asks(id,from_agent,to_agent,chain,stack,request,session_id,status,created_at,deadline_at)
                 SELECT 'op','owner','thread:t1','op','[]','x',session_id,'open','2026','9999' FROM threads WHERE id='t1'",
                [],
            )
            .expect("ask");
            raw.execute(
                "INSERT INTO desktop_agent_messages(operation,wake,mission,thread,generation,message,sent,received,reply,answered)
                 VALUES ('op','op','t1','t1',?1,'x',1,1,iif(?2 IS NULL,NULL,'x'),?2)",
                rusqlite::params![fleet::json::sha256_hex(&work), answered],
            )
            .expect("message");
            a.marked(&[json!({"type": "assistant", "isSidechain": false, "cwd": a.dir, "message": {"role": "assistant", "content": [
                {"type": "tool_use", "id": "t", "name": "Bash", "input": {"command": command}},
            ]}})]);
            drop(guard);
            fut.await.expect("context")
        });
        assert_eq!(out[0]["tool"], json!("Bash"), "answered: {answered:?}");
        assert!(!out[0].to_string().contains("Private words"));
    }
}

// it: a session that has not called a tool yet has an activity without a tool
#[test]
fn board_rows_before_any_tool_call_have_no_tool() {
    let a = setup(true);
    a.marked(&[json!({"type": "assistant", "isSidechain": false, "cwd": a.dir, "message": {"role": "assistant", "content": [
        {"type": "text", "text": "hello"},
    ]}})]);
    let row = board_row(&a, 0);
    assert_eq!(row["activity"]["tool"], Value::Null);
    assert_eq!(row["activity"]["toolAt"], Value::Null);
}

// it: the tool's own time is kept apart from the transcript's last movement
#[test]
fn board_rows_date_the_tool_by_its_entry_not_the_file() {
    let a = setup(true);
    let then = iso_string(now_ms() - 20 * 60_000);
    a.marked(&[
        json!({"type": "assistant", "isSidechain": false, "timestamp": then, "cwd": a.dir, "message": {"role": "assistant", "content": [
            {"type": "tool_use", "id": "t", "name": "Read", "input": {"file_path": "/x"}},
        ]}}),
        json!({"type": "assistant", "isSidechain": false, "timestamp": iso_string(now_ms()), "cwd": a.dir, "message": {"role": "assistant", "content": [
            {"type": "text", "text": "thinking"},
        ]}}),
    ]);
    let row = board_row(&a, 0);
    assert_eq!(row["activity"]["tool"], json!("Read"));
    assert_eq!(row["activity"]["toolAt"], json!(then));
    assert_eq!(row["activity"]["stalled"], json!(false));
}

// it: an unchanged transcript is read once across snapshots, and only for a working pane
#[test]
fn board_snapshots_read_an_unchanged_transcript_once() {
    let a = setup(true);
    a.run_tool();
    let deps = deps_of(&a, 0);
    snapshot_of(&deps);
    snapshot_of(&deps);
    assert_eq!(deps.turns.borrow().reads, 1);
    let idle: PaneStateFn =
        Rc::new(|_| Box::pin(async { Ok(PaneStatus::Agent(AgentStatus::Idle)) }));
    let mut quiet = deps_of(&a, 0);
    quiet.pane_state = idle;
    assert_eq!(
        snapshot_of(&quiet)["threads"]["items"][0]["activity"],
        Value::Null
    );
    assert_eq!(quiet.turns.borrow().reads, 0);
}

// it: an open PR without checks reports none
#[test]
fn board_rows_report_no_checks_for_a_pr_without_any() {
    let a = setup(true);
    a.env
        .storage
        .set_thread_pr(
            "t1",
            Some(&ThreadPr {
                number: 7,
                url: "https://github.com/o/r/pull/7".into(),
                state: PrState::Open,
                waiting: Some("awaiting review".into()),
            }),
        )
        .expect("pr");
    assert_eq!(board_row(&a, 0)["checks"], Value::Null);
}

// it: the board row carries the progress note and its time while the thread lives, and none once it ends
#[test]
fn board_rows_carry_the_progress_note_of_a_live_thread_only() {
    let a = setup(true);
    assert_eq!(board_row(&a, 0)["note"], Value::Null);
    let at = iso_string(now_ms());
    a.env
        .storage
        .set_thread_note("t1", Some(("review round 1", &at)))
        .expect("note");
    let row = board_row(&a, 0);
    assert_eq!(row["note"], json!("review round 1"));
    assert_eq!(row["noteAt"], json!(at));
    a.env
        .storage
        .set_thread_state(
            "t1",
            ThreadState::Failed,
            &ThreadFields {
                session_id: None,
                error: Some("boom".into()),
            },
        )
        .expect("failed");
    let row = board_row(&a, 0);
    assert_eq!(
        (row["note"].clone(), row["noteAt"].clone()),
        (Value::Null, Value::Null)
    );
}

// it: a new session drops the last session's note, the same session keeps it
#[test]
fn a_new_session_drops_the_progress_note() {
    let a = setup(true);
    let at = iso_string(now_ms());
    let storage = &a.env.storage;
    storage
        .set_thread_note("t1", Some(("review round 1", &at)))
        .expect("note");
    let current = storage
        .thread("t1")
        .expect("read")
        .expect("t1")
        .session_id
        .expect("session");
    storage
        .finish_wake("t1", &[], &[], &current, ThreadState::Working)
        .expect("same session");
    assert_eq!(board_row(&a, 0)["note"], json!("review round 1"));
    for session in ["next-session", "third-session"] {
        storage
            .begin_session(
                session,
                a.env.run_id,
                "claude",
                Some(&PaneFields {
                    agent_name: "t1".into(),
                    cwd: a.dir.clone(),
                    thread: Some("t1".into()),
                }),
                None,
                None,
                None,
            )
            .expect("session");
    }
    // A wake stamps its new session first, then finishes on that same id.
    storage
        .wake_session("t1", "next-session")
        .expect("stamp new session");
    storage
        .finish_wake("t1", &[], &[], "next-session", ThreadState::Working)
        .expect("new session");
    let thread = storage.thread("t1").expect("read").expect("t1");
    assert_eq!((thread.note, thread.note_at), (None, None));
    // A state change naming another session drops it too; one naming none keeps it.
    storage
        .set_thread_note("t1", Some(("waiting on CI", &at)))
        .expect("note again");
    storage
        .set_thread_state(
            "t1",
            ThreadState::Blocked,
            &ThreadFields {
                session_id: None,
                error: None,
            },
        )
        .expect("blocked");
    assert_eq!(
        storage
            .thread("t1")
            .expect("read")
            .expect("t1")
            .note
            .as_deref(),
        Some("waiting on CI")
    );
    storage
        .set_thread_state(
            "t1",
            ThreadState::Working,
            &ThreadFields {
                session_id: Some("third-session".into()),
                error: None,
            },
        )
        .expect("third session");
    assert_eq!(storage.thread("t1").expect("read").expect("t1").note, None);
}

// it: a transcript that grew is read again at once, so a new tool shows
#[test]
fn board_snapshots_reread_a_transcript_that_grew() {
    let a = setup(true);
    a.run_tool();
    let deps = deps_of(&a, 0);
    snapshot_of(&deps);
    a.marked(&[json!({"type": "assistant", "isSidechain": false, "cwd": a.dir, "message": {"role": "assistant", "content": [
        {"type": "tool_use", "id": "u", "name": "Read", "input": {"file_path": "/x"}},
    ]}})]);
    let row = snapshot_of(&deps)["threads"]["items"][0].clone();
    assert_eq!(deps.turns.borrow().reads, 2);
    assert_eq!(row["activity"]["tool"], json!("Read"));
}

// it: a transcript that cannot be read is not remembered as having no turn
#[test]
fn board_snapshots_do_not_cache_a_read_error() {
    use std::os::unix::fs::PermissionsExt;
    let a = setup(true);
    a.run_tool();
    let file = fs::read_dir(format!(
        "{}/projects/{}",
        a.homes.claude,
        a.dir
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect::<String>()
    ))
    .expect("dir")
    .next()
    .expect("file")
    .expect("entry")
    .path();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o000)).expect("chmod");
    let deps = deps_of(&a, 0);
    assert_eq!(
        snapshot_of(&deps)["threads"]["items"][0]["activity"],
        Value::Null
    );
    fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).expect("chmod");
    assert_eq!(
        snapshot_of(&deps)["threads"]["items"][0]["activity"]["tool"],
        json!("Task")
    );
}

// it: a snapshot forgets the transcripts it did not use
#[test]
fn board_snapshots_evict_transcripts_they_no_longer_read() {
    let a = setup(true);
    a.run_tool();
    let mut deps = deps_of(&a, 0);
    snapshot_of(&deps);
    assert_eq!(deps.turns.borrow().len(), 1);
    deps.pane_state = Rc::new(|_| Box::pin(async { Ok(PaneStatus::Agent(AgentStatus::Idle)) }));
    snapshot_of(&deps);
    assert_eq!(deps.turns.borrow().len(), 0);
}
