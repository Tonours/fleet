//! Port of `test/storage.test.ts`, plus the cases that have no TS test: the
//! schema dump, the populated TS database and the online backup.

mod common;

use common::database::open_storage;
use common::temp_dir;
use fleet::storage::db::{
    AskRecord, AskStatus, BriefRecord, BriefStatus, BriefSynthesis, EffectEnd, EffectFields,
    EndedTick, EventKind, MIGRATIONS, MemoryChange, MemoryScope, NewAsk, NewBrief, NewProposal,
    NewQuestion, NewSlackPost, NewThread, NewTick, NewWake, Page, PaneFields, PrState,
    Precondition, ProposalChange, ProposalDecision, ProposalOutcome, ProposalRecord,
    ProposalStatus, PruneCounts, QuestionAnswer, QuestionFrom, QuestionOption, QuestionRecord,
    QuestionStatus, RejectReason, Resolved, ReviewState, ReviewVerdict, RunEnd, SCHEMA_VERSION,
    SessionEnd, SessionKind, SessionLabel, SessionOutcome, SessionStage, SessionTokens,
    SlackInboxKind, SlackInboxRow, SlackInboxState, SlackKind, SlackMode, Storage, StorageSettings,
    ThreadFields, ThreadKind, ThreadPr, ThreadRecord, ThreadResolution, ThreadState, TickCount,
    TickOutcome, TickRecord, TicketPatch, TicketState, WakeDelivery, WakeRuleName,
};
use fleet::storage::db::{
    DeferredHandoverState, NewDeferredHandover, NewQueuedStart, QueuedStartState,
};
use fleet::storage::db::{FixGrant, NewTicket};
use fleet::storage::db::{PR_FOLLOWUPS, THREADS_OVER_BUDGET};
use rusqlite::Connection;
use serde_json::json;
use std::fs;
use std::path::{Path, PathBuf};

// Historical fixtures start from today's schema. Drop the private desktop
// tables in foreign-key order before reconstructing any earlier version.
macro_rules! undo_desktop {
    ($rest:literal) => {
        concat!(
            "DROP TABLE factory_told; ",
            "DROP TABLE order_wakes; ",
            "DROP TABLE factory_learning; ",
            "DROP TRIGGER factory_session; ",
            "ALTER TABLE sessions DROP COLUMN factory_order; ",
            "ALTER TABLE questions DROP COLUMN factory_order; ",
            "DROP TABLE slack_says; ",
            "DROP TABLE dispatches; DROP TABLE dispatch_receipts; DROP TABLE dispatch_past_branches; ",
            "ALTER TABLE tickets DROP COLUMN order_request; ",
            "DROP TABLE factory_improvements; DROP TABLE factory_studies; ",
            "DROP TRIGGER factory_orders_branch; DROP TABLE factory_facts; DROP TABLE factory_orders; ",
            "DROP TABLE slack_review_retries; ",
            "DROP TABLE linear_fix_grants; ",
            "DROP TABLE slack_origins; ",
            "DROP TABLE slack_tickets; ",
            "DROP TABLE decider_incidents; ",
            "DROP INDEX IF EXISTS idx_questions_decided; ",
            "DROP INDEX IF EXISTS idx_proposals_decided; ",
            "DROP INDEX IF EXISTS idx_proposals_settled; ",
            "DROP INDEX IF EXISTS idx_threads_live; ",
            "DROP INDEX IF EXISTS idx_threads_kept; ",
            "DROP INDEX IF EXISTS idx_threads_live_slug; ",
            "DROP INDEX IF EXISTS idx_questions_board; ",
            "DROP INDEX IF EXISTS idx_questions_open_thread; ",
            "DROP INDEX IF EXISTS idx_questions_tick; ",
            "DROP INDEX IF EXISTS idx_tickets_tick; ",
            "DROP INDEX IF EXISTS idx_sessions_chain; ",
            "DROP TABLE desktop_agent_messages; DROP TABLE desktop_advice; ",
            "DROP TABLE work_dependencies; DROP TABLE work_activity; DROP TABLE work_results; ",
            "DROP TRIGGER review_withdrawn; DROP TRIGGER review_question; DROP TRIGGER review_choice; DROP TABLE review_actions; DROP TABLE review_choices; DROP TABLE review_batches; DROP TABLE review_tracking; ",
            "DROP TABLE review_writes; DROP TABLE review_requests; ",
            "DROP TABLE proof_files; DROP TABLE pr_proofs; DROP TABLE proof_operations; ",
            "DROP TRIGGER mission_pr_observed; DROP TRIGGER mission_pr_linked; DROP TABLE mission_prs; DROP TABLE mission_threads; ",
            "DROP TABLE mission_operations; DROP TABLE mission_plans; DROP TABLE desktop_missions; ",
        "DROP TRIGGER decision_changed; DROP TRIGGER decision_removed; DROP TRIGGER decision_scope; DROP TRIGGER decision_delivered; ",
            "DROP TABLE decision_deliveries; DROP TABLE decision_receipts; DROP TABLE decision_members; DROP TABLE decision_groups; ",
            "DROP TABLE desktop_alerts; DROP TABLE desktop_watches; DROP TABLE desktop_policy; ",
            "DROP TABLE desktop_returns; DROP TABLE desktop_reads; DROP TABLE desktop_turns; ",
            "DROP TABLE desktop_aliases; DROP TABLE desktop_conversations; ",
            $rest
        )
    };
}

const UNDO_V69: &str = undo_desktop!(
    "ALTER TABLE queue_caps DROP COLUMN hold; ALTER TABLE tickets DROP COLUMN move_attempts; ALTER TABLE questions DROP COLUMN reminded_at; DROP TABLE review_followups; DROP TABLE reaction_triggers; DROP TABLE reaction_gate; ALTER TABLE wakes DROP COLUMN head; DROP TABLE reviewer_slack; DROP TABLE fixed_notices; DROP TABLE followups; ALTER TABLE threads DROP COLUMN resolve_reason; ALTER TABLE threads DROP COLUMN done_evidence; ALTER TABLE threads DROP COLUMN done_when; DROP TABLE ladder; ALTER TABLE sessions DROP COLUMN launch; ALTER TABLE sessions DROP COLUMN follow_up; ALTER TABLE sessions DROP COLUMN mode; DROP TRIGGER thread_steps_question_delete; DROP TRIGGER thread_steps_question_update; DROP TRIGGER thread_steps_question_insert; DROP TRIGGER thread_steps_thread_delete; DROP TRIGGER thread_steps_thread_update; DROP TRIGGER thread_steps_thread_insert; DROP TABLE thread_steps;"
);

const UNDO_V68: &str = "DROP INDEX wakes_started; DROP INDEX ticks_ended;";

const UNDO_V67: &str = "DROP TABLE journal_meta; DROP TABLE journal;\nCREATE TABLE owner_events_v65 (
    id TEXT PRIMARY KEY,
    kind TEXT NOT NULL CHECK (kind IN ('ready', 'feedback', 'red', 'ended', 'pane', 'thread', 'ticket', 'budget', 'report', 'approved')),
    subject TEXT NOT NULL, body TEXT NOT NULL, thread TEXT, outcome TEXT, acted_at TEXT,
    created_at TEXT NOT NULL, closed_at TEXT, tick TEXT
);
INSERT INTO owner_events_v65 (id,kind,subject,body,thread,outcome,acted_at,created_at,closed_at,tick)
    SELECT id,kind,subject,body,thread,outcome,acted_at,created_at,closed_at,tick FROM owner_events;
DROP TABLE owner_events;
ALTER TABLE owner_events_v65 RENAME TO owner_events;
CREATE UNIQUE INDEX owner_events_one_open ON owner_events (kind, subject) WHERE closed_at IS NULL AND kind IN ('ready', 'pane', 'thread', 'ticket', 'budget');
CREATE INDEX owner_events_open ON owner_events (subject) WHERE closed_at IS NULL;
CREATE INDEX owner_events_created ON owner_events (created_at);
ALTER TABLE owner_prs DROP COLUMN conflict;";

fn db_path(dir: &tempfile::TempDir) -> PathBuf {
    dir.path().join("fleet.sqlite")
}

fn open(path: &Path) -> Storage {
    open_storage(path).expect("open storage")
}

/// Replays every migration when `path` is missing.
fn migrate(path: &Path) -> Storage {
    Storage::open(path).expect("open storage")
}

/// `new Database(path)`: better-sqlite3 turns foreign keys on by default.
fn raw(path: &Path) -> Connection {
    let conn = Connection::open(path).expect("open raw");
    conn.execute_batch("PRAGMA foreign_keys = ON")
        .expect("pragma");
    conn
}

fn user_version(conn: &Connection) -> i64 {
    conn.pragma_query_value(None, "user_version", |row| row.get(0))
        .expect("user_version")
}

fn violations(conn: &Connection) -> usize {
    let mut statement = conn.prepare("PRAGMA foreign_key_check").expect("prepare");
    statement.query_map([], |_| Ok(())).expect("query").count()
}

fn column_names(conn: &Connection, table: &str) -> Vec<String> {
    let mut statement = conn
        .prepare(&format!("PRAGMA table_info({table})"))
        .expect("prepare");
    statement
        .query_map([], |row| row.get::<_, String>("name"))
        .expect("query")
        .map(|name| name.expect("name"))
        .collect()
}

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| item.to_string()).collect()
}

fn some(text: &str) -> Option<String> {
    Some(text.to_string())
}

fn err_text<T: std::fmt::Debug>(result: Result<T, fleet::storage::db::StorageError>) -> String {
    result.expect_err("expected a storage error").to_string()
}

fn exec_err(conn: &Connection, sql: &str) -> String {
    conn.execute_batch(sql)
        .expect_err("expected the statement to fail")
        .to_string()
}

fn now_iso() -> String {
    fleet::time::iso_string(fleet::time::now_ms())
}

fn pane(agent_name: &str, cwd: &str, thread: Option<&str>) -> PaneFields {
    PaneFields {
        agent_name: agent_name.to_string(),
        cwd: cwd.to_string(),
        thread: thread.map(str::to_string),
    }
}

/// The `recordThread` argument every thread test repeats.
fn new_thread(id: &str) -> NewThread {
    NewThread {
        id: id.to_string(),
        project: "p1".to_string(),
        slug: "s".to_string(),
        repo: None,
        dir: format!("/d/{id}"),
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

fn no_fields() -> ThreadFields {
    ThreadFields::default()
}

fn decision(at: &str, via: &str) -> ProposalDecision {
    ProposalDecision {
        at: at.to_string(),
        via: via.to_string(),
        reason: None,
        note: None,
    }
}

fn wake(key: &str, rule: WakeRuleName, event: &str) -> NewWake {
    NewWake {
        head: None,
        key: key.to_string(),
        rule,
        event: event.to_string(),
        cause: None,
        question_id: None,
        session_id: None,
    }
}

fn tokens(input: i64, cached: i64, output: i64) -> SessionTokens {
    SessionTokens {
        input_tokens: input,
        cached_input_tokens: cached,
        output_tokens: output,
    }
}

fn ids_of<T>(list: &[T], id: impl Fn(&T) -> &str) -> Vec<String> {
    list.iter().map(|item| id(item).to_string()).collect()
}

fn ask_ids(list: &[AskRecord]) -> Vec<String> {
    ids_of(list, |ask| &ask.id)
}

fn question_ids(list: &[QuestionRecord]) -> Vec<String> {
    ids_of(list, |question| &question.id)
}

fn proposal_ids(list: &[ProposalRecord]) -> Vec<String> {
    ids_of(list, |proposal| &proposal.id)
}

fn thread_ids(list: &[fleet::storage::db::ThreadRecord]) -> Vec<String> {
    ids_of(list, |thread| &thread.id)
}

fn wake_keys(list: &[fleet::storage::db::WakeRecord]) -> Vec<String> {
    ids_of(list, |wake| &wake.key)
}

const UNDO_V22: &str = "ALTER TABLE sessions DROP COLUMN args; DROP TABLE reviews; ALTER TABLE asks DROP COLUMN typed_at; ALTER TABLE threads DROP COLUMN done_at";

// it: opens in WAL mode with synchronous FULL and foreign keys on
#[test]
fn opens_in_wal_mode_with_synchronous_full_and_foreign_keys_on() {
    let dir = temp_dir();
    let path = db_path(&dir);
    migrate(&path).close().expect("close");
    let db = raw(&path);
    let mode: String = db
        .pragma_query_value(None, "journal_mode", |row| row.get(0))
        .expect("journal_mode");
    assert_eq!(mode, "wal");
    assert_eq!(user_version(&db), SCHEMA_VERSION);
}

// it: applies migrations once; reopening is a no-op that keeps the data
#[test]
fn applies_migrations_once_reopening_is_a_no_op_that_keeps_the_data() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let first = migrate(&path);
    let (run, _) = first.begin_run(1).expect("begin run");
    first.end_run(run.id, RunEnd::Clean).expect("end run");
    first.close().expect("close");
    let second = open(&path);
    let reread = second.run(run.id).expect("run").expect("run row");
    assert_eq!(reread.id, run.id);
    assert!(reread.clean);
    assert_eq!(reread.reason, Some(RunEnd::Clean));
    second.close().expect("close");
}

// it: reports the settings of its own connection
#[test]
fn reports_the_settings_of_its_own_connection() {
    let dir = temp_dir();
    let storage = migrate(&db_path(&dir));
    assert_eq!(
        storage.settings().expect("settings"),
        StorageSettings {
            journal_mode: "wal".to_string(),
            synchronous: 2,
            foreign_keys: true,
            schema_version: SCHEMA_VERSION,
        }
    );
    storage.close().expect("close");
}

// it: refuses a schema version newer than the code, leaving the file untouched
#[test]
fn refuses_a_schema_version_newer_than_the_code_leaving_the_file_untouched() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let db = raw(&path);
    db.execute_batch(&format!("PRAGMA user_version = {}", SCHEMA_VERSION + 1))
        .expect("set version");
    drop(db);
    let message = err_text(Storage::open(&path));
    assert!(message.contains("newer than this daemon"), "{message}");
    assert_eq!(
        message,
        format!(
            "storage: fleet.sqlite has schema version {}, newer than this daemon's {SCHEMA_VERSION}",
            SCHEMA_VERSION + 1
        )
    );
    let after = raw(&path);
    assert_eq!(user_version(&after), SCHEMA_VERSION + 1);
    let objects: i64 = after
        .query_row("SELECT count(*) AS n FROM sqlite_master", [], |row| {
            row.get(0)
        })
        .expect("count");
    assert_eq!(objects, 0);
}

// it: throws a storage error on a corrupt file
#[test]
fn throws_a_storage_error_on_a_corrupt_file() {
    let dir = temp_dir();
    let path = db_path(&dir);
    fs::write(&path, vec![7u8; 8192]).expect("write corrupt file");
    let message = err_text(Storage::open(&path));
    assert!(message.starts_with("storage: open: "), "{message}");
}

// it: closes every open run as crashed when a new run begins
#[test]
fn closes_every_open_run_as_crashed_when_a_new_run_begins() {
    let dir = temp_dir();
    let storage = open(&db_path(&dir));
    let (a, _) = storage.begin_run(10).expect("run a");
    let (b, previous) = storage.begin_run(11).expect("run b");
    let previous = previous.expect("previous run");
    assert_eq!(previous.id, a.id);
    assert!(!previous.clean);
    assert_eq!(previous.reason, Some(RunEnd::Crashed));
    assert!(previous.ended_at.is_some());
    storage.end_run(b.id, RunEnd::Clean).expect("end run");
    let (_, previous) = storage.begin_run(12).expect("run c");
    let previous = previous.expect("previous run");
    assert_eq!(previous.id, b.id);
    assert!(previous.clean);
    assert_eq!(previous.reason, Some(RunEnd::Clean));
    let first = storage.run(a.id).expect("run").expect("row");
    assert_eq!(first.reason, Some(RunEnd::Crashed));
    storage.close().expect("close");
}

// it: turns any failure after close into a storage error
#[test]
fn turns_any_failure_after_close_into_a_storage_error() {
    let dir = temp_dir();
    let storage = open(&db_path(&dir));
    let (run, _) = storage.begin_run(1).expect("begin run");
    storage.close().expect("close");
    let message = err_text(storage.run(run.id));
    assert!(message.starts_with("storage: read run: "), "{message}");
}

// it: upgrades a v21 database with threads and wakes in place: rows, parents and indexes kept, done and asked accepted, foreign keys intact
#[test]
fn upgrades_a_v21_database_with_threads_and_wakes_in_place() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let v21 = raw(&path);
    for migration in &MIGRATIONS[..21] {
        v21.execute_batch(migration).expect("migration");
    }
    v21.execute_batch(
        "INSERT INTO threads (id, project, slug, dir, task, state, created_by, created_at, updated_at) VALUES ('p', 'p1', 'lead', '/d', 't', 'working', 'owner', '2026-10-23T00:00:00.000Z', '2026-10-23T00:00:00.000Z');
        UPDATE threads SET kind = 'discussion' WHERE id = 'p';
        INSERT INTO threads (id, project, slug, dir, task, state, created_by, created_at, updated_at, parent, resolution, resolved_at) VALUES ('c', 'p1', 'child', '/d', 't', 'resolved', 'p', '2026-10-23T00:00:01.000Z', '2026-10-23T00:00:01.000Z', 'p', 'owner', '2026-10-23T00:00:03.000Z');
        INSERT INTO wakes (key, thread, rule, event, created_at, cause) VALUES ('k1', 'p', 'worker', 'c: PR #7', '2026-10-23T00:00:02.000Z', NULL);
        PRAGMA user_version = 21;",
    )
    .expect("seed v21");
    drop(v21);
    let storage = open(&path);
    assert_eq!(
        storage.settings().expect("settings").schema_version,
        SCHEMA_VERSION
    );
    let child = storage.thread("c").expect("thread").expect("row");
    assert_eq!(child.parent.as_deref(), Some("p"));
    assert_eq!(child.resolution, Some(ThreadResolution::Owner));
    assert_eq!(child.done_at, None);
    assert_eq!(
        storage.wake("k1").expect("wake").expect("row").rule,
        WakeRuleName::Worker
    );
    storage
        .record_wakes("p", &[wake("k2", WakeRuleName::Asked, "ask")])
        .expect("record wakes");
    assert!(
        storage
            .mark_thread_done("p", "2026-10-23T00:00:04.000Z")
            .expect("mark done")
    );
    storage.close().expect("close");
    let db = raw(&path);
    db.execute_batch("UPDATE threads SET state = 'resolved', resolution = 'done' WHERE id = 'p'")
        .expect("resolve with done");
    let mut statement = db
        .prepare("SELECT name FROM sqlite_master WHERE type = 'index' AND name IN ('threads_state', 'wakes_pending', 'wakes_rule', 'reviews_state') ORDER BY name")
        .expect("prepare");
    let names: Vec<String> = statement
        .query_map([], |row| row.get(0))
        .expect("query")
        .map(|name| name.expect("name"))
        .collect();
    assert_eq!(
        names,
        vec![
            "reviews_state",
            "threads_state",
            "wakes_pending",
            "wakes_rule"
        ]
    );
    assert!(column_names(&db, "asks").contains(&"typed_at".to_string()));
    assert_eq!(violations(&db), 0);
}

// it: keeps every wake, its cause and both indexes, accepts worker wakes, and lists the children of open parents
#[test]
fn keeps_every_wake_its_cause_and_both_indexes_accepts_worker_wakes_and_lists_the_children_of_open_parents()
 {
    let dir = temp_dir();
    let path = db_path(&dir);
    let v20 = raw(&path);
    for migration in &MIGRATIONS[..20] {
        v20.execute_batch(migration).expect("migration");
    }
    v20.execute_batch(
        "INSERT INTO threads (id, project, slug, dir, task, state, created_by, created_at, updated_at) VALUES ('p', 'p1', 'lead', '/d', 't', 'working', 'owner', '2026-10-23T00:00:00.000Z', '2026-10-23T00:00:00.000Z');
        INSERT INTO threads (id, project, slug, dir, task, state, created_by, created_at, updated_at, parent) VALUES ('c', 'p1', 'child', '/d', 't', 'working', 'p', '2026-10-23T00:00:01.000Z', '2026-10-23T00:00:01.000Z', 'p');
        INSERT INTO wakes (key, thread, rule, event, created_at, cause) VALUES ('k1', 'c', 'checks-failed', 'lint', '2026-10-23T00:00:02.000Z', 'lint');
        PRAGMA user_version = 20;",
    )
    .expect("seed v20");
    drop(v20);
    let storage = open(&path);
    let kept = storage.wake("k1").expect("wake").expect("row");
    assert_eq!(kept.rule, WakeRuleName::ChecksFailed);
    assert_eq!(kept.cause.as_deref(), Some("lint"));
    storage
        .record_wakes("p", &[wake("k2", WakeRuleName::Worker, "c: PR #7")])
        .expect("record wakes");
    let rules: Vec<WakeRuleName> = storage
        .pending_wakes("p")
        .expect("pending")
        .iter()
        .map(|wake| wake.rule)
        .collect();
    assert_eq!(rules, vec![WakeRuleName::Worker]);
    assert_eq!(
        thread_ids(&storage.child_threads().expect("children")),
        vec!["c"]
    );
    assert_eq!(
        storage.thread("c").expect("thread").expect("row").reported,
        None
    );
    storage
        .set_thread_reported("c", "working||||")
        .expect("reported");
    assert_eq!(
        storage
            .thread("c")
            .expect("thread")
            .expect("row")
            .reported
            .as_deref(),
        Some("working||||")
    );
    storage
        .set_thread_state(
            "p",
            ThreadState::Failed,
            &ThreadFields {
                error: some("x"),
                ..no_fields()
            },
        )
        .expect("fail parent");
    assert!(storage.child_threads().expect("children").is_empty());
    storage.close().expect("close");
    let db = raw(&path);
    let mut statement = db
        .prepare("SELECT name FROM sqlite_master WHERE type = 'index' AND tbl_name = 'wakes' AND name LIKE 'wakes_%' ORDER BY name")
        .expect("prepare");
    let names: Vec<String> = statement
        .query_map([], |row| row.get(0))
        .expect("query")
        .map(|name| name.expect("name"))
        .collect();
    assert_eq!(names, vec!["wakes_pending", "wakes_rule", "wakes_started"]);
}

// it: upgrades a slice-1 database in place and keeps its runs
#[test]
fn upgrades_a_slice_1_database_in_place_and_keeps_its_runs() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let v1 = raw(&path);
    v1.execute_batch(
        "CREATE TABLE daemon_runs (id INTEGER PRIMARY KEY AUTOINCREMENT, pid INTEGER NOT NULL, started_at TEXT NOT NULL, ended_at TEXT, clean INTEGER NOT NULL DEFAULT 0, reason TEXT)",
    )
    .expect("create");
    v1.execute_batch(
        "INSERT INTO daemon_runs (pid, started_at, ended_at, clean, reason) VALUES (7, '2026-10-16T00:00:00.000Z', '2026-10-16T01:00:00.000Z', 1, 'clean')",
    )
    .expect("insert");
    v1.execute_batch("PRAGMA user_version = 1")
        .expect("version");
    drop(v1);
    let storage = open(&path);
    assert_eq!(
        storage.settings().expect("settings").schema_version,
        SCHEMA_VERSION
    );
    let run = storage.run(1).expect("run").expect("row");
    assert_eq!(run.pid, 7);
    assert!(run.clean);
    assert!(!storage.paused().expect("paused"));
    assert!(storage.open_sessions().expect("open sessions").is_empty());
    storage.close().expect("close");
}

// it: upgrades a slice-2 database in place and keeps its sessions and paused flag
#[test]
fn upgrades_a_slice_2_database_in_place_and_keeps_its_sessions_and_paused_flag() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let v2 = raw(&path);
    v2.execute_batch(
        "CREATE TABLE daemon_runs (id INTEGER PRIMARY KEY AUTOINCREMENT, pid INTEGER NOT NULL, started_at TEXT NOT NULL, ended_at TEXT, clean INTEGER NOT NULL DEFAULT 0, reason TEXT);
        CREATE TABLE sessions (id TEXT PRIMARY KEY, run_id INTEGER NOT NULL REFERENCES daemon_runs(id), kind TEXT NOT NULL CHECK (kind = 'one-shot'), harness TEXT NOT NULL, pid INTEGER, pid_started_at_ms REAL, started_at TEXT NOT NULL, ended_at TEXT, outcome TEXT, exit_code INTEGER, input_tokens INTEGER, cached_input_tokens INTEGER, output_tokens INTEGER);
        CREATE TABLE fleet_state (id INTEGER PRIMARY KEY CHECK (id = 1), paused INTEGER NOT NULL DEFAULT 0, changed_at TEXT NOT NULL);
        INSERT INTO fleet_state VALUES (1, 1, '2026-10-16T00:00:00.000Z');
        INSERT INTO daemon_runs (pid, started_at) VALUES (7, '2026-10-16T00:00:00.000Z');
        INSERT INTO sessions VALUES ('old', 1, 'one-shot', 'codex', 42, 1.5, '2026-10-16T00:00:01.000Z', '2026-10-16T00:00:02.000Z', 'ok', 0, 15, 7, 2);
        INSERT INTO sessions (id, run_id, kind, harness, started_at) VALUES ('open', 1, 'one-shot', 'pi', '2026-10-16T00:00:03.000Z');
        PRAGMA user_version = 2;",
    )
    .expect("seed v2");
    drop(v2);
    let storage = open(&path);
    assert_eq!(
        storage.settings().expect("settings").schema_version,
        SCHEMA_VERSION
    );
    assert!(storage.paused().expect("paused"));
    let old = storage.session("old").expect("session").expect("row");
    assert_eq!(old.kind, SessionKind::OneShot);
    assert_eq!(old.harness, "codex");
    assert_eq!(old.agent_name, None);
    assert_eq!(old.pane_id, None);
    assert_eq!(old.pid, Some(42));
    assert_eq!(old.pid_started_at_ms, Some(1.5));
    assert_eq!(old.outcome, Some(SessionOutcome::Ok));
    assert_eq!(old.tokens, Some(tokens(15, 7, 2)));
    let open_ids = ids_of(&storage.open_sessions().expect("open sessions"), |s| &s.id);
    assert_eq!(open_ids, vec!["open"]);
    let (run, _) = storage.begin_run(8).expect("begin run");
    storage
        .begin_session(
            "pane",
            run.id,
            "claude",
            Some(&pane("fleet-a", "/tmp", None)),
            None,
            None,
            None,
        )
        .expect("begin session");
    storage
        .set_session_pane("pane", "w1", "w1:p1", "herdr")
        .expect("pane");
    assert_eq!(storage.session_args("pane").expect("args"), None);
    storage
        .set_session_args("pane", &["--effort".into(), "medium".into()])
        .expect("set args");
    assert_eq!(
        storage.session_args("pane").expect("args"),
        Some(vec!["--effort".to_string(), "medium".to_string()])
    );
    assert_eq!(storage.session_args("none").expect("args"), None);
    let session = storage.session("pane").expect("session").expect("row");
    assert_eq!(session.kind, SessionKind::Pane);
    assert_eq!(session.harness, "claude");
    assert_eq!(session.agent_name.as_deref(), Some("fleet-a"));
    assert_eq!(session.cwd.as_deref(), Some("/tmp"));
    assert_eq!(session.workspace_id.as_deref(), Some("w1"));
    assert_eq!(session.pane_id.as_deref(), Some("w1:p1"));
    assert_eq!(session.runtime.as_deref(), Some("herdr"));
    storage
        .end_session(
            "pane",
            &SessionEnd {
                outcome: SessionOutcome::Gone,
                exit_code: None,
                tokens: None,
            },
        )
        .expect("end session");
    assert_eq!(
        storage
            .session("pane")
            .expect("session")
            .expect("row")
            .outcome,
        Some(SessionOutcome::Gone)
    );
    storage.close().expect("close");
    let db = raw(&path);
    let message = exec_err(
        &db,
        "INSERT INTO sessions (id, run_id, kind, harness, started_at) VALUES ('x', 1, 'thread', 'pi', 'now')",
    );
    assert!(message.contains("CHECK constraint"), "{message}");
}

// it: records a session from start to end with its tokens
#[test]
fn records_a_session_from_start_to_end_with_its_tokens() {
    let dir = temp_dir();
    let storage = open(&db_path(&dir));
    let (run, _) = storage.begin_run(1).expect("begin run");
    storage
        .begin_session("a", run.id, "claude", None, None, None, None)
        .expect("a");
    storage
        .begin_session("b", run.id, "pi", None, None, None, None)
        .expect("b");
    assert_eq!(
        ids_of(&storage.open_sessions().expect("open"), |s| &s.id),
        vec!["a", "b"]
    );
    storage
        .set_session_process("a", 4242, Some(1792146761953.25))
        .expect("process");
    let a = storage.session("a").expect("session").expect("row");
    assert_eq!(a.kind, SessionKind::OneShot);
    assert_eq!(a.harness, "claude");
    assert_eq!(a.pid, Some(4242));
    assert_eq!(a.pid_started_at_ms, Some(1792146761953.25));
    assert_eq!(a.ended_at, None);
    assert_eq!(a.outcome, None);
    assert_eq!(a.tokens, None);
    storage
        .end_session(
            "a",
            &SessionEnd {
                outcome: SessionOutcome::Ok,
                exit_code: Some(0),
                tokens: Some(tokens(15, 7, 2)),
            },
        )
        .expect("end a");
    storage
        .end_session(
            "b",
            &SessionEnd {
                outcome: SessionOutcome::SpawnFailed,
                exit_code: None,
                tokens: None,
            },
        )
        .expect("end b");
    let a = storage.session("a").expect("session").expect("row");
    assert_eq!(a.outcome, Some(SessionOutcome::Ok));
    assert_eq!(a.exit_code, Some(0));
    assert!(a.ended_at.is_some());
    assert_eq!(a.tokens, Some(tokens(15, 7, 2)));
    let b = storage.session("b").expect("session").expect("row");
    assert_eq!(b.outcome, Some(SessionOutcome::SpawnFailed));
    assert_eq!(b.tokens, None);
    assert!(storage.open_sessions().expect("open").is_empty());
    assert_eq!(storage.session("missing").expect("session"), None);
    storage.close().expect("close");
}

// it: persists the paused flag
#[test]
fn persists_the_paused_flag() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let storage = open(&path);
    storage.set_paused(true).expect("pause");
    storage.close().expect("close");
    let reopened = open(&path);
    assert!(reopened.paused().expect("paused"));
    reopened.set_paused(false).expect("resume");
    assert!(!reopened.paused().expect("paused"));
    reopened.close().expect("close");
}

// describe: asks, questions and session attribution

const V3: &str = "CREATE TABLE daemon_runs (id INTEGER PRIMARY KEY AUTOINCREMENT, pid INTEGER NOT NULL, started_at TEXT NOT NULL, ended_at TEXT, clean INTEGER NOT NULL DEFAULT 0, reason TEXT);
    CREATE TABLE fleet_state (id INTEGER PRIMARY KEY CHECK (id = 1), paused INTEGER NOT NULL DEFAULT 0, changed_at TEXT NOT NULL);
    INSERT INTO fleet_state VALUES (1, 0, '2026-10-16T00:00:00.000Z');
    CREATE TABLE sessions (id TEXT PRIMARY KEY, run_id INTEGER NOT NULL REFERENCES daemon_runs(id), kind TEXT NOT NULL CHECK (kind IN ('one-shot', 'pane')), harness TEXT NOT NULL, agent_name TEXT, cwd TEXT, workspace_id TEXT, pane_id TEXT, pid INTEGER, pid_started_at_ms REAL, started_at TEXT NOT NULL, ended_at TEXT, outcome TEXT, exit_code INTEGER, input_tokens INTEGER, cached_input_tokens INTEGER, output_tokens INTEGER);
    INSERT INTO daemon_runs (pid, started_at) VALUES (7, '2026-10-16T00:00:00.000Z');
    INSERT INTO sessions (id, run_id, kind, harness, agent_name, cwd, started_at) VALUES ('v3', 1, 'pane', 'claude', 'fleet-a', '/tmp', '2026-10-16T00:00:01.000Z');";

fn ask(id: &str) -> NewAsk {
    NewAsk {
        id: id.to_string(),
        from: "alpha".to_string(),
        to: "beta".to_string(),
        chain: "c1".to_string(),
        stack: strings(&["alpha", "beta"]),
        request: "what is 6 x 7?".to_string(),
        session_id: "s1".to_string(),
        created_at: "2026-10-16T00:00:00.000Z".to_string(),
        deadline_at: "2026-10-16T00:30:00.000Z".to_string(),
    }
}

fn question(id: &str) -> NewQuestion {
    NewQuestion {
        id: id.to_string(),
        from: QuestionFrom::Agent("alpha".to_string()),
        project: some("p1"),
        chain: "c1".to_string(),
        digest: "d1".to_string(),
        session_id: some("s1"),
        text: "Ship it?".to_string(),
        options: vec![QuestionOption {
            key: "y".to_string(),
            label: "Yes".to_string(),
        }],
        created_at: "2026-10-16T00:00:00.000Z".to_string(),
    }
}

/// `opened()` of the asks describe: sessions `s1` (alpha) and `s2` (beta).
fn opened_asks() -> (tempfile::TempDir, Storage) {
    let dir = temp_dir();
    let storage = open(&db_path(&dir));
    let (run, _) = storage.begin_run(1).expect("begin run");
    storage
        .begin_session("s1", run.id, "claude", None, Some("alpha"), None, None)
        .expect("s1");
    storage
        .begin_session("s2", run.id, "claude", None, Some("beta"), None, None)
        .expect("s2");
    (dir, storage)
}

// it: upgrades a v3 database in place; old rows read as no agent
#[test]
fn upgrades_a_v3_database_in_place_old_rows_read_as_no_agent() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let v3 = raw(&path);
    v3.execute_batch(V3).expect("seed v3");
    v3.execute_batch("PRAGMA user_version = 3")
        .expect("version");
    drop(v3);
    let storage = open(&path);
    assert_eq!(
        storage.settings().expect("settings").schema_version,
        SCHEMA_VERSION
    );
    let session = storage.session("v3").expect("session").expect("row");
    assert_eq!(session.kind, SessionKind::Pane);
    assert_eq!(session.agent_name.as_deref(), Some("fleet-a"));
    assert_eq!(session.agent, None);
    assert_eq!(session.chain, None);
    assert!(session.stack.is_empty());
    storage.close().expect("close");
    let db = raw(&path);
    let sessions = column_names(&db, "sessions");
    for name in ["agent", "chain", "stack"] {
        assert!(sessions.contains(&name.to_string()), "sessions.{name}");
    }
    let asks = column_names(&db, "asks");
    for name in ["id", "to_agent", "deadline_at", "answer"] {
        assert!(asks.contains(&name.to_string()), "asks.{name}");
    }
    let questions = column_names(&db, "questions");
    for name in ["id", "digest", "answer_key", "answer_text"] {
        assert!(questions.contains(&name.to_string()), "questions.{name}");
    }
}

// it: records a new session's agent, chain and stack
#[test]
fn records_a_new_sessions_agent_chain_and_stack() {
    let (_dir, storage) = opened_asks();
    let s1 = storage.session("s1").expect("session").expect("row");
    assert_eq!(s1.agent.as_deref(), Some("alpha"));
    assert_eq!(s1.chain.as_deref(), Some("s1"));
    assert_eq!(s1.stack, vec!["alpha"]);
    let (run, _) = storage.begin_run(2).expect("begin run");
    storage
        .begin_session("s3", run.id, "pi", None, None, None, None)
        .expect("s3");
    let s3 = storage.session("s3").expect("session").expect("row");
    assert_eq!(s3.agent, None);
    assert_eq!(s3.chain.as_deref(), Some("s3"));
    assert!(s3.stack.is_empty());
    storage
        .begin_session(
            "s4",
            run.id,
            "claude",
            None,
            Some("beta"),
            Some("c1"),
            Some(&strings(&["alpha", "beta"])),
        )
        .expect("s4");
    let s4 = storage.session("s4").expect("session").expect("row");
    assert_eq!(s4.agent.as_deref(), Some("beta"));
    assert_eq!(s4.chain.as_deref(), Some("c1"));
    assert_eq!(s4.stack, vec!["alpha", "beta"]);
    storage.close().expect("close");
}

// it: records an ask once and keeps the first answer
#[test]
fn records_an_ask_once_and_keeps_the_first_answer() {
    let (_dir, storage) = opened_asks();
    let (first, created) = storage.record_ask(&ask("a1")).expect("record");
    assert!(created);
    assert_eq!(first.id, "a1");
    assert_eq!(first.status, AskStatus::Open);
    assert_eq!(first.answer, None);
    assert_eq!(first.answered_at, None);
    let changed = NewAsk {
        request: "changed".to_string(),
        ..ask("a1")
    };
    let (again, created) = storage.record_ask(&changed).expect("record");
    assert!(!created);
    assert_eq!(again.request, "what is 6 x 7?");
    assert!(
        storage
            .answer_ask("a1", "42", "s2", "2026-10-16T00:01:00.000Z")
            .expect("answer")
    );
    assert!(
        !storage
            .answer_ask("a1", "41", "s2", "2026-10-16T00:02:00.000Z")
            .expect("answer")
    );
    let stored = storage.ask("a1").expect("ask").expect("row");
    assert_eq!(stored.status, AskStatus::Answered);
    assert_eq!(stored.answer.as_deref(), Some("42"));
    assert_eq!(
        stored.answered_at.as_deref(),
        Some("2026-10-16T00:01:00.000Z")
    );
    assert_eq!(storage.ask("missing").expect("ask"), None);
    storage.close().expect("close");
}

// it: expires open asks past their deadline and still stores a late answer
#[test]
fn expires_open_asks_past_their_deadline_and_still_stores_a_late_answer() {
    let (_dir, storage) = opened_asks();
    storage.record_ask(&ask("a1")).expect("a1");
    storage
        .record_ask(&NewAsk {
            deadline_at: "2026-10-16T02:00:00.000Z".to_string(),
            ..ask("a2")
        })
        .expect("a2");
    storage
        .expire_asks("2026-10-16T00:30:00.000Z")
        .expect("expire");
    assert_eq!(
        storage.ask("a1").expect("ask").expect("row").status,
        AskStatus::Expired
    );
    assert_eq!(
        storage.ask("a2").expect("ask").expect("row").status,
        AskStatus::Open
    );
    assert!(
        storage
            .answer_ask("a1", "late", "s2", "2026-10-16T00:31:00.000Z")
            .expect("answer")
    );
    let late = storage.ask("a1").expect("ask").expect("row");
    assert_eq!(late.status, AskStatus::Expired);
    assert_eq!(late.answer.as_deref(), Some("late"));
    storage.close().expect("close");
}

// it: lists open asks by agent and asks from an agent, newest first
#[test]
fn lists_open_asks_by_agent_and_asks_from_an_agent_newest_first() {
    let (_dir, storage) = opened_asks();
    storage.record_ask(&ask("a1")).expect("a1");
    storage
        .record_ask(&NewAsk {
            created_at: "2026-10-16T00:00:01.000Z".to_string(),
            to: "gamma".to_string(),
            ..ask("a2")
        })
        .expect("a2");
    storage
        .record_ask(&NewAsk {
            created_at: "2026-10-16T00:00:02.000Z".to_string(),
            from: "delta".to_string(),
            to: "gamma".to_string(),
            ..ask("a3")
        })
        .expect("a3");
    storage
        .answer_ask("a1", "42", "s2", "2026-10-16T00:01:00.000Z")
        .expect("answer");
    assert_eq!(
        ask_ids(&storage.open_asks(None, 100).expect("open")),
        vec!["a3", "a2"]
    );
    assert_eq!(
        ask_ids(
            &storage
                .open_asks(Some(&strings(&["alpha"])), 100)
                .expect("open")
        ),
        vec!["a2"]
    );
    assert_eq!(
        ask_ids(
            &storage
                .open_asks(Some(&strings(&["gamma"])), 1)
                .expect("open")
        ),
        vec!["a3"]
    );
    assert!(storage.open_asks(Some(&[]), 100).expect("open").is_empty());
    assert_eq!(
        ask_ids(&storage.asks_from("alpha", 100).expect("from")),
        vec!["a2", "a1"]
    );
    storage
        .record_ask(&NewAsk {
            created_at: "2026-10-15T23:59:59.000Z".to_string(),
            deadline_at: "2026-10-16T00:10:00.000Z".to_string(),
            ..ask("a4")
        })
        .expect("a4");
    assert_eq!(
        ask_ids(
            &storage
                .deliverable_asks("2026-10-16T00:00:00.000Z")
                .expect("deliverable")
        ),
        vec!["a4", "a2", "a3"]
    );
    assert_eq!(
        ask_ids(
            &storage
                .deliverable_asks("2026-10-16T00:10:00.000Z")
                .expect("deliverable")
        ),
        vec!["a2", "a3"]
    );
    storage.close().expect("close");
}

// it: dedupes questions on agent, chain and digest, and answers only open ones
#[test]
fn dedupes_questions_on_agent_chain_and_digest_and_answers_only_open_ones() {
    let (_dir, storage) = opened_asks();
    let (first, created) = storage.record_question(&question("q1")).expect("q1");
    assert!(created);
    assert_eq!(first.id, "q1");
    assert_eq!(first.from, QuestionFrom::Agent("alpha".to_string()));
    assert_eq!(first.project.as_deref(), Some("p1"));
    assert_eq!(first.status, QuestionStatus::Open);
    assert_eq!(first.answer, None);
    assert_eq!(
        first.options,
        vec![QuestionOption {
            key: "y".to_string(),
            label: "Yes".to_string()
        }]
    );
    let (dup, created) = storage.record_question(&question("q2")).expect("q2");
    assert!(!created);
    assert_eq!(dup.id, "q1");
    let (_, created) = storage
        .record_question(&NewQuestion {
            chain: "c2".to_string(),
            ..question("q3")
        })
        .expect("q3");
    assert!(created);
    assert!(
        storage
            .answer_question(
                "q1",
                &QuestionAnswer {
                    key: some("y"),
                    text: None,
                    at: "2026-10-16T00:05:00.000Z".to_string(),
                },
            )
            .expect("answer")
    );
    let answered = storage.question("q1").expect("question").expect("row");
    assert_eq!(answered.status, QuestionStatus::Answered);
    assert_eq!(
        answered.answer,
        Some(QuestionAnswer {
            key: some("y"),
            text: None,
            at: "2026-10-16T00:05:00.000Z".to_string(),
        })
    );
    // `not.toHaveProperty("text")`: the serialized answer has no `text` key.
    let serialized = serde_json::to_value(&answered.answer).expect("serialize");
    assert_eq!(
        serialized,
        json!({ "key": "y", "at": "2026-10-16T00:05:00.000Z" })
    );
    assert!(
        !storage
            .answer_question(
                "q1",
                &QuestionAnswer {
                    key: None,
                    text: some("no"),
                    at: "2026-10-16T00:06:00.000Z".to_string(),
                },
            )
            .expect("answer")
    );
    assert_eq!(
        question_ids(&storage.open_questions(None, 100).expect("open")),
        vec!["q3"]
    );
    assert!(
        storage
            .open_questions(Some("p2"), 100)
            .expect("open")
            .is_empty()
    );
    assert_eq!(
        question_ids(&storage.questions_from("alpha", 100).expect("from")),
        vec!["q3", "q1"]
    );
    assert_eq!(storage.question("missing").expect("question"), None);
    storage.close().expect("close");
}

// describe: proposals and memory

fn new_proposal(id: &str) -> NewProposal {
    NewProposal {
        id: id.to_string(),
        agent: "alpha".to_string(),
        project: some("p1"),
        chain: "c1".to_string(),
        digest: "d1".to_string(),
        session_id: "s1".to_string(),
        tool: "fake.note".to_string(),
        args: json!({ "body": "hi", "n": [1, 2] }),
        summary: "Post a note".to_string(),
        preconditions: vec![Precondition::PrOpen {
            repo: "o/r".to_string(),
            number: 4,
        }],
        status: ProposalStatus::Pending,
        created_at: "2026-10-16T00:00:00.000Z".to_string(),
        expires_at: "2026-10-17T00:00:00.000Z".to_string(),
        decision: None,
    }
}

/// `opened()` of the proposals describe: session `s1` (alpha).
fn opened_proposals(path: &Path) -> Storage {
    let storage = open(path);
    let (run, _) = storage.begin_run(1).expect("begin run");
    storage
        .begin_session("s1", run.id, "claude", None, Some("alpha"), None, None)
        .expect("s1");
    storage
}

const V4: &str = "CREATE TABLE daemon_runs (id INTEGER PRIMARY KEY AUTOINCREMENT, pid INTEGER NOT NULL, started_at TEXT NOT NULL, ended_at TEXT, clean INTEGER NOT NULL DEFAULT 0, reason TEXT);
    CREATE TABLE fleet_state (id INTEGER PRIMARY KEY CHECK (id = 1), paused INTEGER NOT NULL DEFAULT 0, changed_at TEXT NOT NULL);
    INSERT INTO fleet_state VALUES (1, 0, '2026-10-16T00:00:00.000Z');
    CREATE TABLE sessions (id TEXT PRIMARY KEY, run_id INTEGER NOT NULL REFERENCES daemon_runs(id), kind TEXT NOT NULL CHECK (kind IN ('one-shot', 'pane')), harness TEXT NOT NULL, agent_name TEXT, cwd TEXT, workspace_id TEXT, pane_id TEXT, pid INTEGER, pid_started_at_ms REAL, started_at TEXT NOT NULL, ended_at TEXT, outcome TEXT, exit_code INTEGER, input_tokens INTEGER, cached_input_tokens INTEGER, output_tokens INTEGER, agent TEXT, chain TEXT, stack TEXT);
    CREATE TABLE asks (id TEXT PRIMARY KEY, from_agent TEXT NOT NULL, to_agent TEXT NOT NULL, chain TEXT NOT NULL, stack TEXT NOT NULL, request TEXT NOT NULL, session_id TEXT NOT NULL REFERENCES sessions(id), status TEXT NOT NULL CHECK (status IN ('open', 'answered', 'expired')), created_at TEXT NOT NULL, deadline_at TEXT NOT NULL, answer TEXT, answered_at TEXT, answer_session_id TEXT REFERENCES sessions(id));
    CREATE INDEX asks_from ON asks (from_agent, created_at);
    CREATE INDEX asks_status ON asks (status, created_at);
    CREATE TABLE questions (id TEXT PRIMARY KEY, from_agent TEXT NOT NULL, project TEXT, chain TEXT NOT NULL, digest TEXT NOT NULL, session_id TEXT NOT NULL REFERENCES sessions(id), text TEXT NOT NULL, options TEXT NOT NULL, status TEXT NOT NULL CHECK (status IN ('open', 'answered', 'withdrawn')), created_at TEXT NOT NULL, answer_key TEXT, answer_text TEXT, answered_at TEXT, UNIQUE (from_agent, chain, digest));
    CREATE INDEX questions_from ON questions (from_agent, created_at);
    CREATE INDEX questions_status ON questions (status, created_at);
    INSERT INTO daemon_runs (pid, started_at) VALUES (7, '2026-10-16T00:00:00.000Z');
    INSERT INTO sessions (id, run_id, kind, harness, started_at, agent, chain, stack) VALUES ('s1', 1, 'one-shot', 'claude', '2026-10-16T00:00:01.000Z', 'alpha', 's1', '[\"alpha\"]');
    INSERT INTO questions (id, from_agent, chain, digest, session_id, text, options, status, created_at) VALUES ('q1', 'alpha', 's1', 'd1', 's1', 'Ship it?', '[]', 'open', '2026-10-16T00:00:02.000Z');";

// it: upgrades a v4 database in place and keeps its rows
#[test]
fn upgrades_a_v4_database_in_place_and_keeps_its_rows() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let v4 = raw(&path);
    v4.execute_batch(V4).expect("seed v4");
    v4.execute_batch("PRAGMA user_version = 4")
        .expect("version");
    drop(v4);
    let storage = open(&path);
    assert_eq!(
        storage.settings().expect("settings").schema_version,
        SCHEMA_VERSION
    );
    assert_eq!(
        storage
            .session("s1")
            .expect("session")
            .expect("row")
            .agent
            .as_deref(),
        Some("alpha")
    );
    assert_eq!(
        storage.question("q1").expect("question").expect("row").text,
        "Ship it?"
    );
    assert!(
        storage
            .record_proposal(&new_proposal("p1"))
            .expect("record")
            .1
    );
    storage.close().expect("close");
    let after = raw(&path);
    let proposals = column_names(&after, "proposals");
    for name in [
        "digest",
        "expires_at",
        "decided_via",
        "reject_reason",
        "settled_at",
        "attempts",
        "external_ref",
    ] {
        assert!(proposals.contains(&name.to_string()), "proposals.{name}");
    }
    assert_eq!(
        column_names(&after, "memory"),
        vec!["id", "scope", "owner", "text", "created_at"]
    );
    let message = exec_err(
        &after,
        "UPDATE proposals SET status = 'later' WHERE id = 'p1'",
    );
    assert!(message.contains("CHECK"), "{message}");
}

// it: records a proposal once per agent, chain and digest, with its fields
#[test]
fn records_a_proposal_once_per_agent_chain_and_digest_with_its_fields() {
    let dir = temp_dir();
    let storage = opened_proposals(&db_path(&dir));
    let (first, created) = storage.record_proposal(&new_proposal("p1")).expect("p1");
    assert!(created);
    assert_eq!(
        first,
        ProposalRecord {
            id: "p1".to_string(),
            agent: "alpha".to_string(),
            project: some("p1"),
            tool: "fake.note".to_string(),
            args: json!({ "body": "hi", "n": [1, 2] }),
            summary: "Post a note".to_string(),
            preconditions: vec![Precondition::PrOpen {
                repo: "o/r".to_string(),
                number: 4
            }],
            status: ProposalStatus::Pending,
            created_at: "2026-10-16T00:00:00.000Z".to_string(),
            expires_at: "2026-10-17T00:00:00.000Z".to_string(),
            decision: None,
            attempts: 0,
            external_ref: None,
            settled_at: None,
            failure: None,
            decider_at: None,
            settled_via: None,
        }
    );
    let (dup, created) = storage.record_proposal(&new_proposal("p2")).expect("p2");
    assert!(!created);
    assert_eq!(dup.id, "p1");
    let (_, created) = storage
        .record_proposal(&NewProposal {
            chain: "c2".to_string(),
            ..new_proposal("p3")
        })
        .expect("p3");
    assert!(created);
    let (acted, _) = storage
        .record_proposal(&NewProposal {
            digest: "d4".to_string(),
            status: ProposalStatus::Approved,
            decision: Some(decision("2026-10-16T00:00:00.000Z", "act")),
            ..new_proposal("p4")
        })
        .expect("p4");
    assert_eq!(acted.status, ProposalStatus::Approved);
    assert_eq!(
        acted.decision,
        Some(decision("2026-10-16T00:00:00.000Z", "act"))
    );
    assert_eq!(storage.proposal("missing").expect("proposal"), None);
    storage.close().expect("close");
}

// it: decides only pending proposals, once, and expires them on time
#[test]
fn decides_only_pending_proposals_once_and_expires_them_on_time() {
    let dir = temp_dir();
    let storage = opened_proposals(&db_path(&dir));
    storage.record_proposal(&new_proposal("p1")).expect("p1");
    storage
        .record_proposal(&NewProposal {
            digest: "d2".to_string(),
            ..new_proposal("p2")
        })
        .expect("p2");
    let at = "2026-10-16T01:00:00.000Z";
    assert!(
        storage
            .decide_proposal("p1", ProposalStatus::Approved, &decision(at, "cli"))
            .expect("decide")
    );
    assert!(
        !storage
            .decide_proposal(
                "p1",
                ProposalStatus::Rejected,
                &ProposalDecision {
                    reason: Some(RejectReason::Wrong),
                    ..decision(at, "cli")
                },
            )
            .expect("decide")
    );
    let p1 = storage.proposal("p1").expect("proposal").expect("row");
    assert_eq!(p1.status, ProposalStatus::Approved);
    assert_eq!(p1.decision, Some(decision(at, "cli")));
    // `not.toHaveProperty("reason")`
    assert_eq!(
        serde_json::to_value(&p1.decision).expect("serialize"),
        json!({ "at": at, "via": "cli" })
    );
    assert!(
        storage
            .decide_proposal(
                "p2",
                ProposalStatus::Rejected,
                &ProposalDecision {
                    reason: Some(RejectReason::Style),
                    note: some("tone"),
                    ..decision(at, "cli")
                },
            )
            .expect("decide")
    );
    assert_eq!(
        storage
            .proposal("p2")
            .expect("proposal")
            .expect("row")
            .decision,
        Some(ProposalDecision {
            at: at.to_string(),
            via: "cli".to_string(),
            reason: Some(RejectReason::Style),
            note: some("tone"),
        })
    );
    storage
        .record_proposal(&NewProposal {
            digest: "d3".to_string(),
            ..new_proposal("p3")
        })
        .expect("p3");
    storage
        .expire_proposals("2026-10-16T23:59:59.999Z")
        .expect("expire");
    assert_eq!(
        storage
            .proposal("p3")
            .expect("proposal")
            .expect("row")
            .status,
        ProposalStatus::Pending
    );
    storage
        .expire_proposals("2026-10-17T00:00:00.000Z")
        .expect("expire");
    assert_eq!(
        storage
            .proposal("p3")
            .expect("proposal")
            .expect("row")
            .status,
        ProposalStatus::Expired
    );
    assert_eq!(
        storage
            .proposal("p1")
            .expect("proposal")
            .expect("row")
            .status,
        ProposalStatus::Approved
    );
    assert!(
        !storage
            .decide_proposal("p3", ProposalStatus::Approved, &decision(at, "cli"))
            .expect("decide")
    );
    storage.close().expect("close");
}

// it: applies a memory change with its approval, in one step
#[test]
fn applies_a_memory_change_with_its_approval_in_one_step() {
    let dir = temp_dir();
    let storage = opened_proposals(&db_path(&dir));
    let change = MemoryChange {
        scope: MemoryScope::Agent,
        owner: "alpha".to_string(),
        text: "x".to_string(),
    };
    storage
        .record_proposal(&NewProposal {
            tool: "fleet.remember".to_string(),
            ..new_proposal("m1")
        })
        .expect("m1");
    let at = "2026-10-16T02:00:00.000Z";
    assert!(
        storage
            .approve_memory("m1", &decision(at, "cli"), &change)
            .expect("approve")
    );
    let m1 = storage.proposal("m1").expect("proposal").expect("row");
    assert_eq!(m1.status, ProposalStatus::Done);
    assert_eq!(m1.decision, Some(decision(at, "cli")));
    let memory = storage
        .memory(MemoryScope::Agent, "alpha", 100)
        .expect("memory");
    let counted = |scope, owner| storage.memory_window(scope, owner, 100).expect("window").1;
    assert_eq!(counted(MemoryScope::Agent, "alpha"), 1);
    assert_eq!(counted(MemoryScope::Agent, "beta"), 0);
    assert_eq!(counted(MemoryScope::Shared, "alpha"), 0);
    assert_eq!(memory.len(), 1);
    assert_eq!(
        (
            memory[0].id.as_str(),
            memory[0].text.as_str(),
            memory[0].created_at.as_str()
        ),
        ("m1", "x", at)
    );
    assert!(
        !storage
            .approve_memory("m1", &decision(at, "cli"), &change)
            .expect("approve")
    );
    assert_eq!(
        storage
            .memory(MemoryScope::Agent, "alpha", 100)
            .expect("memory")
            .len(),
        1
    );
    assert!(
        storage
            .memory(MemoryScope::Project, "alpha", 100)
            .expect("memory")
            .is_empty()
    );
    storage.close().expect("close");
}

// it: reads a memory window with the total held, not the window size
#[test]
fn reads_a_memory_window_with_the_total_held() {
    let dir = temp_dir();
    let storage = opened_proposals(&db_path(&dir));
    for (n, id) in ["m1", "m2", "m3"].into_iter().enumerate() {
        storage
            .record_proposal(&NewProposal {
                tool: "fleet.remember".to_string(),
                digest: format!("d-{id}"),
                ..new_proposal(id)
            })
            .expect("record");
        let change = MemoryChange {
            scope: MemoryScope::Agent,
            owner: "alpha".to_string(),
            text: id.to_string(),
        };
        let at = format!("2026-10-16T02:00:0{n}.000Z");
        assert!(
            storage
                .approve_memory(id, &decision(&at, "cli"), &change)
                .expect("approve")
        );
    }
    let (entries, total) = storage
        .memory_window(MemoryScope::Agent, "alpha", 2)
        .expect("window");
    let texts: Vec<&str> = entries.iter().map(|entry| entry.text.as_str()).collect();
    assert_eq!((texts, total), (vec!["m3", "m2"], 3));
    let (none, zero) = storage
        .memory_window(MemoryScope::Agent, "beta", 2)
        .expect("window");
    assert_eq!((none.len(), zero), (0, 0));
    storage.close().expect("close");
}

// it: settles only unknown proposals
#[test]
fn settles_only_unknown_proposals() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let storage = opened_proposals(&path);
    storage.record_proposal(&new_proposal("p1")).expect("p1");
    let at = "2026-10-16T03:00:00.000Z";
    assert!(
        !storage
            .settle_proposal("p1", ProposalStatus::Done, at, "board")
            .expect("settle")
    );
    let db = raw(&path);
    db.execute_batch("UPDATE proposals SET status = 'unknown' WHERE id = 'p1'")
        .expect("unknown");
    drop(db);
    assert!(
        storage
            .settle_proposal("p1", ProposalStatus::Failed, at, "board")
            .expect("settle")
    );
    let p1 = storage.proposal("p1").expect("proposal").expect("row");
    assert_eq!(p1.status, ProposalStatus::Failed);
    assert_eq!(p1.settled_at.as_deref(), Some(at));
    assert_eq!(p1.settled_via.as_deref(), Some("board"));
    assert!(
        !storage
            .settle_proposal("p1", ProposalStatus::Done, at, "board")
            .expect("settle")
    );
    storage.close().expect("close");
}

// it: lists the decision queue and an agent's proposals, newest first
#[test]
fn lists_the_decision_queue_and_an_agents_proposals_newest_first() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let storage = opened_proposals(&path);
    let at = |minute: u32| format!("2026-10-16T00:0{minute}:00.000Z");
    let add = |id: &str, created_at: String, project: Option<String>| {
        storage
            .record_proposal(&NewProposal {
                digest: id.to_string(),
                created_at,
                project,
                ..new_proposal(id)
            })
            .expect("record");
    };
    add("a", at(1), some("p1"));
    add("b", at(2), None);
    add("c", at(3), some("p1"));
    add("d", at(3), some("p1"));
    storage
        .decide_proposal(
            "c",
            ProposalStatus::Rejected,
            &ProposalDecision {
                reason: Some(RejectReason::Other),
                ..decision(&at(4), "cli")
            },
        )
        .expect("decide");
    let db = raw(&path);
    db.execute_batch("UPDATE proposals SET status = 'unknown' WHERE id = 'a'")
        .expect("unknown");
    drop(db);
    assert_eq!(
        proposal_ids(&storage.decision_queue(None, 100).expect("queue")),
        vec!["d", "b", "a"]
    );
    assert_eq!(
        proposal_ids(&storage.decision_queue(Some("p1"), 100).expect("queue")),
        vec!["d", "a"]
    );
    assert_eq!(
        proposal_ids(&storage.decision_queue(None, 1).expect("queue")),
        vec!["d"]
    );
    assert_eq!(
        proposal_ids(&storage.proposals_from("alpha", 100).expect("from")),
        vec!["d", "c", "b", "a"]
    );
    assert!(
        storage
            .proposals_from("beta", 100)
            .expect("from")
            .is_empty()
    );
    storage.close().expect("close");
}

const V5_TABLES: &str = r##"CREATE TABLE daemon_runs (id INTEGER PRIMARY KEY AUTOINCREMENT, pid INTEGER NOT NULL, started_at TEXT NOT NULL, ended_at TEXT, clean INTEGER NOT NULL DEFAULT 0, reason TEXT);
    CREATE TABLE fleet_state (id INTEGER PRIMARY KEY CHECK (id = 1), paused INTEGER NOT NULL DEFAULT 0, changed_at TEXT NOT NULL);
    INSERT INTO fleet_state VALUES (1, 0, '2026-10-16T00:00:00.000Z');
    CREATE TABLE sessions (id TEXT PRIMARY KEY, run_id INTEGER NOT NULL REFERENCES daemon_runs(id), kind TEXT NOT NULL CHECK (kind IN ('one-shot', 'pane')), harness TEXT NOT NULL, agent_name TEXT, cwd TEXT, workspace_id TEXT, pane_id TEXT, pid INTEGER, pid_started_at_ms REAL, started_at TEXT NOT NULL, ended_at TEXT, outcome TEXT, exit_code INTEGER, input_tokens INTEGER, cached_input_tokens INTEGER, output_tokens INTEGER, agent TEXT, chain TEXT, stack TEXT);
    CREATE TABLE asks (id TEXT PRIMARY KEY, from_agent TEXT NOT NULL, to_agent TEXT NOT NULL, chain TEXT NOT NULL, stack TEXT NOT NULL, request TEXT NOT NULL, session_id TEXT NOT NULL REFERENCES sessions(id), status TEXT NOT NULL CHECK (status IN ('open', 'answered', 'expired')), created_at TEXT NOT NULL, deadline_at TEXT NOT NULL, answer TEXT, answered_at TEXT, answer_session_id TEXT REFERENCES sessions(id));
    CREATE INDEX asks_from ON asks (from_agent, created_at);
    CREATE INDEX asks_status ON asks (status, created_at);
    CREATE TABLE questions (id TEXT PRIMARY KEY, from_agent TEXT NOT NULL, project TEXT, chain TEXT NOT NULL, digest TEXT NOT NULL, session_id TEXT NOT NULL REFERENCES sessions(id), text TEXT NOT NULL, options TEXT NOT NULL, status TEXT NOT NULL CHECK (status IN ('open', 'answered', 'withdrawn')), created_at TEXT NOT NULL, answer_key TEXT, answer_text TEXT, answered_at TEXT, UNIQUE (from_agent, chain, digest));
    CREATE INDEX questions_from ON questions (from_agent, created_at);
    CREATE INDEX questions_status ON questions (status, created_at);
    CREATE TABLE proposals (id TEXT PRIMARY KEY, agent TEXT NOT NULL, project TEXT, chain TEXT NOT NULL, digest TEXT NOT NULL, session_id TEXT NOT NULL REFERENCES sessions(id), tool TEXT NOT NULL, args TEXT NOT NULL, summary TEXT NOT NULL, preconditions TEXT NOT NULL, status TEXT NOT NULL CHECK (status IN ('pending', 'rejected', 'expired', 'approved', 'executing', 'done', 'failed', 'unknown')), created_at TEXT NOT NULL, expires_at TEXT NOT NULL, decided_at TEXT, decided_via TEXT, reject_reason TEXT CHECK (reject_reason IN ('wrong', 'unneeded', 'style', 'other')), note TEXT, settled_at TEXT, attempts INTEGER NOT NULL DEFAULT 0, external_ref TEXT, UNIQUE (agent, chain, digest));
    CREATE INDEX proposals_status ON proposals (status, created_at);
    CREATE INDEX proposals_agent ON proposals (agent, created_at);
    CREATE TABLE memory (id TEXT PRIMARY KEY, scope TEXT NOT NULL CHECK (scope IN ('agent', 'project')), owner TEXT NOT NULL, text TEXT NOT NULL, created_at TEXT NOT NULL);
    CREATE INDEX memory_owner ON memory (scope, owner, created_at);
    INSERT INTO daemon_runs (pid, started_at) VALUES (7, '2026-10-16T00:00:00.000Z');
    INSERT INTO sessions (id, run_id, kind, harness, started_at, agent, chain, stack) VALUES ('s1', 1, 'one-shot', 'claude', '2026-10-16T00:00:01.000Z', 'alpha', 's1', '["alpha"]');
    INSERT INTO proposals (id, agent, chain, digest, session_id, tool, args, summary, preconditions, status, created_at, expires_at) VALUES ('p1', 'alpha', 's1', 'd1', 's1', 'gh.comment', '{}', 'Say hi', '[]', 'pending', '2026-10-16T00:00:02.000Z', '2026-10-17T00:00:02.000Z');"##;

const V6_EXTRA: &str = r##"CREATE TABLE ticks (id TEXT PRIMARY KEY, agent TEXT NOT NULL, trigger TEXT NOT NULL, slot TEXT NOT NULL, admitted_at TEXT NOT NULL, outcome TEXT CHECK (outcome IN ('ok', 'error', 'timeout', 'spawn-failed', 'output-too-large')), session_id TEXT REFERENCES sessions(id), ended_at TEXT);
    CREATE INDEX ticks_agent ON ticks (agent, admitted_at);
    CREATE INDEX ticks_open ON ticks (admitted_at) WHERE outcome IS NULL;
    CREATE TABLE schedule_cursors (agent TEXT NOT NULL, trigger TEXT NOT NULL, checked_at TEXT NOT NULL, PRIMARY KEY (agent, trigger));
    INSERT INTO ticks (id, agent, trigger, slot, admitted_at) VALUES ('t1', 'alpha', 'brief', '2026-10-16T10:30', '2026-10-16T08:30:00.000Z');
    UPDATE proposals SET status = 'approved', decided_at = '2026-10-16T00:00:03.000Z', decided_via = 'cli' WHERE id = 'p1';"##;

const V7_EXTRA: &str = r##"CREATE TABLE ticks (id TEXT PRIMARY KEY, agent TEXT NOT NULL, trigger TEXT NOT NULL, slot TEXT NOT NULL, admitted_at TEXT NOT NULL, outcome TEXT CHECK (outcome IN ('ok', 'error', 'timeout', 'spawn-failed', 'output-too-large')), session_id TEXT REFERENCES sessions(id), ended_at TEXT);
    CREATE INDEX ticks_agent ON ticks (agent, admitted_at);
    CREATE INDEX ticks_open ON ticks (admitted_at) WHERE outcome IS NULL;
    CREATE TABLE schedule_cursors (agent TEXT NOT NULL, trigger TEXT NOT NULL, checked_at TEXT NOT NULL, PRIMARY KEY (agent, trigger));
    ALTER TABLE proposals ADD COLUMN failure TEXT;
    INSERT INTO questions (id, from_agent, project, chain, digest, session_id, text, options, status, created_at, answer_key, answered_at) VALUES ('q1', 'alpha', 'p1', 's1', 'd1', 's1', 'Ship it?', '[{"key":"yes","label":"Yes"}]', 'answered', '2026-10-16T00:00:02.000Z', 'yes', '2026-10-16T00:00:03.000Z');"##;

// describe: ticks and schedule cursors

fn tick(id: &str, admitted_at: &str, agent: &str) -> NewTick {
    NewTick {
        id: id.to_string(),
        agent: agent.to_string(),
        trigger: "brief".to_string(),
        slot: id[id.len() - 16..].to_string(),
        admitted_at: admitted_at.to_string(),
    }
}

fn tick_ids(list: &[TickRecord]) -> Vec<String> {
    ids_of(list, |row| &row.tick.id)
}

// it: upgrades a v5 database in place and keeps its rows
#[test]
fn upgrades_a_v5_database_in_place_and_keeps_its_rows() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let v5 = raw(&path);
    v5.execute_batch(V5_TABLES).expect("seed v5");
    v5.execute_batch("PRAGMA user_version = 5")
        .expect("version");
    drop(v5);
    let storage = open(&path);
    assert_eq!(
        storage.settings().expect("settings").schema_version,
        SCHEMA_VERSION
    );
    assert_eq!(
        storage
            .proposal("p1")
            .expect("proposal")
            .expect("row")
            .summary,
        "Say hi"
    );
    assert_eq!(
        storage
            .session("s1")
            .expect("session")
            .expect("row")
            .chain
            .as_deref(),
        Some("s1")
    );
    assert!(
        storage
            .advance_schedule(
                "alpha",
                "brief",
                "2026-10-16T08:30:00.050Z",
                Some(&tick(
                    "tick:alpha:brief:2026-10-16T10:30",
                    "2026-10-16T08:30:00.050Z",
                    "alpha"
                )),
            )
            .expect("advance")
    );
    storage.close().expect("close");
    let after = raw(&path);
    assert_eq!(
        column_names(&after, "ticks"),
        vec![
            "id",
            "agent",
            "trigger",
            "slot",
            "admitted_at",
            "outcome",
            "session_id",
            "ended_at"
        ]
    );
    assert_eq!(
        column_names(&after, "schedule_cursors"),
        vec!["agent", "trigger", "checked_at"]
    );
    let message = exec_err(&after, "UPDATE ticks SET outcome = 'paused'");
    assert!(message.contains("CHECK"), "{message}");
}

// it: admits a key once, moves the cursor with it, and records one outcome
#[test]
fn admits_a_key_once_moves_the_cursor_with_it_and_records_one_outcome() {
    let dir = temp_dir();
    let storage = open(&db_path(&dir));
    let (run, _) = storage.begin_run(1).expect("run");
    storage
        .begin_session(
            "s1",
            run.id,
            "claude",
            None,
            Some("alpha"),
            Some("chain-1"),
            None,
        )
        .expect("s1");
    assert_eq!(
        storage
            .session("s1")
            .expect("session")
            .expect("row")
            .chain
            .as_deref(),
        Some("chain-1")
    );
    assert_eq!(
        storage.schedule_cursor("alpha", "brief").expect("cursor"),
        None
    );
    assert!(
        !storage
            .advance_schedule("alpha", "brief", "2026-10-16T08:00:00.000Z", None)
            .expect("advance")
    );
    assert_eq!(
        storage
            .schedule_cursor("alpha", "brief")
            .expect("cursor")
            .as_deref(),
        Some("2026-10-16T08:00:00.000Z")
    );
    let first = tick(
        "tick:alpha:brief:2026-10-16T10:30",
        "2026-10-16T08:30:00.000Z",
        "alpha",
    );
    assert!(
        storage
            .advance_schedule("alpha", "brief", &first.admitted_at, Some(&first))
            .expect("advance")
    );
    assert!(
        !storage
            .advance_schedule(
                "alpha",
                "brief",
                "2026-10-16T09:30:00.000Z",
                Some(&NewTick {
                    admitted_at: "2026-10-16T09:30:00.000Z".to_string(),
                    ..first.clone()
                }),
            )
            .expect("advance")
    );
    assert_eq!(
        storage
            .schedule_cursor("alpha", "brief")
            .expect("cursor")
            .as_deref(),
        Some("2026-10-16T09:30:00.000Z")
    );
    let second = tick(
        "tick:alpha:brief:2026-10-17T10:30",
        "2026-10-17T08:30:00.000Z",
        "alpha",
    );
    storage
        .advance_schedule("alpha", "brief", &second.admitted_at, Some(&second))
        .expect("advance");
    let beta = tick(
        "tick:beta:brief:2026-10-17T10:30",
        &second.admitted_at,
        "beta",
    );
    storage
        .advance_schedule("beta", "brief", &second.admitted_at, Some(&beta))
        .expect("advance");
    assert_eq!(
        tick_ids(&storage.open_ticks().expect("open")),
        vec![first.id.clone(), second.id.clone(), beta.id.clone()]
    );
    assert!(
        storage
            .end_tick(
                &first.id,
                TickOutcome::Ok,
                Some("s1"),
                "2026-10-16T08:31:00.000Z"
            )
            .expect("end")
    );
    assert!(
        !storage
            .end_tick(
                &first.id,
                TickOutcome::Error,
                None,
                "2026-10-16T08:32:00.000Z"
            )
            .expect("end")
    );
    assert_eq!(
        tick_ids(&storage.open_ticks().expect("open")),
        vec![second.id.clone(), beta.id.clone()]
    );
    assert_eq!(
        storage.last_tick("alpha").expect("last"),
        Some(TickRecord {
            tick: second.clone(),
            outcome: None,
            session_id: None,
            ended_at: None,
        })
    );
    assert_eq!(storage.last_tick("gamma").expect("last"), None);
    assert_eq!(
        storage
            .previous_tick_at(&second.id)
            .expect("prev")
            .as_deref(),
        Some(first.admitted_at.as_str())
    );
    assert_eq!(storage.previous_tick_at(&first.id).expect("prev"), None);
    assert_eq!(storage.previous_tick_at(&beta.id).expect("prev"), None);
    let same_instant = NewTick {
        trigger: "digest".to_string(),
        ..tick(
            "tick:alpha:digest:2026-10-17T10:30",
            &second.admitted_at,
            "alpha",
        )
    };
    storage
        .advance_schedule("alpha", "digest", &second.admitted_at, Some(&same_instant))
        .expect("advance");
    assert_eq!(
        storage
            .previous_tick_at(&same_instant.id)
            .expect("prev")
            .as_deref(),
        Some(second.admitted_at.as_str())
    );
    assert_eq!(
        storage
            .previous_tick_at(&second.id)
            .expect("prev")
            .as_deref(),
        Some(first.admitted_at.as_str())
    );
    assert_eq!(storage.previous_tick_at("tick:none").expect("prev"), None);
    storage.close().expect("close");
}

// it: lists proposal outcomes in a window, by outcome time, newest first
#[test]
fn lists_proposal_outcomes_in_a_window_by_outcome_time_newest_first() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let storage = open(&path);
    let (run, _) = storage.begin_run(1).expect("run");
    storage
        .begin_session("s1", run.id, "claude", None, Some("alpha"), None, None)
        .expect("s1");
    for id in [
        "pending", "approved", "rejected", "expired", "settled", "late", "other",
    ] {
        let agent = if id == "other" { "beta" } else { "alpha" };
        storage
            .record_proposal(&NewProposal {
                id: id.to_string(),
                agent: agent.to_string(),
                project: None,
                chain: "s1".to_string(),
                digest: id.to_string(),
                session_id: "s1".to_string(),
                tool: "gh.comment".to_string(),
                args: json!({}),
                summary: id.to_string(),
                preconditions: vec![],
                status: ProposalStatus::Pending,
                created_at: "2026-10-16T00:00:00.000Z".to_string(),
                expires_at: "2026-10-16T05:00:00.000Z".to_string(),
                decision: None,
            })
            .expect("record");
    }
    let approve = |id: &str, at: &str| {
        storage
            .decide_proposal(id, ProposalStatus::Approved, &decision(at, "cli"))
            .expect("decide");
    };
    approve("approved", "2026-10-16T02:00:00.000Z");
    storage
        .decide_proposal(
            "rejected",
            ProposalStatus::Rejected,
            &ProposalDecision {
                reason: Some(RejectReason::Wrong),
                ..decision("2026-10-16T03:00:00.000Z", "cli")
            },
        )
        .expect("decide");
    approve("settled", "2026-10-16T01:00:00.000Z");
    approve("late", "2026-10-16T09:00:00.000Z");
    approve("other", "2026-10-16T02:00:00.000Z");
    let db = raw(&path);
    db.execute_batch(
        "UPDATE proposals SET status = 'unknown' WHERE id = 'settled'; UPDATE proposals SET expires_at = '2026-10-16T01:30:00.000Z' WHERE id = 'expired'",
    )
    .expect("raw");
    drop(db);
    storage
        .settle_proposal(
            "settled",
            ProposalStatus::Done,
            "2026-10-16T04:00:00.000Z",
            "board",
        )
        .expect("settle");
    storage
        .expire_proposals("2026-10-16T04:30:00.000Z")
        .expect("expire");
    let outcome = |id: &str, status: ProposalStatus, at: &str, reason| ProposalOutcome {
        id: id.to_string(),
        tool: "gh.comment".to_string(),
        summary: id.to_string(),
        status,
        at: at.to_string(),
        reason,
        note: None,
        failure: None,
    };
    assert_eq!(
        storage
            .proposal_outcomes(
                "alpha",
                Some("2026-10-16T01:00:00.000Z"),
                "2026-10-16T08:00:00.000Z",
                100
            )
            .expect("outcomes"),
        vec![
            outcome(
                "settled",
                ProposalStatus::Done,
                "2026-10-16T04:00:00.000Z",
                None
            ),
            outcome(
                "rejected",
                ProposalStatus::Rejected,
                "2026-10-16T03:00:00.000Z",
                Some(RejectReason::Wrong)
            ),
            outcome(
                "approved",
                ProposalStatus::Approved,
                "2026-10-16T02:00:00.000Z",
                None
            ),
            outcome(
                "expired",
                ProposalStatus::Expired,
                "2026-10-16T01:30:00.000Z",
                None
            ),
        ]
    );
    let top: Vec<String> = storage
        .proposal_outcomes("alpha", None, "2026-10-16T08:00:00.000Z", 2)
        .expect("outcomes")
        .into_iter()
        .map(|row| row.id)
        .collect();
    assert_eq!(top, vec!["settled", "rejected"]);
    assert!(
        storage
            .proposal_outcomes(
                "alpha",
                Some("2026-10-16T04:00:00.000Z"),
                "2026-10-16T08:00:00.000Z",
                100
            )
            .expect("outcomes")
            .is_empty()
    );
    storage.close().expect("close");
}

// describe: effect execution records

fn opened_one_session() -> (tempfile::TempDir, Storage) {
    let dir = temp_dir();
    let storage = open(&db_path(&dir));
    let (run, _) = storage.begin_run(1).expect("run");
    storage
        .begin_session("s1", run.id, "claude", None, Some("alpha"), None, None)
        .expect("s1");
    (dir, storage)
}

fn add_effect_proposal(storage: &Storage, id: &str, status: ProposalStatus, created_at: &str) {
    storage
        .record_proposal(&NewProposal {
            id: id.to_string(),
            agent: "alpha".to_string(),
            project: None,
            chain: "c1".to_string(),
            digest: id.to_string(),
            session_id: "s1".to_string(),
            tool: "fake.post".to_string(),
            args: json!({ "text": id }),
            summary: id.to_string(),
            preconditions: vec![],
            status,
            created_at: created_at.to_string(),
            expires_at: "2026-10-17T00:00:00.000Z".to_string(),
            decision: (status == ProposalStatus::Approved).then(|| decision(created_at, "act")),
        })
        .expect("record");
}

// it: upgrades a v6 database in place: rows kept, failure read as null
#[test]
fn upgrades_a_v6_database_in_place_rows_kept_failure_read_as_null() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let v6 = raw(&path);
    v6.execute_batch(&format!("{V5_TABLES}\n{V6_EXTRA}"))
        .expect("seed v6");
    v6.execute_batch("PRAGMA user_version = 6")
        .expect("version");
    drop(v6);
    let storage = open(&path);
    assert_eq!(
        storage.settings().expect("settings").schema_version,
        SCHEMA_VERSION
    );
    let p1 = storage.proposal("p1").expect("proposal").expect("row");
    assert_eq!(p1.status, ProposalStatus::Approved);
    assert_eq!(p1.attempts, 0);
    assert_eq!(p1.failure, None);
    assert_eq!(tick_ids(&storage.open_ticks().expect("open")), vec!["t1"]);
    assert_eq!(
        proposal_ids(&storage.executable_proposals().expect("executable")),
        vec!["p1"]
    );
    storage.close().expect("close");
}

// it: commits the intent from approved or executing only, counting attempts
#[test]
fn commits_the_intent_from_approved_or_executing_only_counting_attempts() {
    let (_dir, storage) = opened_one_session();
    add_effect_proposal(
        &storage,
        "b",
        ProposalStatus::Approved,
        "2026-10-16T00:00:02.000Z",
    );
    add_effect_proposal(
        &storage,
        "a",
        ProposalStatus::Approved,
        "2026-10-16T00:00:01.000Z",
    );
    add_effect_proposal(
        &storage,
        "p",
        ProposalStatus::Pending,
        "2026-10-16T00:00:00.000Z",
    );
    assert_eq!(
        proposal_ids(&storage.executable_proposals().expect("executable")),
        vec!["a", "b"]
    );
    assert_eq!(storage.begin_effect("a").expect("begin"), Some(1));
    let a = storage.proposal("a").expect("proposal").expect("row");
    assert_eq!((a.status, a.attempts), (ProposalStatus::Executing, 1));
    assert_eq!(storage.begin_effect("a").expect("begin"), Some(2));
    assert_eq!(storage.begin_effect("p").expect("begin"), None);
    assert_eq!(storage.begin_effect("missing").expect("begin"), None);
    let p = storage.proposal("p").expect("proposal").expect("row");
    assert_eq!((p.status, p.attempts), (ProposalStatus::Pending, 0));
    assert_eq!(
        proposal_ids(&storage.executable_proposals().expect("executable")),
        vec!["a", "b"]
    );
    storage.close().expect("close");
}

// it: records an effect end once, from executing only, with its ref or reason
#[test]
fn records_an_effect_end_once_from_executing_only_with_its_ref_or_reason() {
    let (_dir, storage) = opened_one_session();
    let at = "2026-10-16T01:00:00.000Z";
    for id in ["d", "f", "u"] {
        add_effect_proposal(
            &storage,
            id,
            ProposalStatus::Approved,
            "2026-10-16T00:00:00.000Z",
        );
    }
    let reference = EffectFields {
        external_ref: some("x:1"),
        failure: None,
    };
    let failing = |text: &str| EffectFields {
        external_ref: None,
        failure: some(text),
    };
    assert!(
        !storage
            .end_effect("d", EffectEnd::Done, &reference, at)
            .expect("end")
    );
    for id in ["d", "f", "u"] {
        storage.begin_effect(id).expect("begin");
    }
    assert!(
        storage
            .end_effect("d", EffectEnd::Done, &reference, at)
            .expect("end")
    );
    assert!(
        !storage
            .end_effect("d", EffectEnd::Failed, &failing("late"), at)
            .expect("end")
    );
    assert!(
        storage
            .end_effect("f", EffectEnd::Failed, &failing("head moved"), at)
            .expect("end")
    );
    assert!(
        storage
            .end_effect("u", EffectEnd::Unknown, &EffectFields::default(), at)
            .expect("end")
    );
    let d = storage.proposal("d").expect("proposal").expect("row");
    assert_eq!(d.status, ProposalStatus::Done);
    assert_eq!(d.external_ref.as_deref(), Some("x:1"));
    assert_eq!(d.failure, None);
    assert_eq!(d.settled_at.as_deref(), Some(at));
    let f = storage.proposal("f").expect("proposal").expect("row");
    assert_eq!(f.status, ProposalStatus::Failed);
    assert_eq!(f.external_ref, None);
    assert_eq!(f.failure.as_deref(), Some("head moved"));
    assert_eq!(f.settled_at.as_deref(), Some(at));
    let u = storage.proposal("u").expect("proposal").expect("row");
    assert_eq!(u.status, ProposalStatus::Unknown);
    assert_eq!(u.settled_at, None);
    assert_eq!(
        proposal_ids(&storage.decision_queue(None, 10).expect("queue")),
        vec!["u"]
    );
    assert!(
        storage
            .executable_proposals()
            .expect("executable")
            .is_empty()
    );
    let outcomes = storage
        .proposal_outcomes("alpha", None, "2026-10-16T02:00:00.000Z", 10)
        .expect("outcomes");
    let failed = outcomes
        .iter()
        .find(|row| row.id == "f")
        .expect("f outcome");
    assert_eq!(failed.status, ProposalStatus::Failed);
    assert_eq!(failed.failure.as_deref(), Some("head moved"));
    assert_eq!(failed.at, at);
    assert!(
        storage
            .settle_proposal("u", ProposalStatus::Done, at, "board")
            .expect("settle")
    );
    let u = storage.proposal("u").expect("proposal").expect("row");
    assert_eq!(u.status, ProposalStatus::Done);
    assert_eq!(u.settled_at.as_deref(), Some(at));
    storage.close().expect("close");
}

// describe: breaker records

fn breaker_question(id: &str, chain: &str, created_at: &str) -> NewQuestion {
    NewQuestion {
        id: id.to_string(),
        from: QuestionFrom::Agent("alpha".to_string()),
        project: None,
        chain: chain.to_string(),
        digest: id.to_string(),
        session_id: None,
        text: id.to_string(),
        options: vec![QuestionOption {
            key: "continue".to_string(),
            label: "Continue".to_string(),
        }],
        created_at: created_at.to_string(),
    }
}

// it: upgrades a v7 database in place: questions kept, a question needs no session
#[test]
fn upgrades_a_v7_database_in_place_questions_kept_a_question_needs_no_session() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let v7 = raw(&path);
    v7.execute_batch(&format!("{V5_TABLES}\n{V7_EXTRA}"))
        .expect("seed v7");
    v7.execute_batch("PRAGMA user_version = 7")
        .expect("version");
    drop(v7);
    let storage = open(&path);
    assert_eq!(
        storage.settings().expect("settings").schema_version,
        SCHEMA_VERSION
    );
    let q1 = storage.question("q1").expect("question").expect("row");
    assert_eq!(q1.project.as_deref(), Some("p1"));
    assert_eq!(q1.text, "Ship it?");
    assert_eq!(q1.status, QuestionStatus::Answered);
    assert_eq!(
        q1.answer,
        Some(QuestionAnswer {
            key: some("yes"),
            text: None,
            at: "2026-10-16T00:00:03.000Z".to_string(),
        })
    );
    assert!(
        storage
            .record_question(&breaker_question(
                "b1",
                "breaker:brief",
                "2026-10-16T01:00:00.000Z"
            ))
            .expect("record")
            .1
    );
    assert_eq!(
        question_ids(&storage.open_questions(None, 10).expect("open")),
        vec!["b1"]
    );
    storage.close().expect("close");
    let after = raw(&path);
    let mut statement = after
        .prepare("PRAGMA index_list(questions)")
        .expect("prepare");
    let indexes: Vec<String> = statement
        .query_map([], |row| row.get::<_, String>("name"))
        .expect("query")
        .map(|name| name.expect("name"))
        .collect();
    for name in ["questions_from", "questions_status"] {
        assert!(indexes.contains(&name.to_string()), "{name}");
    }
    let message = exec_err(
        &after,
        "INSERT INTO questions (id, from_agent, chain, digest, text, options, status, created_at) VALUES ('b2', 'alpha', 'breaker:brief', 'b1', 't', '[]', 'open', 'x')",
    );
    assert!(message.contains("UNIQUE"), "{message}");
}

// it: reads the latest question of a chain and the ended ticks of a trigger, newest admitted first
#[test]
fn reads_the_latest_question_of_a_chain_and_the_ended_ticks_of_a_trigger_newest_admitted_first() {
    let dir = temp_dir();
    let storage = open(&db_path(&dir));
    let (run, _) = storage.begin_run(1).expect("run");
    let alpha = QuestionFrom::Agent("alpha".to_string());
    assert_eq!(
        storage
            .latest_question(&alpha, "breaker:brief")
            .expect("latest"),
        None
    );
    for (id, chain, at) in [
        ("old", "breaker:brief", "2026-10-16T01:00:00.000Z"),
        ("new", "breaker:brief", "2026-10-16T02:00:00.000Z"),
        ("other", "breaker:daily", "2026-10-16T03:00:00.000Z"),
    ] {
        storage
            .record_question(&breaker_question(id, chain, at))
            .expect("record");
    }
    assert_eq!(
        storage
            .latest_question(&alpha, "breaker:brief")
            .expect("latest")
            .map(|row| row.id),
        Some("new".to_string())
    );
    assert_eq!(
        storage
            .latest_question(&QuestionFrom::Agent("beta".to_string()), "breaker:brief")
            .expect("latest"),
        None
    );
    let numbered = |n: u32, trigger: &str| NewTick {
        id: format!("tick:alpha:{trigger}:{n}"),
        agent: "alpha".to_string(),
        trigger: trigger.to_string(),
        slot: n.to_string(),
        admitted_at: format!("2026-10-16T0{n}:00:00.000Z"),
    };
    for n in [1, 2, 3, 4] {
        let row = numbered(n, "brief");
        storage
            .advance_schedule("alpha", "brief", &row.admitted_at, Some(&row))
            .expect("advance");
    }
    let daily = numbered(5, "daily");
    storage
        .advance_schedule("alpha", "daily", &daily.admitted_at, Some(&daily))
        .expect("advance");
    storage
        .begin_session("s1", run.id, "claude", None, Some("alpha"), None, None)
        .expect("s1");
    storage
        .end_session(
            "s1",
            &SessionEnd {
                outcome: SessionOutcome::Error,
                exit_code: Some(3),
                tokens: None,
            },
        )
        .expect("end session");
    let id = |n: u32| numbered(n, "brief").id;
    storage
        .end_tick(
            &id(1),
            TickOutcome::Error,
            Some("s1"),
            "2026-10-16T09:00:00.000Z",
        )
        .expect("end");
    storage
        .end_tick(
            &id(2),
            TickOutcome::SpawnFailed,
            None,
            "2026-10-16T02:00:01.000Z",
        )
        .expect("end");
    storage
        .end_tick(&id(4), TickOutcome::Ok, None, "2026-10-16T04:00:01.000Z")
        .expect("end");
    storage
        .end_tick(
            &daily.id,
            TickOutcome::Error,
            None,
            "2026-10-16T05:00:01.000Z",
        )
        .expect("end");
    let ended = |tick_id: String, outcome, exit_code| EndedTick {
        id: tick_id,
        outcome,
        exit_code,
    };
    assert_eq!(
        storage
            .ended_ticks("alpha", "brief", None, 10)
            .expect("ended"),
        vec![
            ended(id(4), TickOutcome::Ok, None),
            ended(id(2), TickOutcome::SpawnFailed, None),
            ended(id(1), TickOutcome::Error, Some(3)),
        ]
    );
    let since: Vec<String> = storage
        .ended_ticks("alpha", "brief", Some("2026-10-16T01:00:00.000Z"), 10)
        .expect("ended")
        .into_iter()
        .map(|row| row.id)
        .collect();
    assert_eq!(since, vec![id(4), id(2)]);
    let one: Vec<String> = storage
        .ended_ticks("alpha", "brief", None, 1)
        .expect("ended")
        .into_iter()
        .map(|row| row.id)
        .collect();
    assert_eq!(one, vec![id(4)]);
    storage.close().expect("close");
}

// describe: briefs

fn brief(id: &str, created_at: &str) -> NewBrief {
    NewBrief {
        id: id.to_string(),
        since: "2026-10-16T00:00:00.000Z".to_string(),
        until: created_at.to_string(),
        created_at: created_at.to_string(),
        changes: strings(&["alpha: 1 ticks (1 ok)"]),
        status: BriefStatus::Pending,
        note: "synthesis pending".to_string(),
        seen_at: created_at.to_string(),
    }
}

// it: upgrades a v9 database in place: no owner input seen yet, no brief
#[test]
fn upgrades_a_v9_database_in_place_no_owner_input_seen_yet_no_brief() {
    let dir = temp_dir();
    let path = db_path(&dir);
    open(&path).close().expect("close");
    let db = raw(&path);
    db.execute_batch(
        undo_desktop!("ALTER TABLE queue_caps DROP COLUMN hold; ALTER TABLE tickets DROP COLUMN move_attempts; ALTER TABLE questions DROP COLUMN reminded_at; DROP TABLE review_followups; DROP TABLE reaction_triggers; DROP TABLE reaction_gate; ALTER TABLE wakes DROP COLUMN head; DROP TABLE reviewer_slack; DROP TABLE fixed_notices; DROP TABLE followups; ALTER TABLE threads DROP COLUMN resolve_reason; ALTER TABLE threads DROP COLUMN done_evidence; ALTER TABLE threads DROP COLUMN done_when; DROP TABLE ladder; ALTER TABLE sessions DROP COLUMN launch; ALTER TABLE sessions DROP COLUMN follow_up; ALTER TABLE sessions DROP COLUMN mode; DROP TRIGGER thread_steps_question_delete; DROP TRIGGER thread_steps_question_update; DROP TRIGGER thread_steps_question_insert; DROP TRIGGER thread_steps_thread_delete; DROP TRIGGER thread_steps_thread_update; DROP TRIGGER thread_steps_thread_insert; DROP TABLE thread_steps; DROP INDEX wakes_started; DROP INDEX ticks_ended; DROP TABLE journal_meta; DROP TABLE journal; ALTER TABLE sessions DROP COLUMN runtime; DROP TABLE thread_pr_targets; DROP TABLE ci_steps; DROP TABLE ci_reads; DROP TABLE ci_incidents; DROP TABLE deferred_handovers; DROP TABLE queued_starts; DROP TABLE queue_caps; DROP TABLE health_buckets; ALTER TABLE owner_prs DROP COLUMN review; DROP TABLE tech_pr_messages; DROP TABLE tech_pr_scans; ALTER TABLE questions DROP COLUMN recommended_text; DROP TABLE pr_autofix; ALTER TABLE sessions DROP COLUMN stage; ALTER TABLE sessions DROP COLUMN profile; DROP TABLE relays; ALTER TABLE slack_reviews DROP COLUMN evidence_at; ALTER TABLE slack_reviews DROP COLUMN evidence_key; ALTER TABLE threads DROP COLUMN note; ALTER TABLE threads DROP COLUMN note_at; DROP INDEX sessions_one_shot; ALTER TABLE sessions DROP COLUMN ask_id; DROP TABLE slack_notification_routes; DROP TABLE automation_runs; DROP TABLE automation_rules; DROP TABLE slack_review_sources; DROP TABLE slack_reviews; DROP TABLE ahead_processes; DROP TABLE ahead_runs; DROP TABLE ahead_jobs; DROP TABLE source_deliveries; DROP TABLE source_events; DROP TABLE subscriptions; DROP TABLE watchdog_reports; DROP TABLE owner_events; DROP TABLE owner_prs; DROP TABLE watched_repos; DROP TABLE slack_watch; DROP TABLE slack_sending; DROP TABLE slack_digest; DROP TABLE slack_inbox; DROP TABLE slack_posts; ALTER TABLE questions DROP COLUMN tick; ALTER TABLE questions DROP COLUMN opened; ALTER TABLE questions DROP COLUMN escalated_at; ALTER TABLE questions DROP COLUMN escalation; ALTER TABLE questions DROP COLUMN recommended; ALTER TABLE questions DROP COLUMN answered_by; ALTER TABLE questions DROP COLUMN decider_at; ALTER TABLE proposals DROP COLUMN decider_at; ALTER TABLE proposals DROP COLUMN settled_via; DROP TABLE tickets; ALTER TABLE sessions DROP COLUMN handoff_asked_at; ALTER TABLE sessions DROP COLUMN handoff_tokens; ALTER TABLE sessions DROP COLUMN args; DROP TABLE reviews; ALTER TABLE asks DROP COLUMN typed_at; DROP TABLE wakes; DROP TABLE threads; DROP INDEX sessions_thread; ALTER TABLE sessions DROP COLUMN thread; DROP TABLE briefs; ALTER TABLE fleet_state DROP COLUMN seen_at; PRAGMA user_version = 9"),
    )
    .expect("downgrade");
    drop(db);
    let storage = open(&path);
    assert_eq!(
        storage.settings().expect("settings").schema_version,
        SCHEMA_VERSION
    );
    assert_eq!(storage.owner_seen_at().expect("seen"), None);
    assert_eq!(storage.latest_brief().expect("brief"), None);
    storage
        .set_owner_seen_at("2026-10-16T01:00:00.000Z")
        .expect("set");
    assert_eq!(
        storage.owner_seen_at().expect("seen").as_deref(),
        Some("2026-10-16T01:00:00.000Z")
    );
    storage.close().expect("close");
    let after = raw(&path);
    let message = exec_err(
        &after,
        "INSERT INTO briefs (id, since, until, created_at, changes, synthesis_status) VALUES ('b', 'a', 'b', 'c', '[]', 'other')",
    );
    assert!(message.contains("CHECK"), "{message}");
}

// it: records a brief with the owner's last input in one step and writes its synthesis while it waits
#[test]
fn records_a_brief_with_the_owners_last_input_in_one_step_and_writes_its_synthesis_while_it_waits()
{
    let dir = temp_dir();
    let storage = open(&db_path(&dir));
    storage
        .record_brief(&brief("b1", "2026-10-16T05:00:00.000Z"))
        .expect("b1");
    assert_eq!(
        storage.owner_seen_at().expect("seen").as_deref(),
        Some("2026-10-16T05:00:00.000Z")
    );
    storage
        .record_brief(&brief("b2", "2026-10-16T06:00:00.000Z"))
        .expect("b2");
    assert_eq!(
        storage.latest_brief().expect("brief"),
        Some(BriefRecord {
            id: "b2".to_string(),
            since: "2026-10-16T00:00:00.000Z".to_string(),
            until: "2026-10-16T06:00:00.000Z".to_string(),
            created_at: "2026-10-16T06:00:00.000Z".to_string(),
            changes: strings(&["alpha: 1 ticks (1 ok)"]),
            synthesis: None,
            status: BriefStatus::Pending,
            note: some("synthesis pending"),
        })
    );
    let update = |status, synthesis: Option<&[&str]>, note: Option<&str>| BriefSynthesis {
        status,
        synthesis: synthesis.map(strings),
        note: note.map(str::to_string),
    };
    assert!(
        storage
            .set_brief_synthesis(
                "b2",
                &update(
                    BriefStatus::Retry,
                    None,
                    Some("synthesis waits: the fleet is paused")
                ),
            )
            .expect("retry")
    );
    assert!(
        storage
            .set_brief_synthesis(
                "b2",
                &update(BriefStatus::Done, Some(&["one", "two", "three"]), None),
            )
            .expect("done")
    );
    assert!(
        !storage
            .set_brief_synthesis("b2", &update(BriefStatus::Failed, None, Some("late")))
            .expect("late")
    );
    assert!(
        !storage
            .set_brief_synthesis("none", &update(BriefStatus::Done, Some(&[]), None))
            .expect("none")
    );
    let latest = storage.latest_brief().expect("brief").expect("row");
    assert_eq!(latest.id, "b2");
    assert_eq!(latest.status, BriefStatus::Done);
    assert_eq!(latest.synthesis, Some(strings(&["one", "two", "three"])));
    assert_eq!(latest.note, None);
    let message = err_text(storage.record_brief(&brief("b2", "2026-10-16T07:00:00.000Z")));
    assert!(message.contains("record brief"), "{message}");
    assert_eq!(
        storage.owner_seen_at().expect("seen").as_deref(),
        Some("2026-10-16T06:00:00.000Z")
    );
    storage.close().expect("close");
}

// it: lists the changes of a window oldest first: proposals of every agent, answered questions without breakers, tick counts by first tick
#[test]
fn lists_the_changes_of_a_window_oldest_first_proposals_of_every_agent_answered_questions_without_breakers_tick_counts_by_first_tick()
 {
    let (_dir, storage) = opened_one_session();
    for (id, agent) in [
        ("late", "alpha"),
        ("first", "beta"),
        ("second", "alpha"),
        ("open", "alpha"),
    ] {
        storage
            .record_proposal(&NewProposal {
                id: id.to_string(),
                agent: agent.to_string(),
                project: None,
                chain: "s1".to_string(),
                digest: id.to_string(),
                session_id: "s1".to_string(),
                tool: "gh.comment".to_string(),
                args: json!({}),
                summary: id.to_string(),
                preconditions: vec![],
                status: ProposalStatus::Pending,
                created_at: "2026-10-16T00:00:00.000Z".to_string(),
                expires_at: "2026-10-17T00:00:00.000Z".to_string(),
                decision: None,
            })
            .expect("record");
    }
    storage
        .decide_proposal(
            "late",
            ProposalStatus::Approved,
            &decision("2026-10-16T09:00:00.000Z", "cli"),
        )
        .expect("late");
    storage
        .decide_proposal(
            "first",
            ProposalStatus::Rejected,
            &ProposalDecision {
                reason: Some(RejectReason::Style),
                ..decision("2026-10-16T02:00:00.000Z", "cli")
            },
        )
        .expect("first");
    storage
        .decide_proposal(
            "second",
            ProposalStatus::Approved,
            &decision("2026-10-16T03:00:00.000Z", "cli"),
        )
        .expect("second");
    let (from, to) = ("2026-10-16T01:00:00.000Z", "2026-10-16T08:00:00.000Z");
    let change = |id: &str, agent: &str, status, at: &str, reason| ProposalChange {
        outcome: ProposalOutcome {
            id: id.to_string(),
            tool: "gh.comment".to_string(),
            summary: id.to_string(),
            status,
            at: at.to_string(),
            reason,
            note: None,
            failure: None,
        },
        agent: agent.to_string(),
    };
    let both = storage.proposal_changes(from, to, 100).expect("changes");
    assert_eq!(
        both,
        Page {
            items: vec![
                change(
                    "first",
                    "beta",
                    ProposalStatus::Rejected,
                    "2026-10-16T02:00:00.000Z",
                    Some(RejectReason::Style)
                ),
                change(
                    "second",
                    "alpha",
                    ProposalStatus::Approved,
                    "2026-10-16T03:00:00.000Z",
                    None
                ),
            ],
            total: 2,
        }
    );
    let one = storage.proposal_changes(from, to, 1).expect("changes");
    assert_eq!(one.total, 2);
    assert_eq!(one.items.len(), 1);
    assert_eq!(one.items[0].outcome.id, "first");
    assert_eq!(
        storage
            .proposal_changes("2026-10-16T03:00:00.000Z", to, 10)
            .expect("changes"),
        Page {
            items: vec![],
            total: 0
        }
    );
    for id in ["q2", "q1", "breaker", "unanswered", "early"] {
        let chain = if id == "breaker" {
            "breaker:brief".to_string()
        } else {
            format!("chain-{id}")
        };
        storage
            .record_question(&NewQuestion {
                options: vec![QuestionOption {
                    key: "yes".to_string(),
                    label: "Yes".to_string(),
                }],
                ..breaker_question(id, &chain, "2026-10-16T00:30:00.000Z")
            })
            .expect("question");
    }
    let answer = |id: &str, key: Option<&str>, text: Option<&str>, at: &str| {
        storage
            .answer_question(
                id,
                &QuestionAnswer {
                    key: key.map(str::to_string),
                    text: text.map(str::to_string),
                    at: at.to_string(),
                },
            )
            .expect("answer");
    };
    answer("q1", Some("yes"), None, "2026-10-16T02:00:00.000Z");
    answer("q2", None, Some("later"), "2026-10-16T04:00:00.000Z");
    answer("breaker", Some("yes"), None, "2026-10-16T03:00:00.000Z");
    answer("early", Some("yes"), None, "2026-10-16T00:45:00.000Z");
    let answered = storage.answered_questions(from, to, 100).expect("answered");
    assert_eq!(answered.total, 2);
    let pairs: Vec<(String, Option<QuestionAnswer>)> = answered
        .items
        .iter()
        .map(|entry| (entry.id.clone(), entry.answer.clone()))
        .collect();
    assert_eq!(
        pairs,
        vec![
            (
                "q1".to_string(),
                Some(QuestionAnswer {
                    key: some("yes"),
                    text: None,
                    at: "2026-10-16T02:00:00.000Z".to_string()
                })
            ),
            (
                "q2".to_string(),
                Some(QuestionAnswer {
                    key: None,
                    text: some("later"),
                    at: "2026-10-16T04:00:00.000Z".to_string()
                })
            ),
        ]
    );
    let first_only = storage.answered_questions(from, to, 1).expect("answered");
    assert_eq!(first_only.total, 2);
    assert_eq!(question_ids(&first_only.items), vec!["q1"]);
    let none = storage
        .answered_questions("2026-10-16T05:00:00.000Z", to, 10)
        .expect("answered");
    assert_eq!((none.items.len(), none.total), (0, 0));
    let numbered = |n: u32, agent: &str| NewTick {
        id: format!("tick:{agent}:{n}"),
        agent: agent.to_string(),
        trigger: "brief".to_string(),
        slot: n.to_string(),
        admitted_at: format!("2026-10-16T0{n}:00:00.000Z"),
    };
    type Ended<'a> = Option<(TickOutcome, &'a str)>;
    let ticks: [(u32, &str, Ended); 6] = [
        (
            1,
            "beta",
            Some((TickOutcome::Ok, "2026-10-16T01:30:00.000Z")),
        ),
        (
            2,
            "alpha",
            Some((TickOutcome::Error, "2026-10-16T02:30:00.000Z")),
        ),
        (
            3,
            "alpha",
            Some((TickOutcome::Ok, "2026-10-16T03:30:00.000Z")),
        ),
        (
            4,
            "alpha",
            Some((TickOutcome::Ok, "2026-10-16T04:30:00.000Z")),
        ),
        (
            5,
            "alpha",
            Some((TickOutcome::Ok, "2026-10-16T09:30:00.000Z")),
        ),
        (6, "alpha", None),
    ];
    for (n, agent, ended) in ticks {
        let row = numbered(n, agent);
        storage
            .advance_schedule(agent, "brief", &row.admitted_at, Some(&row))
            .expect("advance");
        if let Some((outcome, at)) = ended {
            storage.end_tick(&row.id, outcome, None, at).expect("end");
        }
    }
    let count = |agent: &str, outcome, count| TickCount {
        agent: agent.to_string(),
        outcome,
        count,
    };
    assert_eq!(
        storage.tick_counts(from, to).expect("counts"),
        vec![
            count("beta", TickOutcome::Ok, 1),
            count("alpha", TickOutcome::Error, 1),
            count("alpha", TickOutcome::Ok, 2),
        ]
    );
    assert!(
        storage
            .tick_counts(to, "2026-10-16T09:00:00.000Z")
            .expect("counts")
            .is_empty()
    );
    storage.close().expect("close");
}

// describe: threads

type Dump = Vec<Vec<rusqlite::types::Value>>;

/// Every row of `sql` on a fresh connection, one `Value` per column.
fn dump(path: &Path, sql: &str) -> Dump {
    let db = raw(path);
    let mut statement = db.prepare(sql).expect("prepare");
    let width = statement.column_count();
    statement
        .query_map([], |row| {
            (0..width)
                .map(|index| row.get::<_, rusqlite::types::Value>(index))
                .collect::<Result<Vec<_>, _>>()
        })
        .expect("query")
        .map(|row| row.expect("row"))
        .collect()
}

/// A new database closed again, the `fresh` file the upgrade tests compare to.
fn fresh_file() -> (tempfile::TempDir, PathBuf) {
    let dir = temp_dir();
    let path = db_path(&dir);
    open(&path).close().expect("close");
    (dir, path)
}

fn threads_schema(path: &Path) -> Dump {
    dump(
        path,
        "SELECT type, name, sql FROM sqlite_master WHERE tbl_name = 'threads' ORDER BY name",
    )
}

fn wakes_schema(path: &Path) -> Dump {
    dump(
        path,
        "SELECT type, name, sql FROM sqlite_master WHERE tbl_name = 'wakes' ORDER BY name",
    )
}

const V19_UNDO_COLUMNS: &str = "ALTER TABLE threads DROP COLUMN resolution; ALTER TABLE threads DROP COLUMN resolved_at; ALTER TABLE threads DROP COLUMN resolved_head; ALTER TABLE threads DROP COLUMN kept; ALTER TABLE threads DROP COLUMN kind; ALTER TABLE threads DROP COLUMN checks_passed_at; ALTER TABLE threads DROP COLUMN parent; ALTER TABLE threads DROP COLUMN model; ALTER TABLE threads DROP COLUMN effort; ALTER TABLE threads DROP COLUMN pr_ready";

const UNDO_V25: &str = "ALTER TABLE questions DROP COLUMN coordinator";

const UNDO_V26: &str = "ALTER TABLE sessions DROP COLUMN handoff_asked_at; ALTER TABLE sessions DROP COLUMN handoff_tokens";

const UNDO_V30: &str = undo_desktop!(
    "DROP INDEX IF EXISTS idx_threads_handover; DROP INDEX IF EXISTS idx_threads_parent; DROP INDEX IF EXISTS idx_threads_resolved; DROP INDEX IF EXISTS idx_threads_branch; DROP INDEX IF EXISTS idx_threads_session; DROP INDEX IF EXISTS idx_threads_created_by; DROP INDEX IF EXISTS idx_questions_session; DROP INDEX IF EXISTS idx_questions_undelivered; DROP INDEX IF EXISTS idx_wakes_session; DROP INDEX IF EXISTS idx_wakes_question; ALTER TABLE queue_caps DROP COLUMN hold; ALTER TABLE tickets DROP COLUMN move_attempts; ALTER TABLE questions DROP COLUMN reminded_at; DROP TABLE review_followups; DROP TABLE reaction_triggers; DROP TABLE reaction_gate; ALTER TABLE wakes DROP COLUMN head; DROP TABLE reviewer_slack; DROP TABLE fixed_notices; DROP TABLE followups; ALTER TABLE threads DROP COLUMN resolve_reason; ALTER TABLE threads DROP COLUMN done_evidence; ALTER TABLE threads DROP COLUMN done_when; DROP TABLE ladder; ALTER TABLE sessions DROP COLUMN launch; ALTER TABLE sessions DROP COLUMN follow_up; ALTER TABLE sessions DROP COLUMN mode; DROP TRIGGER thread_steps_question_delete; DROP TRIGGER thread_steps_question_update; DROP TRIGGER thread_steps_question_insert; DROP TRIGGER thread_steps_thread_delete; DROP TRIGGER thread_steps_thread_update; DROP TRIGGER thread_steps_thread_insert; DROP TABLE thread_steps; DROP INDEX wakes_started; DROP INDEX ticks_ended; DROP TABLE journal_meta; DROP TABLE journal; ALTER TABLE sessions DROP COLUMN runtime; DROP TABLE thread_pr_targets; DROP TABLE ci_steps; DROP TABLE ci_reads; DROP TABLE ci_incidents; DROP TABLE deferred_handovers; DROP TABLE queued_starts; DROP TABLE queue_caps; DROP TABLE health_buckets; ALTER TABLE owner_prs DROP COLUMN review; DROP TABLE tech_pr_messages; DROP TABLE tech_pr_scans; ALTER TABLE questions DROP COLUMN recommended_text; DROP TABLE pr_autofix; ALTER TABLE sessions DROP COLUMN stage; ALTER TABLE sessions DROP COLUMN profile; DROP TABLE relays; ALTER TABLE slack_reviews DROP COLUMN evidence_at; ALTER TABLE slack_reviews DROP COLUMN evidence_key; ALTER TABLE threads DROP COLUMN note; ALTER TABLE threads DROP COLUMN note_at; DROP INDEX sessions_one_shot; ALTER TABLE sessions DROP COLUMN ask_id; DROP TABLE slack_notification_routes; ALTER TABLE threads DROP COLUMN primary_profile; ALTER TABLE threads DROP COLUMN primary_until; DROP TABLE automation_runs; DROP TABLE automation_rules; DROP TABLE slack_review_sources; DROP TABLE slack_reviews; DROP TABLE ahead_processes; DROP TABLE ahead_runs; DROP TABLE ahead_jobs; DROP TABLE source_deliveries; DROP TABLE source_events; DROP TABLE subscriptions; DROP TABLE watchdog_reports; DROP TABLE owner_events; DROP TABLE owner_prs; DROP TABLE watched_repos; DROP TABLE slack_watch; DROP TABLE slack_sending; DROP TABLE slack_digest; DROP TABLE slack_inbox; DROP TABLE slack_posts; ALTER TABLE questions DROP COLUMN plan; ALTER TABLE questions DROP COLUMN opened; ALTER TABLE questions DROP COLUMN escalated_at; ALTER TABLE questions DROP COLUMN escalation; ALTER TABLE questions DROP COLUMN recommended; ALTER TABLE questions DROP COLUMN answered_by; ALTER TABLE questions DROP COLUMN decider_at; ALTER TABLE proposals DROP COLUMN decider_at; ALTER TABLE proposals DROP COLUMN settled_via; ALTER TABLE threads DROP COLUMN kept_attempts; ALTER TABLE threads DROP COLUMN kept_retry_at; ALTER TABLE threads DROP COLUMN decider_at; ALTER TABLE threads DROP COLUMN plan; ALTER TABLE threads DROP COLUMN budget_from; ALTER TABLE tickets DROP COLUMN tick; ALTER TABLE tickets DROP COLUMN specialist; ALTER TABLE questions DROP COLUMN tick; ALTER TABLE threads DROP COLUMN limited_until; ALTER TABLE threads DROP COLUMN profile"
);

const UNDO_V28: &str = "DROP TABLE tickets";

const UNDO_V27: &str = "ALTER TABLE threads DROP COLUMN harness; ALTER TABLE threads DROP COLUMN step; ALTER TABLE threads DROP COLUMN handover_from";

fn downgrade(path: &Path, script: &str) {
    let db = raw(path);
    db.execute_batch(UNDO_V30).expect("undo v30");
    db.execute_batch(UNDO_V28).expect("undo v28");
    db.execute_batch(UNDO_V27).expect("undo v27");
    db.execute_batch(UNDO_V22).expect("undo v22");
    db.execute_batch("ALTER TABLE threads DROP COLUMN reported")
        .expect("undo reported");
    db.execute_batch(UNDO_V26).expect("undo v26");
    db.execute_batch(UNDO_V25).expect("undo v25");
    db.execute_batch(script).expect("downgrade");
}

fn record(storage: &Storage, id: &str) -> ThreadRecord {
    storage
        .record_thread(&new_thread(id))
        .expect("record thread")
}

fn thread_of(storage: &Storage, id: &str) -> ThreadRecord {
    storage.thread(id).expect("thread").expect("thread row")
}

// it: records threads, prepares and moves them, lists the live ones by project and their sessions
#[test]
fn records_threads_prepares_and_moves_them_lists_the_live_ones_by_project_and_their_sessions() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let storage = open(&path);
    let (run, _) = storage.begin_run(1).expect("run");
    let thread = |id: &str, project: &str| {
        storage
            .record_thread(&NewThread {
                project: project.to_string(),
                slug: "s".to_string(),
                repo: (id == "t1").then(|| "/r".to_string()),
                ..new_thread(id)
            })
            .expect("record")
    };
    let t1 = thread("t1", "p1");
    assert_eq!(t1.id, "t1");
    assert_eq!(t1.repo.as_deref(), Some("/r"));
    assert_eq!((t1.branch.clone(), t1.base.clone()), (None, None));
    assert_eq!(t1.state, ThreadState::Starting);
    assert_eq!(
        (
            t1.error.clone(),
            t1.session_id.clone(),
            t1.prepared_at.clone()
        ),
        (None, None, None)
    );
    thread("t2", "p1");
    thread("t3", "p2");
    let prepared = storage
        .prepare_thread("t1", Some(("fleet/t1-s", "origin/main")))
        .expect("prepare");
    assert_eq!(prepared.branch.as_deref(), Some("fleet/t1-s"));
    assert_eq!(prepared.base.as_deref(), Some("origin/main"));
    assert!(prepared.prepared_at.is_some());
    storage
        .begin_session(
            "s1",
            run.id,
            "claude",
            Some(&pane("t1", "/d/t1", Some("t1"))),
            None,
            None,
            None,
        )
        .expect("s1");
    storage
        .set_thread_state(
            "t1",
            ThreadState::Starting,
            &ThreadFields {
                session_id: some("s1"),
                error: None,
            },
        )
        .expect("state");
    let working = storage
        .set_thread_state("t1", ThreadState::Working, &no_fields())
        .expect("state");
    assert_eq!(working.state, ThreadState::Working);
    assert_eq!(working.session_id.as_deref(), Some("s1"));
    assert_eq!(working.error, None);
    let failed = storage
        .set_thread_state(
            "t2",
            ThreadState::Failed,
            &ThreadFields {
                session_id: None,
                error: some("no origin"),
            },
        )
        .expect("state");
    assert_eq!(failed.state, ThreadState::Failed);
    assert_eq!(failed.error.as_deref(), Some("no origin"));
    assert_eq!(failed.session_id, None);
    raw(&path)
        .execute_batch("UPDATE threads SET state = 'resolved' WHERE id = 't3'")
        .expect("resolve raw");
    let page = storage.live_threads(None, 1).expect("live");
    assert_eq!(thread_ids(&page.items), vec!["t1"]);
    assert_eq!(page.total, 2);
    let empty = storage.live_threads(Some("p2"), 10).expect("live");
    assert_eq!((empty.items.len(), empty.total), (0, 0));
    assert!(storage.starting_threads().expect("starting").is_empty());
    let sessions = storage.thread_sessions("t1").expect("sessions");
    assert_eq!(
        sessions.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(),
        vec!["s1"]
    );
    assert_eq!(
        storage
            .session("s1")
            .expect("session")
            .expect("row")
            .thread
            .as_deref(),
        Some("t1")
    );
    assert_eq!(
        err_text(storage.set_thread_state("nope", ThreadState::Failed, &no_fields())),
        "storage: set thread state: unknown thread nope"
    );
    storage.close().expect("close");
}

const V11_QUESTIONS: &str = r##"DROP TABLE wakes;
    ALTER TABLE threads DROP COLUMN resolution; ALTER TABLE threads DROP COLUMN resolved_at; ALTER TABLE threads DROP COLUMN resolved_head; ALTER TABLE threads DROP COLUMN kept; ALTER TABLE threads DROP COLUMN kind; ALTER TABLE threads DROP COLUMN checks_passed_at; ALTER TABLE threads DROP COLUMN parent; ALTER TABLE threads DROP COLUMN model; ALTER TABLE threads DROP COLUMN effort; ALTER TABLE threads DROP COLUMN pr_ready;
    ALTER TABLE threads DROP COLUMN slept_at;
    ALTER TABLE threads DROP COLUMN pr_number;
    ALTER TABLE threads DROP COLUMN pr_url;
    ALTER TABLE threads DROP COLUMN pr_state;
    ALTER TABLE threads DROP COLUMN pr_waiting;
    DROP TABLE questions;
    CREATE TABLE questions (id TEXT PRIMARY KEY, from_agent TEXT NOT NULL, project TEXT, chain TEXT NOT NULL, digest TEXT NOT NULL, session_id TEXT REFERENCES sessions(id), text TEXT NOT NULL, options TEXT NOT NULL, status TEXT NOT NULL CHECK (status IN ('open', 'answered', 'withdrawn')), created_at TEXT NOT NULL, answer_key TEXT, answer_text TEXT, answered_at TEXT, UNIQUE (from_agent, chain, digest));
    CREATE INDEX questions_from ON questions (from_agent, created_at);
    CREATE INDEX questions_status ON questions (status, created_at);
    INSERT INTO questions (id, from_agent, project, chain, digest, session_id, text, options, status, created_at, answer_key, answer_text, answered_at) VALUES ('q1', 'alpha', 'p1', 'c1', 'd1', NULL, 'Ship it?', '[{"key":"yes","label":"Yes"}]', 'answered', '2026-10-16T00:00:02.000Z', 'yes', 'now', '2026-10-16T00:00:03.000Z');"##;

fn questions_threads_schema(path: &Path) -> Dump {
    dump(
        path,
        "SELECT name, sql FROM sqlite_master WHERE tbl_name IN ('questions', 'threads') ORDER BY name",
    )
}

// it: upgrades a v11 database in place: agent questions kept, the same schema as a new one
#[test]
fn upgrades_a_v11_database_in_place_agent_questions_kept_the_same_schema_as_a_new_one() {
    let (_fresh_dir, fresh) = fresh_file();
    let (_dir, path) = fresh_file();
    {
        let v11 = raw(&path);
        v11.execute_batch(UNDO_V30).expect("undo");
        v11.execute_batch(UNDO_V28).expect("undo");
        v11.execute_batch(UNDO_V27).expect("undo");
        v11.execute_batch(UNDO_V26).expect("undo");
        v11.execute_batch(UNDO_V22).expect("undo");
        v11.execute_batch("ALTER TABLE threads DROP COLUMN reported")
            .expect("undo");
        v11.execute_batch(V11_QUESTIONS).expect("v11");
        v11.execute_batch("PRAGMA user_version = 11")
            .expect("version");
    }
    let storage = open(&path);
    assert_eq!(
        storage.settings().expect("settings").schema_version,
        SCHEMA_VERSION
    );
    assert_eq!(
        storage.question("q1").expect("question"),
        Some(QuestionRecord {
            id: "q1".to_string(),
            from: QuestionFrom::Agent("alpha".to_string()),
            project: some("p1"),
            text: "Ship it?".to_string(),
            options: vec![QuestionOption {
                key: "yes".to_string(),
                label: "Yes".to_string()
            }],
            status: QuestionStatus::Answered,
            created_at: "2026-10-16T00:00:02.000Z".to_string(),
            answer: Some(QuestionAnswer {
                key: some("yes"),
                text: some("now"),
                at: "2026-10-16T00:00:03.000Z".to_string()
            }),
            coordinator: false,
            escalated_at: None,
            escalation: None,
            recommended: None,
            recommended_text: None,
            answered_by: None,
            decider_at: None,
            opened: 0,
        })
    );
    assert!(
        storage
            .undelivered_answers()
            .expect("undelivered")
            .is_empty()
    );
    storage.close().expect("close");
    assert_eq!(
        questions_threads_schema(&path),
        questions_threads_schema(&fresh)
    );
    let db = raw(&path);
    let message = exec_err(
        &db,
        "INSERT INTO questions (id, chain, digest, text, options, status, created_at) VALUES ('x', 'c', 'd', 't', '[]', 'open', 'x')",
    );
    assert!(message.contains("CHECK"), "{message}");
    let message = exec_err(
        &db,
        "INSERT INTO questions (id, from_agent, from_thread, chain, digest, text, options, status, created_at) VALUES ('x', 'a', 't', 'c', 'd', 't', '[]', 'open', 'x')",
    );
    assert!(message.contains("CHECK"), "{message}");
}

// it: records thread questions apart from agent ones, counts the open ones and marks answers delivered
#[test]
fn records_thread_questions_apart_from_agent_ones_counts_the_open_ones_and_marks_answers_delivered()
{
    let dir = temp_dir();
    let storage = open(&db_path(&dir));
    let ask = |id: &str, from: QuestionFrom, digest: &str, created_at: &str| {
        storage
            .record_question(&NewQuestion {
                id: id.to_string(),
                from,
                project: some("p1"),
                chain: "t1".to_string(),
                digest: digest.to_string(),
                session_id: None,
                text: id.to_string(),
                options: vec![],
                created_at: created_at.to_string(),
            })
            .expect("record")
    };
    let thread_from = |id: &str| QuestionFrom::Thread(id.to_string());
    let agent_from = |id: &str| QuestionFrom::Agent(id.to_string());
    let (q, created) = ask("a1", thread_from("t1"), "d1", "2026-10-16T00:00:01.000Z");
    assert!(created);
    assert_eq!(q.from, thread_from("t1"));
    let (q, created) = ask("a2", thread_from("t1"), "d1", "2026-10-16T00:00:02.000Z");
    assert!(!created);
    assert_eq!(q.id, "a1");
    let (q, created) = ask("b1", agent_from("t1"), "d1", "2026-10-16T00:00:03.000Z");
    assert!(created);
    assert_eq!(q.from, agent_from("t1"));
    ask("a3", thread_from("t1"), "d3", "2026-10-16T00:00:04.000Z");
    ask("c1", thread_from("t2"), "d1", "2026-10-16T00:00:05.000Z");
    assert_eq!(
        question_ids(&storage.questions_from_thread("t1", 10).expect("from")),
        vec!["a3", "a1"]
    );
    assert_eq!(
        question_ids(&storage.questions_from_thread("t1", 1).expect("from")),
        vec!["a3"]
    );
    assert_eq!(
        question_ids(&storage.questions_from("t1", 10).expect("from")),
        vec!["b1"]
    );
    let latest = |from: QuestionFrom| {
        storage
            .latest_question(&from, "t1")
            .expect("latest")
            .map(|q| q.id)
    };
    assert_eq!(latest(agent_from("t1")).as_deref(), Some("b1"));
    assert_eq!(latest(thread_from("t1")).as_deref(), Some("a3"));
    assert_eq!(
        storage.open_thread_question("t1").expect("open").as_deref(),
        Some("a1")
    );
    assert_eq!(storage.open_thread_question("t9").expect("open"), None);
    let answer = |id: &str, at: &str| {
        storage
            .answer_question(
                id,
                &QuestionAnswer {
                    key: None,
                    text: some("x"),
                    at: at.to_string(),
                },
            )
            .expect("answer");
    };
    answer("a3", "2026-10-16T01:00:00.000Z");
    assert_eq!(
        storage.open_thread_question("t1").expect("open").as_deref(),
        Some("a1")
    );
    answer("b1", "2026-10-16T01:00:01.000Z");
    answer("a1", "2026-10-16T01:00:02.000Z");
    answer("c1", "2026-10-16T01:00:03.000Z");
    assert_eq!(storage.open_thread_question("t1").expect("open"), None);
    assert!(
        storage
            .undelivered_answers()
            .expect("undelivered")
            .is_empty()
    );
    record(&storage, "t1");
    record(&storage, "t2");
    assert!(
        storage
            .undelivered_answers()
            .expect("undelivered")
            .is_empty()
    );
    storage
        .set_thread_state("t1", ThreadState::Blocked, &no_fields())
        .expect("state");
    storage
        .set_thread_state("t2", ThreadState::Failed, &no_fields())
        .expect("state");
    let pairs = |storage: &Storage| -> Vec<(String, String)> {
        storage
            .undelivered_answers()
            .expect("undelivered")
            .into_iter()
            .map(|(thread, question)| (thread, question.id))
            .collect()
    };
    assert_eq!(
        pairs(&storage),
        vec![
            ("t1".to_string(), "a3".to_string()),
            ("t1".to_string(), "a1".to_string())
        ]
    );
    assert!(!storage.delivered("a3").expect("delivered"));
    storage.mark_delivered("a3").expect("mark");
    storage.mark_delivered("a3").expect("mark");
    assert!(storage.delivered("a3").expect("delivered"));
    storage
        .set_thread_state("t1", ThreadState::Working, &no_fields())
        .expect("state");
    let remaining = |storage: &Storage| -> Vec<String> {
        storage
            .undelivered_answers()
            .expect("undelivered")
            .into_iter()
            .map(|(_, question)| question.id)
            .collect()
    };
    assert_eq!(remaining(&storage), vec!["a1"]);
    storage
        .set_thread_state("t1", ThreadState::Sleeping, &no_fields())
        .expect("state");
    assert_eq!(remaining(&storage), vec!["a1"]);
    storage.close().expect("close");
}

// it: records a thread's PR, lists the threads whose PR is read, and sets one sleeping
#[test]
fn records_a_threads_pr_lists_the_threads_whose_pr_is_read_and_sets_one_sleeping() {
    let dir = temp_dir();
    let storage = open(&db_path(&dir));
    let thread = |id: &str, branch: Option<&str>| {
        storage
            .record_thread(&NewThread {
                repo: branch.map(|_| "/r".to_string()),
                ..new_thread(id)
            })
            .expect("record");
        storage
            .prepare_thread(id, branch.map(|b| (b, "origin/main")))
            .expect("prepare");
    };
    thread("t1", Some("fleet/t1-s"));
    thread("t2", Some("fleet/t2-s"));
    thread("t3", None);
    thread("t4", Some("fleet/t4-s"));
    assert_eq!(thread_of(&storage, "t1").pr, None);
    assert!(storage.pr_threads().expect("pr threads").is_empty());
    storage
        .set_thread_state("t1", ThreadState::Working, &no_fields())
        .expect("state");
    storage
        .set_thread_state("t2", ThreadState::Sleeping, &no_fields())
        .expect("state");
    storage
        .set_thread_state("t3", ThreadState::Working, &no_fields())
        .expect("state");
    storage
        .set_thread_state("t4", ThreadState::Failed, &no_fields())
        .expect("state");
    assert_eq!(
        thread_ids(&storage.pr_threads().expect("pr threads")),
        vec!["t1", "t2"]
    );
    let pr = ThreadPr {
        number: 7,
        url: "https://github.com/o/r/pull/7".to_string(),
        state: PrState::Open,
        waiting: some("checks running"),
    };
    assert_eq!(
        storage.set_thread_pr("t1", Some(&pr)).expect("pr").pr,
        Some(pr.clone())
    );
    let t1 = thread_of(&storage, "t1");
    assert_eq!(t1.state, ThreadState::Working);
    assert_eq!(t1.pr, Some(pr));
    assert_eq!(storage.set_thread_pr("t1", None).expect("pr").pr, None);
    assert_eq!(
        err_text(storage.set_thread_pr("nope", None)),
        "storage: set thread PR: unknown thread nope"
    );
    storage.close().expect("close");
}

// it: upgrades a v13 database in place: a sleeping thread's sleep time from its last update, the wakes table
#[test]
fn upgrades_a_v13_database_in_place_a_sleeping_threads_sleep_time_from_its_last_update_the_wakes_table()
 {
    let (_fresh_dir, fresh) = fresh_file();
    let dir = temp_dir();
    let path = db_path(&dir);
    let before = open(&path);
    record(&before, "t1");
    record(&before, "t2");
    before
        .set_thread_state("t1", ThreadState::Sleeping, &no_fields())
        .expect("state");
    before
        .set_thread_state("t2", ThreadState::Working, &no_fields())
        .expect("state");
    before.close().expect("close");
    downgrade(
        &path,
        "DROP TABLE wakes; ALTER TABLE threads DROP COLUMN resolution; ALTER TABLE threads DROP COLUMN resolved_at; ALTER TABLE threads DROP COLUMN resolved_head; ALTER TABLE threads DROP COLUMN kept; ALTER TABLE threads DROP COLUMN kind; ALTER TABLE threads DROP COLUMN checks_passed_at; ALTER TABLE threads DROP COLUMN parent; ALTER TABLE threads DROP COLUMN model; ALTER TABLE threads DROP COLUMN effort; ALTER TABLE threads DROP COLUMN pr_ready; ALTER TABLE threads DROP COLUMN slept_at; UPDATE threads SET updated_at = '2026-10-16T00:00:09.000Z'; PRAGMA user_version = 13",
    );
    let storage = open(&path);
    assert_eq!(
        storage.settings().expect("settings").schema_version,
        SCHEMA_VERSION
    );
    assert_eq!(
        thread_of(&storage, "t1").slept_at.as_deref(),
        Some("2026-10-16T00:00:09.000Z")
    );
    assert_eq!(thread_of(&storage, "t2").slept_at, None);
    storage.close().expect("close");
    let tables = |file: &Path| {
        dump(
            file,
            "SELECT name, sql FROM sqlite_master WHERE tbl_name IN ('threads', 'wakes') ORDER BY name",
        )
    };
    assert_eq!(tables(&path), tables(&fresh));
}

const WAKES_V14_V15_TAIL: &str =
    "CREATE INDEX wakes_pending ON wakes (thread) WHERE started_at IS NULL;";

// it: upgrades a v14 database in place: every wake row kept with its id, key and session, the resume rule accepted
#[test]
fn upgrades_a_v14_database_in_place_every_wake_row_kept_with_its_id_key_and_session_the_resume_rule_accepted()
 {
    let (_fresh_dir, fresh) = fresh_file();
    let dir = temp_dir();
    let path = db_path(&dir);
    let before = open(&path);
    let (run, _) = before.begin_run(1).expect("run");
    record(&before, "t1");
    before
        .set_thread_state("t1", ThreadState::Sleeping, &no_fields())
        .expect("state");
    before
        .begin_session(
            "s1",
            run.id,
            "claude",
            Some(&pane("t1", "/d/t1", Some("t1"))),
            None,
            None,
            None,
        )
        .expect("s1");
    let done = before
        .record_wakes(
            "t1",
            &[NewWake {
                head: None,
                cause: None,
                ..wake("t1:checks-failed:a", WakeRuleName::ChecksFailed, "lint")
            }],
        )
        .expect("wakes");
    before
        .finish_wake("t1", &[done[0].id], &[], "s1", ThreadState::Working)
        .expect("finish");
    before
        .set_thread_state("t1", ThreadState::Sleeping, &no_fields())
        .expect("state");
    before
        .record_wakes(
            "t1",
            &[wake(
                "t1:review-commented:r1",
                WakeRuleName::ReviewCommented,
                "x",
            )],
        )
        .expect("wakes");
    let rows = |path: &Path| dump(path, "SELECT * FROM wakes ORDER BY id");
    let kept = rows(&path);
    before.close().expect("close");
    downgrade(
        &path,
        &format!(
            "ALTER TABLE wakes DROP COLUMN cause;
    CREATE TABLE wakes_v14 (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        key TEXT NOT NULL UNIQUE,
        thread TEXT NOT NULL REFERENCES threads(id),
        rule TEXT NOT NULL CHECK (rule IN ('checks-failed', 'review-commented', 'question-answered')),
        event TEXT NOT NULL,
        question_id TEXT REFERENCES questions(id),
        created_at TEXT NOT NULL,
        session_id TEXT REFERENCES sessions(id),
        started_at TEXT
    );
    INSERT INTO wakes_v14 SELECT * FROM wakes;
    DROP TABLE wakes;
    ALTER TABLE wakes_v14 RENAME TO wakes;
    {WAKES_V14_V15_TAIL}
    {V19_UNDO_COLUMNS};
    PRAGMA user_version = 14"
        ),
    );
    let storage = open(&path);
    assert_eq!(
        storage.settings().expect("settings").schema_version,
        SCHEMA_VERSION
    );
    assert_eq!(rows(&path), kept);
    assert_eq!(kept.len(), 2);
    assert_eq!(kept[0][7], rusqlite::types::Value::Text("s1".to_string()));
    assert!(matches!(kept[0][8], rusqlite::types::Value::Text(_)));
    assert!(
        storage
            .record_wakes(
                "t1",
                &[wake(
                    "t1:review-commented:r1",
                    WakeRuleName::ReviewCommented,
                    "x"
                )]
            )
            .expect("wakes")
            .is_empty()
    );
    let resumed = storage
        .record_wakes(
            "t1",
            &[wake("t1:resumed:s1", WakeRuleName::Resumed, "paused")],
        )
        .expect("wakes");
    let max = kept
        .iter()
        .map(|row| match row[0] {
            rusqlite::types::Value::Integer(id) => id,
            _ => 0,
        })
        .max()
        .expect("max");
    assert!(resumed[0].id > max);
    let rules: Vec<WakeRuleName> = storage
        .pending_wakes("t1")
        .expect("pending")
        .into_iter()
        .map(|w| w.rule)
        .collect();
    assert_eq!(
        rules,
        vec![WakeRuleName::ReviewCommented, WakeRuleName::Resumed]
    );
    storage.close().expect("close");
    assert_eq!(wakes_schema(&path), wakes_schema(&fresh));
    assert!(
        wakes_schema(&path)
            .iter()
            .any(|row| row[1] == rusqlite::types::Value::Text("wakes_pending".to_string()))
    );
}

// it: upgrades a v15 database in place: every wake row kept, the rotation rule accepted
#[test]
fn upgrades_a_v15_database_in_place_every_wake_row_kept_the_rotation_rule_accepted() {
    let (_fresh_dir, fresh) = fresh_file();
    let dir = temp_dir();
    let path = db_path(&dir);
    let before = open(&path);
    record(&before, "t1");
    before
        .record_wakes(
            "t1",
            &[wake("t1:resumed:s0", WakeRuleName::Resumed, "paused")],
        )
        .expect("wakes");
    before.close().expect("close");
    let rows = |path: &Path| dump(path, "SELECT * FROM wakes ORDER BY id");
    let kept = rows(&path);
    downgrade(
        &path,
        &format!(
            "ALTER TABLE wakes DROP COLUMN cause;
    CREATE TABLE wakes_v15 (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        key TEXT NOT NULL UNIQUE,
        thread TEXT NOT NULL REFERENCES threads(id),
        rule TEXT NOT NULL CHECK (rule IN ('checks-failed', 'review-commented', 'question-answered', 'resumed')),
        event TEXT NOT NULL,
        question_id TEXT REFERENCES questions(id),
        created_at TEXT NOT NULL,
        session_id TEXT REFERENCES sessions(id),
        started_at TEXT
    );
    INSERT INTO wakes_v15 SELECT * FROM wakes;
    DROP TABLE wakes;
    ALTER TABLE wakes_v15 RENAME TO wakes;
    {WAKES_V14_V15_TAIL}
    {V19_UNDO_COLUMNS};
    PRAGMA user_version = 15"
        ),
    );
    let storage = open(&path);
    assert_eq!(
        storage.settings().expect("settings").schema_version,
        SCHEMA_VERSION
    );
    assert_eq!(rows(&path), kept);
    let rotated = storage
        .record_wakes(
            "t1",
            &[wake("t1:rotated:s0:1", WakeRuleName::Rotated, "over")],
        )
        .expect("wakes");
    assert_eq!(rotated.len(), 1);
    assert_eq!(rotated[0].rule, WakeRuleName::Rotated);
    storage.close().expect("close");
    assert_eq!(wakes_schema(&path), wakes_schema(&fresh));
}

// it: upgrades a v16 database in place: threads kept with no resolution
#[test]
fn upgrades_a_v16_database_in_place_threads_kept_with_no_resolution() {
    let (_fresh_dir, fresh) = fresh_file();
    let dir = temp_dir();
    let path = db_path(&dir);
    let before = open(&path);
    record(&before, "t1");
    before.close().expect("close");
    downgrade(
        &path,
        &format!(
            "DROP INDEX wakes_rule; ALTER TABLE wakes DROP COLUMN cause; {V19_UNDO_COLUMNS}; PRAGMA user_version = 16"
        ),
    );
    let storage = open(&path);
    assert_eq!(
        storage.settings().expect("settings").schema_version,
        SCHEMA_VERSION
    );
    let t1 = thread_of(&storage, "t1");
    assert_eq!(t1.state, ThreadState::Starting);
    assert_eq!(
        (t1.resolution, t1.resolved_at, t1.resolved_head, t1.kept),
        (None, None, None, None)
    );
    storage.close().expect("close");
    assert_eq!(threads_schema(&path), threads_schema(&fresh));
}

// it: upgrades a v17 database in place: threads of kind thread, a discussion recorded after
#[test]
fn upgrades_a_v17_database_in_place_threads_of_kind_thread_a_discussion_recorded_after() {
    let (_fresh_dir, fresh) = fresh_file();
    let dir = temp_dir();
    let path = db_path(&dir);
    let before = open(&path);
    record(&before, "t1");
    before.close().expect("close");
    downgrade(
        &path,
        "DROP INDEX wakes_rule; ALTER TABLE wakes DROP COLUMN cause; ALTER TABLE threads DROP COLUMN kind; ALTER TABLE threads DROP COLUMN checks_passed_at; ALTER TABLE threads DROP COLUMN parent; ALTER TABLE threads DROP COLUMN model; ALTER TABLE threads DROP COLUMN effort; ALTER TABLE threads DROP COLUMN pr_ready; PRAGMA user_version = 17",
    );
    let storage = open(&path);
    assert_eq!(
        storage.settings().expect("settings").schema_version,
        SCHEMA_VERSION
    );
    let t1 = thread_of(&storage, "t1");
    assert_eq!(
        (t1.state, t1.kind),
        (ThreadState::Starting, ThreadKind::Thread)
    );
    let talk = storage
        .record_thread(&NewThread {
            slug: "talk".to_string(),
            dir: "/d/discussions/t2".to_string(),
            task: "talk".to_string(),
            kind: Some(ThreadKind::Discussion),
            ..new_thread("t2")
        })
        .expect("record");
    assert_eq!(talk.kind, ThreadKind::Discussion);
    storage.close().expect("close");
    assert_eq!(threads_schema(&path), threads_schema(&fresh));
}

// it: upgrades a v18 database in place: wakes with no cause, threads with no checks pass
#[test]
fn upgrades_a_v18_database_in_place_wakes_with_no_cause_threads_with_no_checks_pass() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let before = open(&path);
    record(&before, "t1");
    before
        .record_wakes(
            "t1",
            &[wake("k1", WakeRuleName::ChecksFailed, "checks failed")],
        )
        .expect("wakes");
    before.close().expect("close");
    downgrade(
        &path,
        "DROP INDEX wakes_rule; ALTER TABLE wakes DROP COLUMN cause; ALTER TABLE threads DROP COLUMN checks_passed_at; ALTER TABLE threads DROP COLUMN parent; ALTER TABLE threads DROP COLUMN model; ALTER TABLE threads DROP COLUMN effort; ALTER TABLE threads DROP COLUMN pr_ready; PRAGMA user_version = 18",
    );
    let storage = open(&path);
    assert_eq!(
        storage.settings().expect("settings").schema_version,
        SCHEMA_VERSION
    );
    assert_eq!(thread_of(&storage, "t1").checks_passed_at, None);
    let k1 = storage.wake("k1").expect("wake").expect("row");
    assert_eq!((k1.key.as_str(), k1.cause), ("k1", None));
    storage.close().expect("close");
}

// it: upgrades a v19 database in place: threads with no parent, model, effort or ready head
#[test]
fn upgrades_a_v19_database_in_place_threads_with_no_parent_model_effort_or_ready_head() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let before = open(&path);
    record(&before, "t1");
    before.close().expect("close");
    downgrade(
        &path,
        "ALTER TABLE threads DROP COLUMN parent; ALTER TABLE threads DROP COLUMN model; ALTER TABLE threads DROP COLUMN effort; ALTER TABLE threads DROP COLUMN pr_ready; PRAGMA user_version = 19",
    );
    let storage = open(&path);
    assert_eq!(
        storage.settings().expect("settings").schema_version,
        SCHEMA_VERSION
    );
    let t1 = thread_of(&storage, "t1");
    assert_eq!(t1.task, "do it");
    assert_eq!(
        (t1.parent, t1.model, t1.effort, t1.pr_ready),
        (None, None, None, None)
    );
    storage.close().expect("close");
}

// it: upgrades a v24 database in place: its questions are for the owner
#[test]
fn upgrades_a_v24_database_in_place_its_questions_are_for_the_owner() {
    let (dir, before) = opened_asks();
    before.record_question(&question("q1")).expect("question");
    before.close().expect("close");
    let path = db_path(&dir);
    raw(&path)
        .execute_batch(&format!(
            "{UNDO_V30}; {UNDO_V28}; {UNDO_V27}; {UNDO_V26}; {UNDO_V25}; PRAGMA user_version = 24"
        ))
        .expect("downgrade");
    let storage = open(&path);
    assert_eq!(
        storage.settings().expect("settings").schema_version,
        SCHEMA_VERSION
    );
    let q1 = storage.question("q1").expect("read").expect("q1");
    assert_eq!((q1.text.as_str(), q1.coordinator), ("Ship it?", false));
    storage.close().expect("close");
}

#[test]
fn upgrades_a_populated_v26_database_keeping_every_wake_column() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let v26 = raw(&path);
    for migration in &MIGRATIONS[..26] {
        v26.execute_batch(migration).expect("migration");
    }
    v26.execute_batch(
        "INSERT INTO daemon_runs (pid, started_at) VALUES (1, '2026-10-26T00:00:00.000Z');
        INSERT INTO threads (id, project, slug, dir, task, state, created_by, created_at, updated_at, model, effort) VALUES ('t', 'p1', 'part', '/d', 'task', 'working', 'owner', '2026-10-26T00:00:00.000Z', '2026-10-26T00:00:00.000Z', 'sonnet', 'high');
        INSERT INTO sessions (id, run_id, kind, harness, started_at, thread) VALUES ('s1', 1, 'pane', 'claude', '2026-10-26T00:00:00.000Z', 't');
        INSERT INTO questions (id, from_thread, chain, digest, text, options, status, created_at) VALUES ('q1', 't', 't', 'd', 'Which?', '[]', 'answered', '2026-10-26T00:00:01.000Z');
        INSERT INTO wakes (key, thread, rule, event, question_id, created_at, session_id, started_at, cause) VALUES ('k1', 't', 'question-answered', 'answered', 'q1', '2026-10-26T00:00:02.000Z', 's1', '2026-10-26T00:00:03.000Z', 'owner');
        PRAGMA user_version = 26;",
    )
    .expect("seed v26");
    let columns = "SELECT id, key, thread, rule, event, question_id, created_at, session_id, started_at, cause FROM wakes";
    type Wake = (
        i64,
        String,
        String,
        String,
        String,
        Option<String>,
        String,
        Option<String>,
        Option<String>,
        Option<String>,
    );
    let read = |db: &Connection| -> Wake {
        db.query_row(columns, [], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
                row.get(6)?,
                row.get(7)?,
                row.get(8)?,
                row.get(9)?,
            ))
        })
        .expect("wake")
    };
    let before = read(&v26);
    drop(v26);
    let storage = open(&path);
    assert_eq!(
        storage.settings().expect("settings").schema_version,
        SCHEMA_VERSION
    );
    let thread = storage.thread("t").expect("thread").expect("row");
    assert_eq!(thread.model.as_deref(), Some("sonnet"));
    assert_eq!(thread.effort.as_deref(), Some("high"));
    assert_eq!(
        (thread.harness, thread.step, thread.handover_from),
        (None, None, None)
    );
    storage
        .record_wakes("t", &[wake("k2", WakeRuleName::Handover, "handed over")])
        .expect("record handover wake");
    storage.close().expect("close");
    assert_eq!(read(&raw(&path)), before);
}

// it: upgrades a v28 database in place: it keeps its wakes and accepts a checks-passed wake
#[test]
fn upgrades_a_v28_database_in_place_it_keeps_its_wakes_and_accepts_a_checks_passed_wake() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let storage = open(&path);
    record(&storage, "t1");
    storage
        .record_wakes("t1", &[wake("k1", WakeRuleName::Handover, "handed over")])
        .expect("record");
    storage.close().expect("close");
    raw(&path)
        .execute_batch(&format!(
            "{UNDO_V30}; CREATE TABLE wakes_v28 (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                key TEXT NOT NULL UNIQUE,
                thread TEXT NOT NULL REFERENCES threads(id),
                rule TEXT NOT NULL CHECK (rule IN ('checks-failed', 'review-commented', 'question-answered', 'resumed', 'rotated', 'worker', 'asked', 'handover')),
                event TEXT NOT NULL,
                question_id TEXT REFERENCES questions(id),
                created_at TEXT NOT NULL,
                session_id TEXT REFERENCES sessions(id),
                started_at TEXT,
                cause TEXT
            );
            INSERT INTO wakes_v28 SELECT * FROM wakes;
            DROP TABLE wakes;
            ALTER TABLE wakes_v28 RENAME TO wakes;
            CREATE INDEX wakes_pending ON wakes (thread) WHERE started_at IS NULL;
            CREATE INDEX wakes_rule ON wakes (thread, rule, created_at);
            PRAGMA user_version = 28;"
        ))
        .expect("downgrade");
    let storage = open(&path);
    assert_eq!(
        storage.settings().expect("settings").schema_version,
        SCHEMA_VERSION
    );
    storage
        .record_wakes(
            "t1",
            &[wake("k2", WakeRuleName::ChecksPassed, "checks passed")],
        )
        .expect("record checks-passed");
    let rules: Vec<WakeRuleName> = storage
        .pending_wakes("t1")
        .expect("pending")
        .iter()
        .map(|wake| wake.rule)
        .collect();
    assert_eq!(
        rules,
        vec![WakeRuleName::Handover, WakeRuleName::ChecksPassed]
    );
    storage.close().expect("close");
}

// it: upgrades a v25 database in place: its sessions have no handoff note asked
#[test]
fn upgrades_a_v25_database_in_place_its_sessions_have_no_handoff_note_asked() {
    let (dir, before) = opened_asks();
    before.close().expect("close");
    let path = db_path(&dir);
    raw(&path)
        .execute_batch(&format!(
            "{UNDO_V30}; {UNDO_V28}; {UNDO_V27}; {UNDO_V26}; PRAGMA user_version = 25"
        ))
        .expect("downgrade");
    let storage = open(&path);
    assert_eq!(
        storage.settings().expect("settings").schema_version,
        SCHEMA_VERSION
    );
    assert!(storage.session("s1").expect("read").is_some());
    storage
        .set_handoff_ask("s1", "2026-10-26T00:00:00.000Z", 1)
        .expect("set");
    storage.clear_handoff_ask("s1").expect("clear");
    let columns: (Option<String>, Option<i64>) = raw(&path)
        .query_row(
            "SELECT handoff_asked_at, handoff_tokens FROM sessions WHERE id = 's2'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("columns");
    assert_eq!(columns, (None, None));
    storage.close().expect("close");
}

// it: lists the open sessions of a thread with a handoff note asked until it is cleared or the session ends
#[test]
fn lists_the_open_sessions_of_a_thread_with_a_handoff_note_asked_until_it_is_cleared_or_ends() {
    let dir = temp_dir();
    let storage = open(&db_path(&dir));
    let (run, _) = storage.begin_run(1).expect("begin run");
    for id in ["s1", "s2"] {
        storage
            .begin_session(
                id,
                run.id,
                "claude",
                Some(&PaneFields {
                    agent_name: "t1".into(),
                    cwd: "/d/t1".into(),
                    thread: Some("t1".into()),
                }),
                None,
                None,
                None,
            )
            .expect("session");
    }
    assert!(storage.handoff_asks().expect("asks").is_empty());
    storage
        .set_handoff_ask("s1", "2026-10-26T00:00:00.000Z", 160_000)
        .expect("set");
    storage
        .set_handoff_ask("s2", "2026-10-26T00:01:00.000Z", 170_000)
        .expect("set");
    let asks = storage.handoff_asks().expect("asks");
    let seen: Vec<_> = asks
        .iter()
        .map(|ask| (ask.session.as_str(), ask.asked_at.as_str(), ask.tokens))
        .collect();
    assert_eq!(
        seen,
        vec![
            ("s1", "2026-10-26T00:00:00.000Z", 160_000),
            ("s2", "2026-10-26T00:01:00.000Z", 170_000)
        ]
    );
    assert_eq!(asks[0].thread, "t1");
    storage.clear_handoff_ask("s1").expect("clear");
    storage
        .end_session(
            "s2",
            &SessionEnd {
                outcome: SessionOutcome::Ok,
                exit_code: Some(0),
                tokens: None,
            },
        )
        .expect("end");
    assert!(storage.handoff_asks().expect("asks").is_empty());
    storage.close().expect("close");
}

// it: records a child's parent, model and effort, counts its open children and keeps a ready head
#[test]
fn records_a_childs_parent_model_and_effort_counts_its_open_children_and_keeps_a_ready_head() {
    let dir = temp_dir();
    let storage = open(&db_path(&dir));
    let thread = |id: &str, parent: Option<&str>| {
        storage
            .record_thread(&NewThread {
                parent: parent.map(str::to_string),
                model: parent.map(|_| "opus".to_string()),
                effort: parent.map(|_| "high".to_string()),
                harness: None,
                profile: None,
                done_when: None,
                ..new_thread(id)
            })
            .expect("record")
    };
    let t1 = thread("t1", None);
    assert_eq!((t1.parent, t1.model), (None, None));
    let c1 = thread("c1", Some("t1"));
    assert_eq!(
        (
            c1.parent.as_deref(),
            c1.model.as_deref(),
            c1.effort.as_deref()
        ),
        (Some("t1"), Some("opus"), Some("high"))
    );
    thread("c2", Some("t1"));
    thread("c3", Some("t1"));
    assert_eq!(storage.open_children("t1").expect("children"), 3);
    assert_eq!(storage.open_children("c1").expect("children"), 0);
    storage
        .set_thread_state(
            "c2",
            ThreadState::Failed,
            &ThreadFields {
                session_id: None,
                error: some("x"),
            },
        )
        .expect("state");
    assert_eq!(storage.open_children("t1").expect("children"), 2);
    let (run, _) = storage.begin_run(1).expect("run");
    storage
        .begin_session(
            "s3",
            run.id,
            "claude",
            Some(&pane("c3", "/d/c3", Some("c3"))),
            None,
            None,
            None,
        )
        .expect("s3");
    storage
        .set_thread_state(
            "c3",
            ThreadState::Failed,
            &ThreadFields {
                session_id: None,
                error: some("x"),
            },
        )
        .expect("state");
    assert_eq!(storage.open_children("t1").expect("children"), 2);
    storage
        .end_session(
            "s3",
            &SessionEnd {
                outcome: SessionOutcome::Ok,
                exit_code: Some(0),
                tokens: None,
            },
        )
        .expect("end");
    assert_eq!(storage.open_children("t1").expect("children"), 1);
    storage.set_thread_ready("c1", Some("abc")).expect("ready");
    assert_eq!(thread_of(&storage, "c1").pr_ready.as_deref(), Some("abc"));
    storage.set_thread_ready("c1", None).expect("ready");
    assert_eq!(thread_of(&storage, "c1").pr_ready, None);
    storage.close().expect("close");
}

// it: reads a handoff's cause from all its wakes, before or after the cutoff
#[test]
fn reads_a_handoffs_cause_from_all_its_wakes_before_or_after_the_cutoff() {
    let dir = temp_dir();
    let storage = open(&db_path(&dir));
    record(&storage, "t1");
    let caused = |key: &str, cause: &str| NewWake {
        head: None,
        cause: Some(cause.to_string()),
        ..wake(key, WakeRuleName::ReviewCommented, "e")
    };
    storage
        .record_wakes(
            "t1",
            &[caused("bob", "by bob"), caused("alice", "by alice")],
        )
        .expect("wakes");
    let conn = raw(&db_path(&dir));
    for (key, created) in [
        ("bob", "2026-01-01T00:00:00.000Z"),
        ("alice", "2026-01-03T00:00:00.000Z"),
    ] {
        conn.execute(
            "UPDATE wakes SET created_at = ?1, started_at = '2026-01-04T00:00:00.000Z' WHERE key = ?2",
            rusqlite::params![created, key],
        )
        .expect("stamp");
    }
    let read = |since| {
        storage
            .cause_deliveries("t1", WakeRuleName::ReviewCommented, since, 5)
            .expect("deliveries")
    };
    let mixed = vec![WakeDelivery {
        key: "alice".to_string(),
        cause: None,
        started_at: Some("2026-01-04T00:00:00.000Z".to_string()),
        head: None,
    }];
    assert_eq!(read(None), mixed);
    // The cutoff falls between the two wakes: the handoff still holds Bob's.
    assert_eq!(read(Some("2026-01-02T00:00:00.000Z")), mixed);
    assert!(read(Some("2026-01-05T00:00:00.000Z")).is_empty());
}

// it: marks passing checks on a PR write, reads the wakes of a rule and another cause, and keeps breaker questions out of the thread's own
#[test]
fn marks_passing_checks_on_a_pr_write_reads_the_wakes_of_a_rule_and_another_cause_and_keeps_breaker_questions_out_of_the_threads_own()
 {
    let dir = temp_dir();
    let storage = open(&db_path(&dir));
    record(&storage, "t1");
    let pr = |state, waiting: Option<&str>| ThreadPr {
        number: 7,
        url: "u".to_string(),
        state,
        waiting: waiting.map(str::to_string),
    };
    let passed_at = |value: ThreadPr| {
        storage
            .set_thread_pr("t1", Some(&value))
            .expect("pr")
            .checks_passed_at
    };
    assert_eq!(passed_at(pr(PrState::Open, Some("checks failed"))), None);
    assert_eq!(passed_at(pr(PrState::Open, Some("checks running"))), None);
    assert_eq!(passed_at(pr(PrState::Merged, None)), None);
    assert_eq!(
        storage
            .set_thread_pr("t1", None)
            .expect("pr")
            .checks_passed_at,
        None
    );
    let passed = passed_at(pr(PrState::Open, Some("review requested")));
    assert!(passed.is_some());
    assert_eq!(passed_at(pr(PrState::Open, Some("checks failed"))), passed);
    assert_eq!(storage.wake("k1").expect("wake"), None);
    let caused = |key: &str, rule, cause: Option<&str>| NewWake {
        head: None,
        cause: cause.map(str::to_string),
        ..wake(key, rule, "e")
    };
    storage
        .record_wakes(
            "t1",
            &[
                caused("k1", WakeRuleName::ChecksFailed, Some("lint")),
                caused("k2", WakeRuleName::ReviewCommented, Some("by bob")),
                caused("k3", WakeRuleName::ChecksFailed, Some("lint")),
                caused("k4", WakeRuleName::QuestionAnswered, None),
            ],
        )
        .expect("wakes");
    let k1 = storage.wake("k1").expect("wake").expect("row");
    assert_eq!(
        (k1.rule, k1.cause.as_deref()),
        (WakeRuleName::ChecksFailed, Some("lint"))
    );
    assert_eq!(storage.wake("k4").expect("wake").expect("row").cause, None);
    assert_eq!(
        wake_keys(
            &storage
                .cause_wakes("t1", WakeRuleName::ChecksFailed, None, 5)
                .expect("cause")
        ),
        vec!["k3", "k1"]
    );
    assert_eq!(
        wake_keys(
            &storage
                .cause_wakes("t1", WakeRuleName::ChecksFailed, None, 1)
                .expect("cause")
        ),
        vec!["k3"]
    );
    assert!(
        storage
            .cause_wakes(
                "t1",
                WakeRuleName::ChecksFailed,
                Some("2999-01-01T00:00:00.000Z"),
                5
            )
            .expect("cause")
            .is_empty()
    );
    assert!(
        storage
            .cause_wakes("t2", WakeRuleName::ChecksFailed, None, 5)
            .expect("cause")
            .is_empty()
    );
    let delivery = |key: &str, cause: Option<&str>| WakeDelivery {
        key: key.to_string(),
        cause: cause.map(str::to_string),
        started_at: None,
        head: None,
    };
    assert_eq!(
        storage
            .cause_deliveries("t1", WakeRuleName::ChecksFailed, None, 5)
            .expect("deliveries"),
        vec![delivery("k3", Some("lint"))]
    );
    storage
        .record_wakes(
            "t1",
            &[caused(
                "k6",
                WakeRuleName::ReviewCommented,
                Some("by carol"),
            )],
        )
        .expect("wakes");
    assert_eq!(
        storage
            .cause_deliveries("t1", WakeRuleName::ReviewCommented, None, 5)
            .expect("deliveries"),
        vec![delivery("k6", None)]
    );
    let ask = |id: &str, chain: &str, at: &str| {
        storage
            .record_question(&NewQuestion {
                id: id.to_string(),
                from: QuestionFrom::Thread("t1".to_string()),
                project: some("p1"),
                chain: chain.to_string(),
                digest: id.to_string(),
                session_id: None,
                text: "?".to_string(),
                options: vec![QuestionOption {
                    key: "continue".to_string(),
                    label: "Continue".to_string(),
                }],
                created_at: at.to_string(),
            })
            .expect("record");
    };
    ask(
        "b1",
        "breaker:checks-failed:lint",
        "2026-10-16T00:00:01.000Z",
    );
    assert_eq!(storage.open_thread_question("t1").expect("open"), None);
    assert!(
        storage
            .questions_from_thread("t1", 10)
            .expect("from")
            .is_empty()
    );
    assert_eq!(
        storage
            .latest_question(
                &QuestionFrom::Thread("t1".to_string()),
                "breaker:checks-failed:lint"
            )
            .expect("latest")
            .map(|q| q.id)
            .as_deref(),
        Some("b1")
    );
    assert_eq!(
        question_ids(&storage.open_questions(Some("p1"), 10).expect("open")),
        vec!["b1"]
    );
    storage
        .answer_question(
            "b1",
            &QuestionAnswer {
                key: some("continue"),
                text: None,
                at: "2026-10-16T00:00:02.000Z".to_string(),
            },
        )
        .expect("answer");
    assert!(!storage.waiting_answer("t1").expect("waiting"));
    assert!(
        storage
            .undelivered_answers()
            .expect("undelivered")
            .is_empty()
    );
    ask("q1", "t1", "2026-10-16T00:00:03.000Z");
    assert_eq!(
        storage.open_thread_question("t1").expect("open").as_deref(),
        Some("q1")
    );
    assert_eq!(
        question_ids(&storage.questions_from_thread("t1", 10).expect("from")),
        vec!["q1"]
    );
    storage.close().expect("close");
}

// it: resolves a thread once with its open questions withdrawn, lists it while something is kept, and updates what is kept
#[test]
fn resolves_a_thread_once_with_its_open_questions_withdrawn_lists_it_while_something_is_kept_and_updates_what_is_kept()
 {
    let dir = temp_dir();
    let storage = open(&db_path(&dir));
    let (run, _) = storage.begin_run(1).expect("run");
    for id in ["t1", "t2", "t3"] {
        record(&storage, id);
    }
    storage
        .begin_session(
            "s1",
            run.id,
            "codex",
            Some(&pane("t1", "/d/t1", Some("t1"))),
            None,
            None,
            None,
        )
        .expect("s1");
    storage
        .set_thread_state(
            "t1",
            ThreadState::Failed,
            &ThreadFields {
                session_id: some("s1"),
                error: some("boom"),
            },
        )
        .expect("state");
    storage
        .set_thread_state("t2", ThreadState::Sleeping, &no_fields())
        .expect("state");
    let question = |id: &str, thread: &str| {
        storage
            .record_question(&NewQuestion {
                id: id.to_string(),
                from: QuestionFrom::Thread(thread.to_string()),
                project: some("p1"),
                chain: thread.to_string(),
                digest: id.to_string(),
                session_id: None,
                text: "Which?".to_string(),
                options: vec![],
                created_at: now_iso(),
            })
            .expect("question");
    };
    question("q1", "t1");
    question("q2", "t2");
    question("q3", "t1");
    storage
        .answer_question(
            "q3",
            &QuestionAnswer {
                key: None,
                text: some("This"),
                at: now_iso(),
            },
        )
        .expect("answer");
    let resolve = |kept: Option<&str>| Resolved {
        resolution: ThreadResolution::Merged,
        head: some("abc"),
        kept: kept.map(str::to_string),
    };
    assert_eq!(
        storage
            .resolve_thread("t3", &resolve(None))
            .expect("resolve"),
        None
    );
    assert_eq!(
        storage
            .resolve_thread("t9", &resolve(None))
            .expect("resolve"),
        None
    );
    let t1 = storage
        .resolve_thread("t1", &resolve(Some("worktree kept: x")))
        .expect("resolve")
        .expect("resolved");
    assert_eq!(t1.state, ThreadState::Resolved);
    assert_eq!((t1.error.clone(), t1.session_id.clone()), (None, None));
    assert_eq!(t1.resolution, Some(ThreadResolution::Merged));
    assert_eq!(t1.resolved_head.as_deref(), Some("abc"));
    assert_eq!(t1.kept.as_deref(), Some("worktree kept: x"));
    assert!(thread_of(&storage, "t1").resolved_at.is_some());
    assert_eq!(
        storage
            .resolve_thread("t1", &resolve(None))
            .expect("resolve"),
        None
    );
    let status = |id: &str| storage.question(id).expect("question").expect("row").status;
    assert_eq!(status("q1"), QuestionStatus::Withdrawn);
    assert_eq!(status("q2"), QuestionStatus::Open);
    assert_eq!(status("q3"), QuestionStatus::Answered);
    let t2 = storage
        .resolve_thread(
            "t2",
            &Resolved {
                resolution: ThreadResolution::Owner,
                head: None,
                kept: None,
            },
        )
        .expect("resolve")
        .expect("resolved");
    assert_eq!(
        (t2.resolution, t2.resolved_head, t2.kept),
        (Some(ThreadResolution::Owner), None, None)
    );
    assert_eq!(
        thread_ids(&storage.live_threads(None, 10).expect("live").items),
        vec!["t3", "t1"]
    );
    let kept = storage.kept_threads(10).expect("kept");
    assert_eq!(
        (thread_ids(&kept.items), kept.total),
        (vec!["t1".to_string()], 1)
    );
    assert_eq!(
        storage.set_thread_kept("t3", Some("x")).expect("kept"),
        None
    );
    assert_eq!(
        storage
            .set_thread_kept("t1", None)
            .expect("kept")
            .expect("row")
            .kept,
        None
    );
    let kept = storage.kept_threads(10).expect("kept");
    assert_eq!((kept.items.len(), kept.total), (0, 0));
    assert_eq!(
        thread_ids(&storage.live_threads(None, 10).expect("live").items),
        vec!["t3"]
    );
    storage.close().expect("close");
}

// it: stamps a wake's session at its insert, lists the working threads and reads a session's latest rotation
#[test]
fn stamps_a_wakes_session_at_its_insert_lists_the_working_threads_and_reads_a_sessions_latest_rotation()
 {
    let dir = temp_dir();
    let storage = open(&db_path(&dir));
    let (run, _) = storage.begin_run(1).expect("run");
    for id in ["t1", "t2", "t3"] {
        record(&storage, id);
    }
    storage
        .set_thread_state("t2", ThreadState::Working, &no_fields())
        .expect("state");
    storage
        .set_thread_state("t1", ThreadState::Working, &no_fields())
        .expect("state");
    storage
        .set_thread_state("t3", ThreadState::Sleeping, &no_fields())
        .expect("state");
    assert_eq!(
        thread_ids(&storage.working_threads().expect("working")),
        vec!["t1", "t2"]
    );
    for id in ["s1", "s2"] {
        storage
            .begin_session(
                id,
                run.id,
                "claude",
                Some(&pane("t1", "/d/t1", Some("t1"))),
                None,
                None,
                None,
            )
            .expect("session");
    }
    assert_eq!(storage.rotated_at("t1", "s1").expect("rotated"), None);
    let stamped = |key: &str, rule, event: &str, session: &str| NewWake {
        head: None,
        session_id: some(session),
        ..wake(key, rule, event)
    };
    let first = storage
        .record_wakes(
            "t1",
            &[stamped("t1:rotated:s1:1", WakeRuleName::Rotated, "a", "s1")],
        )
        .expect("wakes");
    assert_eq!(first[0].session_id.as_deref(), Some("s1"));
    storage
        .record_wakes(
            "t1",
            &[
                stamped("t1:checks-failed:x", WakeRuleName::ChecksFailed, "b", "s1"),
                stamped("t1:rotated:s2:1", WakeRuleName::Rotated, "c", "s2"),
            ],
        )
        .expect("wakes");
    assert_eq!(
        storage.rotated_at("t1", "s1").expect("rotated"),
        Some(first[0].created_at.clone())
    );
    assert_eq!(storage.rotated_at("t2", "s1").expect("rotated"), None);
    storage.close().expect("close");
    assert!(err_text(storage.rotated_at("t1", "s1")).starts_with("storage: read rotation time: "));
    assert!(err_text(storage.working_threads()).starts_with("storage: read working threads: "));
}

// it: puts an interrupted working or blocked thread to sleep with its resume wake in one write, once
#[test]
fn puts_an_interrupted_working_or_blocked_thread_to_sleep_with_its_resume_wake_in_one_write_once() {
    let dir = temp_dir();
    let storage = open(&db_path(&dir));
    for id in ["t1", "t2", "t3"] {
        record(&storage, id);
    }
    storage
        .set_thread_state("t1", ThreadState::Working, &no_fields())
        .expect("state");
    storage
        .set_thread_state("t2", ThreadState::Blocked, &no_fields())
        .expect("state");
    storage
        .set_thread_state(
            "t3",
            ThreadState::Failed,
            &ThreadFields {
                session_id: None,
                error: some("x"),
            },
        )
        .expect("state");
    let resume = |id: &str| wake(&format!("{id}:resumed:s"), WakeRuleName::Resumed, "paused");
    assert!(
        storage
            .sleep_interrupted("t1", &resume("t1"))
            .expect("sleep")
    );
    let slept = thread_of(&storage, "t1");
    assert_eq!(slept.state, ThreadState::Sleeping);
    assert_eq!(slept.slept_at, Some(slept.updated_at.clone()));
    let pending = storage.pending_wakes("t1").expect("pending");
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].key, "t1:resumed:s");
    assert_eq!(pending[0].rule, WakeRuleName::Resumed);
    assert_eq!(pending[0].event, "paused");
    assert_eq!(pending[0].question_id, None);
    assert!(
        !storage
            .sleep_interrupted(
                "t1",
                &NewWake {
                    head: None,
                    key: "again".to_string(),
                    ..resume("t1")
                },
            )
            .expect("sleep")
    );
    assert_eq!(storage.pending_wakes("t1").expect("pending").len(), 1);
    assert!(
        storage
            .sleep_interrupted("t2", &resume("t2"))
            .expect("sleep")
    );
    assert_eq!(thread_of(&storage, "t2").state, ThreadState::Sleeping);
    assert!(
        !storage
            .sleep_interrupted("t3", &resume("t3"))
            .expect("sleep")
    );
    assert_eq!(thread_of(&storage, "t3").state, ThreadState::Failed);
    assert!(storage.pending_wakes("t3").expect("pending").is_empty());
    assert!(
        !storage
            .sleep_interrupted("nope", &resume("nope"))
            .expect("sleep")
    );
    storage.close().expect("close");
    assert!(
        err_text(storage.sleep_interrupted("t1", &resume("t1")))
            .starts_with("storage: sleep interrupted thread: ")
    );
}

// it: records a thread's wakes once per key, lists the waking threads, stamps their session and finishes them
#[test]
fn inserting_review_wakes_keeps_the_first_head_on_duplicate_delivery() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let storage = open(&path);
    record(&storage, "t");
    let mut change = wake(
        "t:review-commented:r",
        WakeRuleName::ReviewCommented,
        "feedback",
    );
    for head in ["first", "second"] {
        change.head = some(head);
        storage
            .record_wakes("t", std::slice::from_ref(&change))
            .unwrap();
    }
    let head: String = raw(&path)
        .query_row("SELECT head FROM wakes WHERE key=?1", [change.key], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(head, "first");
}

#[test]
fn records_a_threads_wakes_once_per_key_lists_the_waking_threads_stamps_their_session_and_finishes_them()
 {
    let dir = temp_dir();
    let path = db_path(&dir);
    let storage = open(&path);
    let (run, _) = storage.begin_run(1).expect("run");
    for id in ["t1", "t2", "t3"] {
        record(&storage, id);
    }
    assert_eq!(thread_of(&storage, "t1").slept_at, None);
    let slept = storage
        .set_thread_state("t1", ThreadState::Sleeping, &no_fields())
        .expect("state");
    assert_eq!(slept.slept_at, Some(slept.updated_at.clone()));
    raw(&path)
        .execute_batch("UPDATE threads SET slept_at = 'then' WHERE id = 't1'")
        .expect("raw");
    assert_eq!(
        storage
            .set_thread_state("t1", ThreadState::Sleeping, &no_fields())
            .expect("state")
            .slept_at
            .as_deref(),
        Some("then")
    );
    storage
        .record_question(&NewQuestion {
            id: "q1".to_string(),
            from: QuestionFrom::Thread("t1".to_string()),
            project: some("p1"),
            chain: "t1".to_string(),
            digest: "d1".to_string(),
            session_id: None,
            text: "Which?".to_string(),
            options: vec![],
            created_at: "2026-10-16T00:00:01.000Z".to_string(),
        })
        .expect("question");
    storage
        .answer_question(
            "q1",
            &QuestionAnswer {
                key: None,
                text: some("that one"),
                at: "2026-10-16T00:00:02.000Z".to_string(),
            },
        )
        .expect("answer");
    assert!(storage.waking_threads().expect("waking").is_empty());
    let first = storage
        .record_wakes(
            "t1",
            &[
                wake("t1:checks-failed:abc", WakeRuleName::ChecksFailed, "lint"),
                NewWake {
                    head: None,
                    question_id: some("q1"),
                    ..wake(
                        "t1:question-answered:q1",
                        WakeRuleName::QuestionAnswered,
                        "Which? \u{2014} that one",
                    )
                },
            ],
        )
        .expect("wakes");
    assert_eq!(first.len(), 2);
    let a = &first[0];
    assert!(a.id > 0);
    assert_eq!(
        (
            a.key.as_str(),
            a.thread.as_str(),
            a.rule,
            a.event.as_str(),
            a.cause.clone(),
            a.question_id.clone(),
            a.session_id.clone(),
            a.started_at.clone()
        ),
        (
            "t1:checks-failed:abc",
            "t1",
            WakeRuleName::ChecksFailed,
            "lint",
            None,
            None,
            None,
            None
        )
    );
    assert!(!a.created_at.is_empty());
    assert_eq!(first[1].key, "t1:question-answered:q1");
    assert_eq!(first[1].question_id.as_deref(), Some("q1"));
    let again = storage
        .record_wakes(
            "t1",
            &[
                wake("t1:checks-failed:abc", WakeRuleName::ChecksFailed, "x"),
                wake(
                    "t1:review-commented:r1",
                    WakeRuleName::ReviewCommented,
                    "review",
                ),
            ],
        )
        .expect("wakes");
    assert_eq!(wake_keys(&again), vec!["t1:review-commented:r1"]);
    storage
        .record_wakes(
            "t2",
            &[wake(
                "t2:checks-failed:abc",
                WakeRuleName::ChecksFailed,
                "lint",
            )],
        )
        .expect("wakes");
    storage
        .record_wakes(
            "t3",
            &[wake(
                "t3:checks-failed:abc",
                WakeRuleName::ChecksFailed,
                "lint",
            )],
        )
        .expect("wakes");
    storage
        .set_thread_state("t2", ThreadState::Failed, &no_fields())
        .expect("state");
    storage
        .set_thread_state("t3", ThreadState::Blocked, &no_fields())
        .expect("state");
    assert_eq!(
        thread_ids(&storage.waking_threads().expect("waking")),
        vec!["t1", "t3"]
    );
    let pairs: Vec<(String, String)> = storage
        .pending_wakes("t1")
        .expect("pending")
        .into_iter()
        .map(|w| (w.key, w.event))
        .collect();
    assert_eq!(
        pairs,
        vec![
            ("t1:checks-failed:abc".to_string(), "lint".to_string()),
            (
                "t1:question-answered:q1".to_string(),
                "Which? \u{2014} that one".to_string()
            ),
            ("t1:review-commented:r1".to_string(), "review".to_string()),
        ]
    );
    storage
        .begin_session(
            "s1",
            run.id,
            "claude",
            Some(&pane("t1", "/d/t1", Some("t1"))),
            None,
            None,
            None,
        )
        .expect("s1");
    storage.wake_session("t1", "s1").expect("wake session");
    let t1 = thread_of(&storage, "t1");
    assert_eq!(
        (t1.state, t1.session_id.as_deref()),
        (ThreadState::Sleeping, Some("s1"))
    );
    let sessions: Vec<Option<String>> = storage
        .pending_wakes("t1")
        .expect("pending")
        .into_iter()
        .map(|w| w.session_id)
        .collect();
    assert_eq!(sessions, vec![some("s1"), some("s1"), some("s1")]);
    assert_eq!(
        storage.pending_wakes("t3").expect("pending")[0].session_id,
        None
    );
    let ids: Vec<i64> = storage
        .pending_wakes("t1")
        .expect("pending")
        .iter()
        .take(2)
        .map(|w| w.id)
        .collect();
    let t3 = storage.pending_wakes("t3").expect("pending")[0].id;
    let finished = storage
        .finish_wake(
            "t1",
            &[ids[0], ids[1], t3],
            &[ids[0]],
            "s1",
            ThreadState::Working,
        )
        .expect("finish");
    assert_eq!(finished.id, "t1");
    assert_eq!(finished.state, ThreadState::Working);
    assert_eq!(finished.session_id.as_deref(), Some("s1"));
    assert_eq!(finished.error, None);
    assert!(!storage.delivered("q1").expect("delivered"));
    assert_eq!(
        wake_keys(&storage.pending_wakes("t1").expect("pending")),
        vec!["t1:review-commented:r1"]
    );
    assert_eq!(storage.pending_wakes("t3").expect("pending").len(), 1);
    assert!(
        storage
            .record_wakes(
                "t1",
                &[wake(
                    "t1:checks-failed:abc",
                    WakeRuleName::ChecksFailed,
                    "lint"
                )]
            )
            .expect("wakes")
            .is_empty()
    );
    let r1 = storage
        .record_wakes(
            "t1",
            &[NewWake {
                head: None,
                question_id: some("q1"),
                ..wake(
                    "t1:question-answered:q1b",
                    WakeRuleName::QuestionAnswered,
                    "again",
                )
            }],
        )
        .expect("wakes");
    let r1 = r1[0].id;
    assert_eq!(
        storage
            .finish_wake("t1", &[r1], &[r1], "s1", ThreadState::Blocked)
            .expect("finish")
            .state,
        ThreadState::Blocked
    );
    assert!(storage.delivered("q1").expect("delivered"));
    assert_eq!(
        err_text(storage.finish_wake("nope", &[], &[], "s1", ThreadState::Working)),
        "storage: finish wake: unknown thread nope"
    );
    storage.close().expect("close");
    let db = raw(&path);
    let message = exec_err(
        &db,
        "INSERT INTO wakes (key, thread, rule, event, created_at) VALUES ('k', 't1', 'other', 'e', 'now')",
    );
    assert!(message.contains("CHECK"), "{message}");
}

// it: sets a thread blocked and back
#[test]
fn sets_a_thread_blocked_and_back() {
    let dir = temp_dir();
    let storage = open(&db_path(&dir));
    record(&storage, "t1");
    assert_eq!(
        storage
            .set_thread_state("t1", ThreadState::Blocked, &no_fields())
            .expect("state")
            .state,
        ThreadState::Blocked
    );
    assert_eq!(
        storage
            .set_thread_state("t1", ThreadState::Working, &no_fields())
            .expect("state")
            .state,
        ThreadState::Working
    );
    storage.close().expect("close");
}

// describe: owner batch storage

const OLD: &str = "2026-08-01T00:00:00.000Z";
const NEW: &str = "2026-10-20T00:00:00.000Z";
const BEFORE: &str = "2026-09-24T00:00:00.000Z";

// it: marks a working discussion done once, never a thread, and lists it
#[test]
fn marks_a_working_discussion_done_once_never_a_thread_and_lists_it() {
    let dir = temp_dir();
    let storage = open(&db_path(&dir));
    let base = |id: &str, kind: Option<ThreadKind>| NewThread {
        slug: id.to_string(),
        dir: "/d".to_string(),
        task: "t".to_string(),
        kind,
        ..new_thread(id)
    };
    storage
        .record_thread(&base("d1", Some(ThreadKind::Discussion)))
        .expect("d1");
    storage.record_thread(&base("t1", None)).expect("t1");
    storage
        .record_thread(&base("d2", Some(ThreadKind::Discussion)))
        .expect("d2");
    storage
        .set_thread_state("d1", ThreadState::Working, &no_fields())
        .expect("state");
    storage
        .set_thread_state("t1", ThreadState::Working, &no_fields())
        .expect("state");
    assert!(!storage.mark_thread_done("d2", NEW).expect("done"));
    assert!(!storage.mark_thread_done("t1", NEW).expect("done"));
    assert!(storage.mark_thread_done("d1", NEW).expect("done"));
    assert!(!storage.mark_thread_done("d1", NEW).expect("done"));
    assert_eq!(thread_of(&storage, "d1").done_at.as_deref(), Some(NEW));
    assert_eq!(
        thread_ids(&storage.done_threads().expect("done")),
        vec!["d1"]
    );
    let resolved = storage
        .resolve_thread(
            "d1",
            &Resolved {
                resolution: ThreadResolution::Done,
                head: None,
                kept: None,
            },
        )
        .expect("resolve")
        .expect("row");
    assert_eq!(resolved.resolution, Some(ThreadResolution::Done));
    assert_eq!(resolved.state, ThreadState::Resolved);
    assert!(storage.done_threads().expect("done").is_empty());
    storage.close().expect("close");
}

// it: keeps thread asks out of callee delivery and counts, lists them until typed, and expires them on resolve
#[test]
fn keeps_thread_asks_out_of_callee_delivery_and_counts_lists_them_until_typed_and_expires_them_on_resolve()
 {
    let dir = temp_dir();
    let storage = open(&db_path(&dir));
    let (run, _) = storage.begin_run(1).expect("run");
    storage
        .begin_session(
            "s1",
            run.id,
            "claude",
            None,
            Some("chief-of-staff"),
            None,
            None,
        )
        .expect("s1");
    storage
        .record_thread(&NewThread {
            slug: "t1".to_string(),
            dir: "/d".to_string(),
            task: "t".to_string(),
            ..new_thread("t1")
        })
        .expect("t1");
    storage
        .set_thread_state("t1", ThreadState::Working, &no_fields())
        .expect("state");
    let ask = |id: &str, to: &str| {
        storage
            .record_ask(&NewAsk {
                id: id.to_string(),
                from: "chief-of-staff".to_string(),
                to: to.to_string(),
                chain: "s1".to_string(),
                stack: strings(&["chief-of-staff", to]),
                request: "how far?".to_string(),
                session_id: "s1".to_string(),
                created_at: NEW.to_string(),
                deadline_at: "2026-10-20T00:30:00.000Z".to_string(),
            })
            .expect("ask");
    };
    ask("a1", "thread:t1");
    ask("a2", "scout");
    let at = "2026-10-20T00:01:00.000Z";
    assert_eq!(
        ask_ids(&storage.deliverable_asks(at).expect("deliverable")),
        vec!["a2"]
    );
    assert_eq!(
        storage.open_ask_counts().expect("counts"),
        std::collections::BTreeMap::from([("scout".to_string(), 1)])
    );
    assert_eq!(
        ask_ids(&storage.thread_asks(at).expect("thread asks")),
        vec!["a1"]
    );
    storage.mark_ask_typed("a1", at).expect("typed");
    assert_eq!(
        storage
            .ask("a1")
            .expect("ask")
            .expect("row")
            .typed_at
            .as_deref(),
        Some(at)
    );
    assert!(storage.thread_asks(at).expect("thread asks").is_empty());
    storage
        .resolve_thread(
            "t1",
            &Resolved {
                resolution: ThreadResolution::Owner,
                head: None,
                kept: None,
            },
        )
        .expect("resolve");
    assert_eq!(
        storage.ask("a1").expect("ask").expect("row").status,
        AskStatus::Expired
    );
    assert_eq!(
        storage.ask("a2").expect("ask").expect("row").status,
        AskStatus::Open
    );
    storage.close().expect("close");
}

// it: prunes rows finished before the cut, keeps live state and every foreign key
#[test]
fn prunes_rows_finished_before_the_cut_keeps_live_state_and_every_foreign_key() {
    let dir = temp_dir();
    let path = db_path(&dir);
    open(&path).close().expect("close");
    let ticks: Vec<String> = (0..12)
        .map(|n| {
            let day = format!("2026-08-{:02}", n + 1);
            format!(
                "('k{n}', 'alpha', 'daily', '{n}', '{day}T00:00:00.000Z', 'ok', '{day}T00:01:00.000Z')"
            )
        })
        .collect();
    let seed = format!(
        "
        INSERT INTO daemon_runs (id, pid, started_at, ended_at, clean, reason) VALUES
            (1, 1, '{OLD}', '{OLD}', 1, 'clean'),
            (2, 2, '{OLD}', '{OLD}', 1, 'clean'),
            (3, 3, '{OLD}', '{OLD}', 1, 'clean'),
            (4, 4, '{NEW}', NULL, 0, NULL);
        INSERT INTO sessions (id, run_id, kind, harness, started_at, ended_at, workspace_id, thread) VALUES
            ('s-old', 2, 'one-shot', 'claude', '{OLD}', '{OLD}', NULL, NULL),
            ('s-gone', 2, 'pane', 'claude', '{OLD}', '{OLD}', NULL, 'gone'),
            ('s-live', 2, 'pane', 'claude', '{OLD}', '{OLD}', NULL, 'live'),
            ('s-ws1', 2, 'pane', 'claude', '{OLD}', '{OLD}', 'w1', NULL),
            ('s-ws2', 2, 'pane', 'claude', '{OLD}', '{OLD}', 'w1', NULL),
            ('s-ask', 2, 'one-shot', 'claude', '{OLD}', '{OLD}', NULL, NULL),
            ('s-new', 4, 'one-shot', 'claude', '{NEW}', NULL, NULL, NULL);
        INSERT INTO sessions (id, run_id, kind, harness, started_at, ended_at, chain) VALUES
            ('s-adv-live', 2, 'one-shot', 'codex', '{OLD}', '{OLD}', 'plan-adversary:live'),
            ('s-adv-gone', 2, 'one-shot', 'codex', '{OLD}', '{OLD}', 'plan-adversary:gone');
        INSERT INTO threads (id, project, slug, dir, task, state, created_by, created_at, updated_at, resolution, resolved_at, kept) VALUES
            ('gone', 'p1', 'gone', '/d', 't', 'resolved', 'owner', '{OLD}', '{OLD}', 'owner', '{OLD}', NULL),
            ('kept', 'p1', 'kept', '/d', 't', 'resolved', 'owner', '{OLD}', '{OLD}', 'owner', '{OLD}', 'worktree kept'),
            ('live', 'p1', 'live', '/d', 't', 'sleeping', 'owner', '{OLD}', '{OLD}', NULL, NULL, NULL);
        INSERT INTO questions (id, from_thread, chain, digest, session_id, text, options, status, created_at) VALUES
            ('q-gone', 'gone', 'gone', 'd1', 's-gone', 'q', '[]', 'answered', '{OLD}'),
            ('q-breaker', 'live', 'breaker:rotated', 'd2', NULL, 'q', '[]', 'answered', '{OLD}'),
            ('q-wake', 'live', 'live', 'd3', NULL, 'q', '[]', 'answered', '{OLD}');
        INSERT INTO questions (id, from_agent, chain, digest, session_id, text, options, status, created_at) VALUES
            ('q-agent', 'alpha', 'c', 'd4', 's-old', 'q', '[]', 'answered', '{OLD}'),
            ('q-tick', 'alpha', 'breaker:daily', 'd5', NULL, 'q', '[]', 'answered', '{OLD}'),
            ('q-open', 'alpha', 'c2', 'd6', NULL, 'q', '[]', 'open', '{OLD}');
        INSERT INTO wakes (key, thread, rule, event, question_id, created_at) VALUES
            ('w-gone', 'gone', 'resumed', 'e', NULL, '{OLD}'),
            ('w-live', 'live', 'question-answered', 'e', 'q-wake', '{OLD}');
        INSERT INTO asks (id, from_agent, to_agent, chain, stack, request, session_id, status, created_at, deadline_at) VALUES
            ('a-old', 'alpha', 'beta', 'c', '[]', 'r', 's-ask', 'answered', '{OLD}', '{OLD}'),
            ('a-open', 'alpha', 'beta', 'c', '[]', 'r', 's-new', 'open', '{NEW}', '{NEW}');
        INSERT INTO ticks (id, agent, trigger, slot, admitted_at, outcome, ended_at) VALUES
            {ticks};
        INSERT INTO interruptions (key, at) VALUES ('i-old', '{OLD}'), ('i-new', '{NEW}');
        INSERT INTO briefs (id, since, until, created_at, changes, synthesis_status) VALUES
            ('b1', '{OLD}', '{OLD}', '2026-08-01T00:00:00.000Z', '[]', 'done'),
            ('b2', '{OLD}', '{OLD}', '2026-08-02T00:00:00.000Z', '[]', 'done');
        INSERT INTO reviews (id, repo, number, head, url, title, state, seen_at, ended_at) VALUES
            ('r-old', 'o/r', 1, 'h1', 'u', 't', 'reviewed', '{OLD}', '{OLD}'),
            ('r-last', 'o/r', 1, 'h3', 'u', 't', 'skipped', '{OLD}', '{OLD}'),
            ('r-wait', 'o/r', 2, 'h2', 'u', 't', 'waiting', '{OLD}', NULL);
        ",
        ticks = ticks.join(",\n")
    );
    raw(&path).execute_batch(&seed).expect("seed");
    let reopened = open(&path);
    let counts = reopened.prune(BEFORE).expect("prune");
    reopened.close().expect("close");
    assert_eq!(
        counts,
        PruneCounts {
            threads: 1,
            wakes: 1,
            questions: 2,
            asks: 1,
            proposals: 0,
            ticks: 2,
            reviews: 1,
            briefs: 1,
            sessions: 5,
            runs: 1,
        }
    );
    let check = raw(&path);
    let ids = |table: &str| -> Vec<String> {
        let mut statement = check
            .prepare(&format!("SELECT CAST(id AS TEXT) FROM {table} ORDER BY id"))
            .expect("prepare");
        statement
            .query_map([], |row| row.get::<_, String>(0))
            .expect("query")
            .map(|id| id.expect("id"))
            .collect()
    };
    assert_eq!(ids("threads"), vec!["kept", "live"]);
    assert_eq!(
        ids("questions"),
        vec!["q-breaker", "q-open", "q-tick", "q-wake"]
    );
    assert_eq!(
        ids("sessions"),
        vec!["s-adv-live", "s-live", "s-new", "s-ws2"]
    );
    assert_eq!(ids("daemon_runs"), vec!["2", "3", "4"]);
    assert_eq!(ids("briefs"), vec!["b2"]);
    assert_eq!(ids("reviews"), vec!["r-last", "r-wait"]);
    let mut statement = check
        .prepare("SELECT key FROM interruptions ORDER BY key")
        .expect("prepare");
    let keys: Vec<String> = statement
        .query_map([], |row| row.get::<_, String>(0))
        .expect("query")
        .map(|key| key.expect("key"))
        .collect();
    assert_eq!(keys, vec!["i-new", "i-old"]);
    let n: i64 = check
        .query_row("SELECT count(*) FROM ticks", [], |row| row.get(0))
        .expect("count");
    assert_eq!(n, 10);
    assert_eq!(violations(&check), 0);
}

// describe: cases with no TS test (plan AC-10 and the parity fixtures)

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join(name)
}

fn schema_dump(db: &Connection) -> String {
    let mut text = format!("{}\n", user_version(db));
    let mut statement = db
        .prepare("SELECT type, name, tbl_name, sql FROM sqlite_master ORDER BY type, name")
        .expect("prepare");
    let rows = statement
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, Option<String>>(3)?,
            ))
        })
        .expect("query");
    for row in rows {
        let (kind, name, table, sql) = row.expect("row");
        text.push_str(&format!(
            "{kind}|{name}|{table}|{}\n",
            sql.unwrap_or_default()
        ));
    }
    text
}

#[test]
fn factory_learning_checks_the_subject_revision_in_the_same_transaction() {
    use fleet::storage::db::Subject;

    let dir = temp_dir();
    let path = db_path(&dir);
    let store = open(&path);
    let study = store
        .begin_study(&["a".into()], store.study_snapshot().unwrap())
        .unwrap()
        .unwrap();
    store
        .end_study(
            study,
            fleet::storage::db::StudyStatus::Complete,
            &json!({}),
            &[json!({}), json!({})],
        )
        .unwrap();
    let earlier = store.orders_mark().unwrap();
    let one = Subject::Improvement("i1-1");
    let other = Subject::Improvement("i1-2");
    let before = open(&path);
    assert_eq!(before.learning(one).unwrap().revision, 0);
    assert!(
        store
            .record_learning(one, 0, "report", &json!({"trials": 3}))
            .unwrap()
    );
    assert_ne!(store.orders_mark().unwrap(), earlier);
    assert!(
        !before
            .record_learning(one, 0, "dismiss", &json!({}))
            .unwrap()
    );
    assert!(!before.dismiss_improvement("i1-1", 0, &json!({})).unwrap());
    assert_eq!(
        store.improvement("i1-1").unwrap().unwrap().state.as_str(),
        "open"
    );
    assert_eq!(before.learning(other).unwrap().revision, 0);
    assert!(
        before
            .dismiss_improvement("i1-2", 0, &json!({"reason":"fixed"}))
            .unwrap()
    );
    let revision = store.learning(one).unwrap().revision;
    assert!(
        store
            .record_learning(one, revision, "report", &json!({"trials": 4}))
            .unwrap()
    );
    let latest = before.learning(one).unwrap();
    assert!(latest.revision > revision);
    assert_eq!(latest.get("report")["trials"], 4);
    assert!(latest.get("dismiss").is_null());
    assert_eq!(
        store.learning(other).unwrap().get("dismiss")["reason"],
        "fixed"
    );
    assert!(
        store
            .record_learning(Subject::Order("absent"), 0, "outcome", &json!({}))
            .is_err()
    );
}

#[test]
fn factory_learning_recovers_only_unambiguous_admissions_from_schema_104() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let old = seed_at(&path, 104);
    old.execute_batch(
        "INSERT INTO factory_studies(orders,status,started_at,ended_at)
         VALUES ('[]','complete','2026-10-10T00:00:00.000Z','2026-10-10T00:01:00.000Z');",
    )
    .unwrap();
    let at = "2026-10-10T00:02:00.000Z";
    let earlier = "2026-10-09T00:00:00.000Z";
    for (id, project, slug, created, order, thread) in [
        ("valid", "p1", "fix", earlier, true, false),
        ("removed", "p1", "fix", at, false, false),
        ("reused", "p1", "fix", at, false, true),
        ("previous", "p1", "fix", earlier, false, true),
        ("foreign", "p2", "fix", at, true, false),
        ("unrelated", "p1", "other", at, true, false),
        ("ambiguous", "p1", "fix", at, true, true),
    ] {
        old.execute(
            "INSERT INTO factory_improvements(id,study,body,state,work,decided_at)
             VALUES ('i-'||?1,1,json_object('target','p1','slug','fix'),'started',?1,?2)",
            [id, at],
        )
        .unwrap();
        if thread {
            old.execute(
                "INSERT INTO threads(id,project,slug,repo,dir,task,state,created_by,created_at,updated_at)
                 VALUES (?1,?2,?3,'/checkout','/'||?1,'work','resolved','owner',?4,?4)",
                [id, project, slug, created],
            ).unwrap();
        }
        if order {
            old.execute(
                "INSERT INTO factory_orders(id,request,project,slug,repo,thread,tier,recipe,recipe_digest,phase,seq,created_at)
                 VALUES (?1,?1,?2,?3,'/checkout','worker-'||?1,'standard','{}','digest','planning',1,?4)",
                [id, project, slug, created],
            ).unwrap();
        }
    }
    drop(old);
    for _ in 0..2 {
        Storage::open(&path).unwrap().close().unwrap();
        let db = raw(&path);
        let count = db
            .query_row("SELECT COUNT(*) FROM factory_learning", [], |row| {
                row.get::<_, i64>(0)
            })
            .unwrap();
        assert_eq!(count, 1);
        let (who, kind, created): (String, String, String) = db
            .query_row(
                "SELECT improvement,json_extract(body,'$.kind'),json_extract(body,'$.createdAt')
             FROM factory_learning WHERE kind='launch'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap();
        assert_eq!(
            (who.as_str(), kind.as_str(), created.as_str()),
            ("i-valid", "order", earlier)
        );
    }
}

// A migration builds the tables and triggers. Opening the database also
// installs read indexes, which are present in the released schema dumps.
fn tables_and_triggers(dump: &str) -> &str {
    dump.split_once("\ntable|").expect("tables").1
}

#[test]
fn factory_learning_survives_a_restart_and_leaves_the_previous_database_restorable() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let old = seed_at(&path, 108);
    let previous = fs::read_to_string(fixture("schema-v108.txt")).expect("previous schema");
    let before = schema_dump(&old);
    assert_eq!(tables_and_triggers(&before), tables_and_triggers(&previous));
    old.execute_batch(
        "INSERT INTO slack_says(dedup_key,channel,text_hash,attempt,state,started_at)
         VALUES ('key','channel','hash','attempt','sending','a');
         INSERT INTO dispatch_receipts(dispatch,thread,created_at) VALUES ('sent','worker','a');
         INSERT INTO dispatch_past_branches(branch,dispatch) VALUES ('topic','sent');
         INSERT INTO relays(thread,plan_profile,implement_profile,phase,authors,created_at,updated_at,go)
         VALUES ('worker','plan','build','planning','[]','a','a','owner');
         INSERT INTO factory_studies(orders,status,started_at,ended_at) VALUES ('[]','complete','a','b');
         INSERT INTO factory_improvements(id,study,body) VALUES ('i1-1',1,'{}');"
    ).unwrap();
    drop(old);
    Storage::open(&path).unwrap().close().unwrap();
    let db = raw(&path);
    let insert = "INSERT INTO factory_learning(improvement,kind,body,recorded_at) VALUES ('i1-1','dismiss','{}','c')";
    db.execute_batch(insert).expect("record a decision");
    for sql in [
        "UPDATE factory_learning SET body = '{}'",
        "DELETE FROM factory_learning",
        &insert.replace("i1-1", "i1-2"),
        &insert.replace("dismiss", "outcome"),
        &insert.replace("{}", "[]"),
        &insert.replace("{}", &format!("{{\"key\":\"{}\"}}", "x".repeat(65536))),
    ] {
        assert!(db.execute_batch(sql).is_err(), "{sql}");
    }
    drop(db);
    Storage::open(&path).unwrap().close().unwrap();
    let count = |db: &Connection, table: &str| {
        db.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| {
            r.get::<_, i64>(0)
        })
        .unwrap()
    };
    let relay_go = |db: &Connection| {
        db.query_row("SELECT go FROM relays WHERE thread='worker'", [], |row| {
            row.get::<_, String>(0)
        })
        .unwrap()
    };
    assert_eq!(relay_go(&raw(&path)), "owner");
    assert_eq!(count(&raw(&path), "factory_learning"), 1);
    assert_eq!(count(&raw(&path), "slack_says"), 1);
    assert_eq!(count(&raw(&path), "dispatch_receipts"), 1);
    assert_eq!(count(&raw(&path), "dispatch_past_branches"), 1);
    let restore = dir.path().join("restore.sqlite");
    fs::copy(&pre_migration_backups(&dir)[0], &restore).unwrap();
    let restored = raw(&restore);
    assert_eq!(user_version(&restored), 108);
    assert_eq!(schema_dump(&restored), before);
    assert_eq!(count(&restored, "slack_says"), 1);
    assert_eq!(count(&restored, "dispatch_receipts"), 1);
    assert_eq!(count(&restored, "dispatch_past_branches"), 1);
    assert_eq!(relay_go(&restored), "owner");
    assert_eq!(count(&restored, "factory_improvements"), 1);
    assert!(restored.prepare("SELECT * FROM factory_learning").is_err());
}

#[test]
fn order_wakes_upgrades_a_v109_database_and_leaves_it_restorable() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let old = seed_at(&path, 109);
    let previous = fs::read_to_string(fixture("schema-v109.txt")).expect("previous schema");
    let before = schema_dump(&old);
    assert_eq!(tables_and_triggers(&before), tables_and_triggers(&previous));
    old.execute_batch(
        "INSERT INTO factory_studies(orders,status,started_at,ended_at) VALUES ('[]','complete','a','b');
         INSERT INTO factory_improvements(id,study,body) VALUES ('i1-1',1,'{}');
         INSERT INTO factory_learning(improvement,kind,body,recorded_at) VALUES ('i1-1','dismiss','{}','c');",
    )
    .unwrap();
    drop(old);
    Storage::open(&path).unwrap().close().unwrap();
    let count = |db: &Connection, table: &str| {
        db.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
            row.get::<_, i64>(0)
        })
        .unwrap()
    };
    let db = raw(&path);
    assert_eq!(user_version(&db), SCHEMA_VERSION);
    assert_eq!(count(&db, "factory_learning"), 1);
    assert_eq!(count(&db, "order_wakes"), 0);
    db.execute_batch("INSERT INTO order_wakes(key,started_at) VALUES ('k','d')")
        .expect("keep a wake");
    drop(db);
    Storage::open(&path).unwrap().close().unwrap();
    assert_eq!(count(&raw(&path), "order_wakes"), 1);
    let backups = pre_migration_backups(&dir);
    assert_eq!(backups.len(), 1);
    let restore = dir.path().join("restore.sqlite");
    fs::copy(&backups[0], &restore).unwrap();
    let restored = raw(&restore);
    assert_eq!(user_version(&restored), 109);
    assert_eq!(schema_dump(&restored), before);
    assert_eq!(count(&restored, "factory_learning"), 1);
}

#[test]
fn what_an_order_was_told_comes_after_order_wakes_and_keeps_them() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let old = seed_at(&path, 110);
    let released = fs::read_to_string(fixture("schema-v110.txt")).expect("released schema");
    let before = schema_dump(&old);
    assert_eq!(tables_and_triggers(&before), tables_and_triggers(&released));
    old.execute_batch(
        "INSERT INTO factory_studies(orders,status,started_at,ended_at) VALUES ('[]','complete','a','b');
         INSERT INTO factory_improvements(id,study,body) VALUES ('i1-1',1,'{}');
         INSERT INTO factory_learning(improvement,kind,body,recorded_at) VALUES ('i1-1','dismiss','{}','c');
         INSERT INTO order_wakes(key,started_at) VALUES ('k','d');",
    )
    .unwrap();
    drop(old);
    Storage::open(&path).unwrap().close().unwrap();
    let count = |db: &Connection, table: &str| {
        db.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
            row.get::<_, i64>(0)
        })
        .unwrap()
    };
    let db = raw(&path);
    let current = fs::read_to_string(fixture("schema-v111.txt")).expect("current schema");
    assert_eq!(schema_dump(&db), current);
    assert_eq!(count(&db, "factory_learning"), 1);
    assert_eq!(count(&db, "order_wakes"), 1);
    assert_eq!(count(&db, "factory_told"), 0);
    let backup = raw(&pre_migration_backups(&dir)[0]);
    assert_eq!(schema_dump(&backup), before);
    assert_eq!(count(&backup, "factory_learning"), 1);
    assert_eq!(count(&backup, "order_wakes"), 1);
}

// it: (no TS counterpart) a fresh database has exactly the documented schema and read indexes
#[test]
fn schema_parity() {
    let dir = temp_dir();
    let path = db_path(&dir);
    migrate(&path).close().expect("close");
    let expected = fs::read_to_string(fixture("schema-v111.txt")).expect("schema fixture");
    assert_eq!(schema_dump(&raw(&path)), expected);
    let prepared = dir.path().join("prepared.sqlite");
    open(&prepared).close().expect("close");
    assert_eq!(schema_dump(&raw(&prepared)), expected, "the copied one");
}

/// A migration added anywhere but at the end renumbers the ones that databases already ran.
#[test]
fn a_released_v99_database_upgrades_to_the_current_schema() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let old = raw(&path);
    old.execute_batch("PRAGMA foreign_keys = OFF")
        .expect("pragma");
    for migration in &MIGRATIONS[..99] {
        old.execute_batch(migration).expect("migration");
    }
    old.execute_batch("PRAGMA user_version = 99")
        .expect("version");
    let released = fs::read_to_string(fixture("schema-v99.txt")).expect("released schema");
    assert_eq!(
        tables_and_triggers(&schema_dump(&old)),
        tables_and_triggers(&released)
    );
    drop(old);
    open(&path).close().expect("upgrade");
    let current = fs::read_to_string(fixture("schema-v111.txt")).expect("current schema");
    assert_eq!(schema_dump(&raw(&path)), current);
}

#[test]
fn desktop_profile_upgrade_preserves_populated_v92_and_leaves_identity_unverified() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let old = seed_at(&path, 92);
    old.execute_batch(
        "INSERT INTO desktop_turns(operation,conversation,previous,message,recipient,sent,state,reply,finished,session,steps)
         VALUES ('answered','global',0,'inspect','chief-of-staff',1,'answered','result',2,'original','[]'),
                ('pending','global',1,'follow up','chief-of-staff',3,'pending',NULL,NULL,'in-flight',NULL);
         INSERT INTO decider_incidents(kind,item_key,generation,attempts,updated_at)
         VALUES ('checks','item','head',1,'now');",
    )
    .unwrap();
    let old_schema = schema_dump(&old);
    drop(old);
    open(&path).close().unwrap();
    let db = raw(&path);
    assert_eq!(user_version(&db), SCHEMA_VERSION);
    assert_eq!(
        db.query_row(
            "SELECT count(*) FROM desktop_turns
             WHERE profile_id IS NULL AND profile_provider IS NULL AND profile_model IS NULL
                   AND profile_fingerprint IS NULL AND profile_epoch IS NULL",
            [],
            |r| r.get::<_, i64>(0),
        )
        .unwrap(),
        2
    );
    let backups = pre_migration_backups(&dir);
    assert_eq!(backups.len(), 1);
    let backup = raw(&backups[0]);
    assert_eq!(schema_dump(&backup), old_schema);
    for conn in [&db, &backup] {
        assert_eq!(
            conn.query_row(
                "SELECT count(*) FROM desktop_turns
                 WHERE (operation='answered' AND state='answered' AND reply='result' AND session='original' AND steps='[]')
                    OR (operation='pending' AND state='pending' AND previous=1 AND session='in-flight')",
                [],
                |r| r.get::<_, i64>(0),
            )
            .unwrap(),
            2
        );
        assert_eq!(
            conn.query_row(
                "SELECT attempts FROM decider_incidents WHERE item_key='item'",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
            1
        );
    }
}

#[test]
fn desktop_profile_binding_is_atomic_and_survives_reopen() {
    let dir = temp_dir();
    let path = db_path(&dir);
    open(&path).close().unwrap();
    let db = raw(&path);
    let write = "INSERT INTO desktop_turns(
        operation,conversation,previous,message,recipient,sent,state,
        profile_id,profile_provider,profile_model,profile_fingerprint,profile_epoch
    ) VALUES ('bound','global',0,'inspect','chief-of-staff',1,'pending',
        'profile','pi/example','example/model',?1,'epoch')";
    assert!(db.execute(write, [None::<&str>]).is_err());
    db.execute(write, ["v1:original"]).unwrap();
    db.execute(
        "UPDATE desktop_turns SET state='interrupted' WHERE operation='bound'",
        [],
    )
    .unwrap();
    assert!(db.execute(write, ["v1:changed"]).is_err());
    drop(db);

    open(&path).close().unwrap();
    let db = raw(&path);
    let (state, profile, provider, model, fingerprint, epoch) = db.query_row(
        "SELECT state,profile_id,profile_provider,profile_model,profile_fingerprint,profile_epoch
         FROM desktop_turns WHERE operation='bound'",
        [],
        |r| Ok((
            r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?,
            r.get::<_, String>(3)?, r.get::<_, String>(4)?, r.get::<_, String>(5)?,
        )),
    ).unwrap();
    assert_eq!(
        [state, profile, provider, model, fingerprint, epoch],
        [
            "interrupted",
            "profile",
            "pi/example",
            "example/model",
            "v1:original",
            "epoch"
        ],
    );
}

#[test]
fn review_upgrade_and_restart_only_retire_unposted_attempts() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let db = raw(&path);
    for migration in &MIGRATIONS[..86] {
        db.execute_batch(migration).unwrap();
    }
    db.execute_batch("INSERT INTO proof_operations VALUES('owner','evidence','hash','ticket','o/r',7,'head','publish','date',NULL,'verified text','verified');
        PRAGMA user_version=86;").unwrap();
    drop(db);
    let store = open(&path);
    let db = raw(&path);
    for (number, state) in [(7, "reserved"), (8, "unknown"), (9, "delivered")] {
        db.execute("INSERT INTO review_requests(repo,number,operation,preview,proposal,state,confirmed,channel,ts)
            VALUES('o/r',?1,?2,?2,'{}',?2,123,'CTEST',?3)",rusqlite::params![number,state,(state=="delivered").then_some("123.000456")]).unwrap();
    }
    store.close().unwrap();
    let store = open(&path);
    store.begin_run(2).unwrap();
    for (number, state) in [(7, "cancelled"), (8, "unknown"), (9, "delivered")] {
        assert_eq!(
            db.query_row(
                "SELECT state FROM review_requests WHERE number=?",
                [number],
                |r| r.get::<_, String>(0)
            )
            .unwrap(),
            state
        );
    }
    assert_eq!(
        db.query_row(
            "SELECT expected FROM proof_operations WHERE operation='evidence'",
            [],
            |r| r.get::<_, String>(0)
        )
        .unwrap(),
        "verified text"
    );
    assert_eq!(violations(&db), 0);
}

// it: upgrades v48 review origins and resumes committed watcher requests across reopens
#[test]
fn v48_review_origins_and_committed_watcher_receipts_survive_upgrade_and_reopen() {
    use fleet::storage::db::SlackReviewExecutor;
    let dir = temp_dir();
    let path = db_path(&dir);
    let db = raw(&path);
    for migration in &MIGRATIONS[..48] {
        db.execute_batch(migration).unwrap();
    }
    db.execute_batch("INSERT INTO slack_reviews(thread,channel,root_ts,request_ts,repo,number,head,reviewer,own,baseline_review,created_at,result) VALUES ('old','D123','1.0','1.1','o/r',7,'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa','me',0,42,'created','old-result'); PRAGMA user_version=48;").unwrap();
    drop(db);
    let storage = open(&path);
    let mut row = storage.slack_review("old").unwrap().unwrap();
    assert_eq!(row.executor, SlackReviewExecutor::Thread);
    assert_eq!(row.receipt, None);
    assert_eq!(row.result.as_deref(), Some("old-result"));
    assert_eq!(row.baseline_review, 42);
    row.thread = "w-00000000000000000000000000000001".into();
    row.request_ts = "2.1".into();
    row.executor = SlackReviewExecutor::Watcher;
    row.baseline_review = 0;
    storage.insert_slack_review(&row).unwrap();
    storage.close().unwrap();
    let storage = open(&path);
    assert_eq!(
        storage.slack_review(&row.thread).unwrap().unwrap().executor,
        SlackReviewExecutor::Watcher
    );
    assert_eq!(
        storage.slack_review(&row.thread).unwrap().unwrap().receipt,
        None
    );
    storage
        .set_slack_review_receipt(&row.thread, &format!("accepted\t{}", row.head))
        .unwrap();
    storage.close().unwrap();
    let storage = open(&path);
    assert!(
        storage
            .slack_review(&row.thread)
            .unwrap()
            .unwrap()
            .receipt
            .unwrap()
            .starts_with("accepted\t")
    );
    storage.close().unwrap();
    let db = raw(&path);
    assert_eq!(user_version(&db), SCHEMA_VERSION);
    assert!(
        db.execute_batch("UPDATE slack_reviews SET executor='anything'")
            .is_err()
    );
}

// it: upgrades v50 origins and persists bounded sources, with compare-and-set completion and cascade cleanup
#[test]
fn v51_review_sources_upgrade_and_round_trip() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let db = raw(&path);
    for migration in &MIGRATIONS[..50] {
        db.execute_batch(migration).unwrap();
    }
    db.execute_batch("INSERT INTO slack_reviews(thread,channel,root_ts,request_ts,repo,number,head,reviewer,own,baseline_review,created_at) VALUES ('w-old','D123','1.0','1.1','o/r',7,'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa','me',0,42,'created'); PRAGMA user_version=50;").unwrap();
    drop(db);
    let storage = open(&path);
    assert!(storage.slack_review_sources("w-old").unwrap().is_empty());
    assert!(
        storage
            .attach_slack_review_source("w-old", "C1", "1.0")
            .unwrap()
    );
    assert!(
        !storage
            .attach_slack_review_source("w-old", "C1", "1.0")
            .unwrap()
    );
    storage
        .mark_slack_review_source_eyes(storage.slack_review_sources("w-old").unwrap()[0].id)
        .unwrap();
    storage.close().unwrap();
    let storage = open(&path);
    assert!(storage.slack_review_sources("w-old").unwrap()[0].eyes_done);
    // A new source attached while a writer awaited HTTP prevents stale completion.
    assert!(
        storage
            .attach_slack_review_source("w-old", "C2", "2.0")
            .unwrap()
    );
    assert!(
        !storage
            .finish_slack_review_reaction("w-old", false, NEW, 1)
            .unwrap()
    );
    assert_eq!(
        storage.slack_review("w-old").unwrap().unwrap().reaction,
        "pending"
    );
    for n in 2..64 {
        assert!(
            storage
                .attach_slack_review_source("w-old", "C3", &n.to_string())
                .unwrap()
        );
    }
    assert!(
        !storage
            .attach_slack_review_source("w-old", "C3", "overflow")
            .unwrap()
    );
    assert_eq!(storage.slack_review_sources("w-old").unwrap().len(), 64);
    assert!(
        storage
            .finish_slack_review_reaction("w-old", false, NEW, 64)
            .unwrap()
    );
    assert!(
        !storage
            .attach_slack_review_source("w-old", "C4", "after-done")
            .unwrap()
    );
    assert!(
        !storage
            .finish_slack_review_reaction("w-old", true, NEW, 64)
            .unwrap()
    );
    assert_eq!(
        storage.slack_review("w-old").unwrap().unwrap().reaction,
        "done"
    );
    storage.prune("9999-01-01").unwrap();
    assert!(storage.slack_review_sources("w-old").unwrap().is_empty());
    storage.close().unwrap();
    assert_eq!(user_version(&raw(&path)), SCHEMA_VERSION);
    assert_eq!(violations(&raw(&path)), 0);
}

// it: transfers one message to the latest review instead of retaining two owners
#[test]
fn v51_source_ownership_transfers_between_reviews() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let storage = open(&path);
    raw(&path).execute_batch("INSERT INTO slack_reviews(thread,channel,root_ts,request_ts,repo,number,head,reviewer,own,baseline_review,created_at) VALUES ('A','D1','1.0','1.0','o/r',7,'a','me',0,0,'old'),('B','D1','2.0','2.0','o/r',7,'b','me',0,0,'new');").unwrap();
    assert!(
        storage
            .attach_slack_review_source("A", "C1", "9.0")
            .unwrap()
    );
    let first = storage.slack_review_sources("A").unwrap()[0].clone();
    storage.mark_slack_review_source_eyes(first.id).unwrap();
    assert!(
        storage
            .attach_slack_review_source("B", "C1", "9.0")
            .unwrap()
    );
    assert!(storage.slack_review_sources("A").unwrap().is_empty());
    let second = storage.slack_review_sources("B").unwrap()[0].clone();
    assert!(second.id > first.id && second.reset_status && !second.eyes_done);
    storage.close().unwrap();
    let storage = open(&path);
    assert_eq!(
        storage.slack_review_sources("B").unwrap().as_slice(),
        std::slice::from_ref(&second)
    );
    assert!(
        !storage
            .attach_slack_review_source("B", "C1", "9.0")
            .unwrap()
    );
    storage.mark_slack_review_source_eyes(first.id).unwrap();
    storage.mark_slack_review_source_reset(first.id).unwrap();
    assert_eq!(
        storage.slack_review_sources("B").unwrap().as_slice(),
        std::slice::from_ref(&second)
    );
    // Equal count does not hide a newly assigned target during HTTP.
    assert!(
        storage
            .attach_slack_review_source("A", "C2", "10.0")
            .unwrap()
    );
    assert!(
        !storage
            .finish_slack_review_reaction("A", false, NEW, first.id)
            .unwrap()
    );
    // ABA gets a new id, so stale completion and marks cannot succeed.
    assert!(
        storage
            .attach_slack_review_source("A", "C1", "9.0")
            .unwrap()
    );
    let rows = storage.slack_review_sources("A").unwrap();
    let again = rows.iter().find(|s| s.channel == "C1").unwrap();
    assert!(again.id > second.id && again.reset_status && !again.eyes_done);
    storage.mark_slack_review_source_eyes(second.id).unwrap();
    assert!(
        !storage
            .slack_review_sources("A")
            .unwrap()
            .last()
            .unwrap()
            .eyes_done
    );
    assert!(
        storage
            .finish_slack_review_reaction("A", false, NEW, again.id)
            .unwrap()
    );
    // A completed owner can hand over; only the destination must be pending.
    assert!(
        storage
            .attach_slack_review_source("B", "C1", "9.0")
            .unwrap()
    );
    assert!(storage.slack_review_sources("B").unwrap()[0].reset_status);
    for n in 0..63 {
        assert!(
            storage
                .attach_slack_review_source("B", "C3", &n.to_string())
                .unwrap()
        );
    }
    assert!(
        !storage
            .attach_slack_review_source("B", "C2", "10.0")
            .unwrap()
    );
    assert_eq!(
        storage
            .slack_message_reviews("C2", "10.0")
            .unwrap()
            .pop()
            .unwrap()
            .thread,
        "A"
    );
}

// it: anchor admission reclaims foreign sources with a fresh durable reset
#[test]
fn v51_anchor_admission_reclaims_foreign_sources() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let storage = open(&path);
    raw(&path).execute_batch("INSERT INTO slack_reviews(thread,channel,root_ts,request_ts,repo,number,head,reviewer,own,baseline_review,created_at) VALUES ('A','D1','1.0','1.0','o/r',7,'a','me',0,0,'old'),('B','D1','2.0','2.0','o/r',7,'b','me',0,0,'new');").unwrap();
    assert!(
        storage
            .attach_slack_review_source("B", "D1", "1.0")
            .unwrap()
    );
    assert!(storage.slack_review_sources("B").unwrap()[0].reset_status);
    for ts in ["3.0", "3.1"] {
        assert!(storage.attach_slack_review_source("B", "D1", ts).unwrap());
    }
    let old_ids: Vec<_> = storage
        .slack_review_sources("B")
        .unwrap()
        .iter()
        .map(|s| s.id)
        .collect();
    let mut row = storage.slack_review("A").unwrap().unwrap();
    row.thread = "C".into();
    row.root_ts = "3.0".into();
    row.request_ts = "3.1".into();
    storage.insert_slack_review(&row).unwrap();
    let sources = storage.slack_review_sources("C").unwrap();
    assert_eq!(sources.len(), 2);
    assert!(
        sources
            .iter()
            .all(|s| s.reset_status && !s.eyes_done && !old_ids.contains(&s.id))
    );
    for id in old_ids {
        storage.mark_slack_review_source_reset(id).unwrap();
    }
    assert!(
        storage
            .slack_review_sources("C")
            .unwrap()
            .iter()
            .all(|s| s.reset_status)
    );
    assert_eq!(storage.slack_review_sources("B").unwrap().len(), 1);
}

// it: retains the latest source owner while an older pending anchor can still react
#[test]
fn v51_prune_preserves_live_anchor_ownership() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let storage = open(&path);
    raw(&path).execute_batch("INSERT INTO slack_reviews(thread,channel,root_ts,request_ts,repo,number,head,reviewer,own,baseline_review,created_at) VALUES ('A','D1','1.0','1.0','o/r',7,'a','me',0,0,'2026-01-01'),('B','D1','2.0','2.0','o/r',7,'b','me',0,0,'2026-02-01');").unwrap();
    assert!(
        storage
            .attach_slack_review_source("B", "D1", "1.0")
            .unwrap()
    );
    let id = storage.slack_review_sources("B").unwrap()[0].id;
    assert!(
        storage
            .finish_slack_review_reaction("B", false, OLD, id)
            .unwrap()
    );
    storage.prune(NEW).unwrap();
    assert_eq!(
        storage
            .slack_message_reviews("D1", "1.0")
            .unwrap()
            .pop()
            .unwrap()
            .thread,
        "B"
    );
    assert!(
        storage
            .finish_slack_review_reaction("A", false, OLD, 0)
            .unwrap()
    );
    storage.prune(NEW).unwrap();
    assert!(storage.slack_review("A").unwrap().is_none());
    assert!(storage.slack_review("B").unwrap().is_none());
    assert!(
        storage
            .slack_message_reviews("D1", "1.0")
            .unwrap()
            .is_empty()
    );
    storage.close().unwrap();
    assert_eq!(violations(&raw(&path)), 0);
}

// it: upgrades v47 notifications without losing tick linkage, bodies or indexes
#[test]
fn upgrades_v47_events_preserving_tick_and_read_only_approvals() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let db = raw(&path);
    for migration in &MIGRATIONS[..47] {
        db.execute_batch(migration).unwrap();
    }
    db.execute_batch("INSERT INTO owner_events(id,kind,subject,body,thread,outcome,acted_at,created_at,closed_at,tick) VALUES ('old','feedback','o/r#7','{\"items\":[]}','thread-1','pushed','acted','created','closed','tick-1'); PRAGMA user_version=47;").unwrap();
    drop(db);
    let storage = open(&path);
    let old = storage.event("old").unwrap().unwrap();
    assert_eq!(old.thread.as_deref(), Some("thread-1"));
    assert_eq!(old.outcome.as_deref(), Some("pushed"));
    storage.close().unwrap();
    let db = raw(&path);
    assert_eq!(
        db.query_row("SELECT tick FROM owner_events WHERE id='old'", [], |row| {
            row.get::<_, String>(0)
        })
        .unwrap(),
        "tick-1"
    );
    assert_eq!(db.query_row("SELECT count(*) FROM sqlite_master WHERE type='index' AND name IN ('owner_events_one_open','owner_events_open','owner_events_created')", [], |row| row.get::<_, i64>(0)).unwrap(), 3);
    db.execute_batch("INSERT INTO owner_events(id,kind,subject,body,created_at) VALUES ('ready-1','ready','o/r#7','{}','now');").unwrap();
    assert!(db.execute_batch("INSERT INTO owner_events(id,kind,subject,body,created_at) VALUES ('ready-2','ready','o/r#7','{}','now');").is_err());
}

#[test]
fn v38_slack_rows_and_review_delivery_state_survive_upgrade_and_reopen() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let db = raw(&path);
    for migration in &MIGRATIONS[..38] {
        db.execute_batch(migration).unwrap();
    }
    db.execute_batch("INSERT INTO slack_posts (channel,ts,kind,item,thread,generation,rev,rendered_rev,unsure_at,mode,posted_at) VALUES ('C1','1.1','event','e1','t1','g1',3,2,'2026-11-02T00:00:00.000Z','confirm','2026-11-02T00:00:00.000Z'); PRAGMA user_version = 38;").unwrap();
    drop(db);
    let storage = open(&path);
    let post = storage.slack_post("C1", "1.1").unwrap().unwrap();
    assert_eq!(
        (post.rev, post.rendered_rev, post.mode),
        (3, 2, SlackMode::Confirm)
    );
    assert_eq!(post.thread.as_deref(), Some("t1"));
    let origin = fleet::storage::db::SlackReview {
        thread: "review-1".into(),
        channel: "C2".into(),
        root_ts: "2.0".into(),
        request_ts: "2.1".into(),
        repo: "o/r".into(),
        number: 7,
        head: "a".repeat(40),
        reviewer: "me".into(),
        own: false,
        baseline_review: 42,
        executor: fleet::storage::db::SlackReviewExecutor::Thread,
        receipt: None,
        created_at: "2026-11-02T00:00:00.000Z".into(),
        verify_started_at: None,
        result: None,
        reaction: "pending".into(),
        reacted_at: None,
    };
    storage.insert_slack_review(&origin).unwrap();
    assert!(
        storage.insert_slack_review(&origin).is_err(),
        "an origin is immutable/unique"
    );
    storage
        .begin_slack_review_verification("review-1", "2026-11-02T01:00:00.000Z")
        .unwrap();
    storage
        .begin_slack_review_verification("review-1", "2026-11-02T02:00:00.000Z")
        .unwrap();
    storage
        .set_slack_review_result("review-1", "first result")
        .unwrap();
    storage
        .set_slack_review_result("review-1", "replacement")
        .unwrap();
    storage.close().unwrap();
    let reopened = open(&path);
    let restored = reopened.pending_slack_reviews().unwrap().pop().unwrap();
    assert_eq!(restored.channel, "C2");
    assert_eq!(restored.root_ts, "2.0");
    assert_eq!(restored.baseline_review, 42);
    assert_eq!(
        restored.verify_started_at.as_deref(),
        Some("2026-11-02T01:00:00.000Z")
    );
    assert_eq!(restored.result.as_deref(), Some("first result"));
    reopened.end_slack_review_verification("review-2").unwrap();
    let waiting = || {
        let review = reopened.slack_review("review-1").unwrap().unwrap();
        review.verify_started_at
    };
    assert!(waiting().is_some(), "another review keeps its wait");
    reopened.end_slack_review_verification("review-1").unwrap();
    assert_eq!(waiting(), None);
    reopened
        .insert_slack_post(&NewSlackPost {
            channel: "C2".into(),
            ts: "3.1".into(),
            kind: SlackKind::Review,
            item: "review-1".into(),
            thread: Some("review-1".into()),
            generation: String::new(),
            posted_at: "2026-11-02T00:00:00.000Z".into(),
        })
        .unwrap();
    reopened
        .slack_mark_rendered(
            "C2",
            "3.1",
            0,
            "2026-11-02T00:00:00.000Z",
            Some("2026-11-02T00:00:00.000Z"),
        )
        .unwrap();
    reopened.prune("2026-11-03T00:00:00.000Z").unwrap();
    assert!(
        reopened.slack_post("C2", "3.1").unwrap().is_some(),
        "a pending reaction must retain its confirmed delivery receipt"
    );
    reopened
        .finish_slack_review_reaction("review-1", true, "2026-11-02T03:00:00.000Z", 0)
        .unwrap();
    assert!(reopened.pending_slack_reviews().unwrap().is_empty());
    assert_eq!(
        reopened.slack_review("review-1").unwrap().unwrap().reaction,
        "unavailable"
    );
    let db = raw(&path);
    let index: i64 = db
        .query_row(
            "SELECT count(*) FROM sqlite_master WHERE name='slack_posts_to_check' AND type='index'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(index, 1);
    assert_eq!(user_version(&db), SCHEMA_VERSION);
}

#[test]
fn a_slack_review_origin_is_admitted_atomically_with_its_discussion() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let storage = open(&path);
    let mut thread = new_thread("atomic-1");
    thread.kind = Some(fleet::storage::db::ThreadKind::Discussion);
    let mut origin = fleet::storage::db::SlackReview {
        thread: thread.id.clone(),
        channel: "C1".into(),
        root_ts: "1.0".into(),
        request_ts: "1.1".into(),
        repo: "o/r".into(),
        number: 7,
        head: "a".repeat(40),
        reviewer: "me".into(),
        own: false,
        baseline_review: 0,
        executor: fleet::storage::db::SlackReviewExecutor::Thread,
        receipt: None,
        created_at: now_iso(),
        verify_started_at: None,
        result: None,
        reaction: "pending".into(),
        reacted_at: None,
    };
    storage
        .record_thread_with_slack_review(&thread, Some(&origin))
        .unwrap();
    storage.close().unwrap();
    let reopened = open(&path);
    assert!(reopened.thread("atomic-1").unwrap().is_some());
    assert_eq!(reopened.slack_review("atomic-1").unwrap().unwrap(), origin);
    thread.id = "atomic-2".into();
    thread.slug = "atomic-2".into();
    origin.thread = thread.id.clone();
    assert!(
        reopened
            .record_thread_with_slack_review(&thread, Some(&origin))
            .is_err(),
        "a duplicate Slack request rejects the whole admission"
    );
    assert!(
        reopened.thread("atomic-2").unwrap().is_none(),
        "no orphan discussion survives a failed origin insert"
    );
    assert!(reopened.slack_review("atomic-2").unwrap().is_none());
    origin.request_ts = "2.1".into();
    origin.thread = "mismatched".into();
    assert!(
        reopened
            .record_thread_with_slack_review(&thread, Some(&origin))
            .is_err()
    );
    assert!(reopened.thread("atomic-2").unwrap().is_none());
}

// it: a result replaced before its reply cleans the attached messages only when its verdict changed
#[test]
fn a_changed_verdict_cleans_the_attached_messages_again() {
    use fleet::storage::db::{SlackReview, SlackReviewExecutor};
    let dir = temp_dir();
    let storage = open(&db_path(&dir));
    let result = |verdict: &str, summary: &str| {
        serde_json::json!({"verdict": verdict, "summary": summary, "review_url": null}).to_string()
    };
    for (number, next, sending, replaced, reset) in [
        (1, "approved", false, true, true),
        (2, "changes-requested", false, true, false),
        (3, "approved", true, false, false),
    ] {
        let id = format!("review-{number}");
        let own = format!("1.{number}");
        storage
            .insert_slack_review(&SlackReview {
                thread: id.clone(),
                channel: "C1".into(),
                root_ts: own.clone(),
                request_ts: own.clone(),
                repo: "o/r".into(),
                number,
                head: "a".repeat(40),
                reviewer: "me".into(),
                own: false,
                baseline_review: 0,
                executor: SlackReviewExecutor::Thread,
                receipt: None,
                created_at: now_iso(),
                verify_started_at: None,
                result: None,
                reaction: "pending".into(),
                reacted_at: None,
            })
            .unwrap();
        storage
            .attach_slack_review_source(&id, "C2", &format!("{number}.0"))
            .unwrap();
        let first = result("changes-requested", "first");
        storage.set_slack_review_result(&id, &first).unwrap();
        if sending {
            storage
                .begin_slack_sending(SlackKind::Review, &id, "", "C1", &now_iso())
                .unwrap();
        }
        let source = storage.slack_review_sources(&id).unwrap()[0].id;
        storage.mark_slack_review_source_reset(source).unwrap();
        let second = result(next, "second");
        assert_eq!(
            storage
                .update_unposted_slack_review_result(&id, &second)
                .unwrap(),
            replaced
        );
        let kept = storage.slack_review(&id).unwrap().unwrap().result.unwrap();
        assert_eq!(kept, if replaced { second } else { first });
        let sources = || -> Vec<(String, String, bool)> {
            storage
                .slack_review_sources(&id)
                .unwrap()
                .into_iter()
                .map(|source| (source.channel, source.ts, source.reset_status))
                .collect()
        };
        let mut expected = vec![("C2".to_string(), format!("{number}.0"), reset)];
        if reset {
            expected.push(("C1".into(), own.clone(), true));
        }
        assert_eq!(sources(), expected, "its own message is cleaned as well");
        assert_eq!(
            storage.withdraw_unposted_slack_review_result(&id).unwrap(),
            !sending
        );
        let left = storage.slack_review(&id).unwrap().unwrap().result;
        assert_eq!(left.is_none(), !sending);
        assert_eq!(sources().iter().all(|source| source.2), !sending);
    }
}

// it: only a message that asks for its PR anew replaces its review, and the earlier result stays
#[test]
fn a_review_asked_again_replaces_the_one_of_the_same_message() {
    use fleet::storage::db::{SlackReview, SlackReviewExecutor, SlackStart};
    let dir = temp_dir();
    let storage = open(&db_path(&dir));
    let admit = |id: &str, number: i64, start: fn(Box<SlackReview>) -> SlackStart| {
        let mut thread = new_thread(id);
        thread.slug = id.into();
        thread.kind = Some(fleet::storage::db::ThreadKind::Discussion);
        let review = SlackReview {
            thread: id.into(),
            channel: "C1".into(),
            root_ts: "1.0".into(),
            request_ts: "1.0".into(),
            repo: "o/r".into(),
            number,
            head: "a".repeat(40),
            reviewer: "me".into(),
            own: false,
            baseline_review: 0,
            executor: SlackReviewExecutor::Thread,
            receipt: None,
            created_at: now_iso(),
            verify_started_at: None,
            result: None,
            reaction: "pending".into(),
            reacted_at: None,
        };
        storage.record_thread_with_slack(&thread, Some(&start(Box::new(review))))
    };
    admit("first", 7, SlackStart::Review).unwrap();
    admit("neighbor", 8, SlackStart::Review).unwrap();
    assert!(admit("refused", 7, SlackStart::Review).is_err());
    admit("second", 7, SlackStart::ReviewAgain).unwrap();
    admit("third", 7, SlackStart::ReviewAgain).unwrap();

    let request = |id: &str| storage.slack_review(id).unwrap().map(|row| row.request_ts);
    assert_eq!(request("first").as_deref(), Some("replaced-first"));
    assert_eq!(request("second").as_deref(), Some("replaced-second"));
    assert_eq!(request("third").as_deref(), Some("1.0"));
    assert_eq!(request("neighbor").as_deref(), Some("1.0"));
    assert_eq!(request("refused"), None);
}

fn fail_thread(storage: &Storage, id: &str) {
    storage
        .set_thread_state(id, ThreadState::Failed, &no_fields())
        .unwrap();
}

fn waiting_review(storage: &Storage, id: &str, number: i64) -> fleet::storage::db::SlackReview {
    let review = waiting_review_row(id, number);
    storage
        .record_thread_with_slack(
            &review_discussion(id),
            Some(&fleet::storage::db::SlackStart::Review(Box::new(
                review.clone(),
            ))),
        )
        .unwrap();
    review
}

fn waiting_review_row(id: &str, number: i64) -> fleet::storage::db::SlackReview {
    use fleet::storage::db::{SlackReview, SlackReviewExecutor};
    SlackReview {
        thread: id.into(),
        channel: "C1".into(),
        root_ts: "1.0".into(),
        request_ts: format!("1.{number}"),
        repo: "o/r".into(),
        number,
        head: "a".repeat(40),
        reviewer: "me".into(),
        own: false,
        baseline_review: 42,
        executor: SlackReviewExecutor::Thread,
        receipt: None,
        created_at: "2026-12-22T10:00:00.000Z".into(),
        verify_started_at: None,
        result: None,
        reaction: "pending".into(),
        reacted_at: None,
    }
}

/// A request of the owner in the Slack thread 9.0.
fn asked_review(repo: &str, number: i64, reviewer: &str) -> fleet::storage::db::SlackReview {
    fleet::storage::db::SlackReview {
        thread: String::new(),
        channel: "C9".into(),
        root_ts: "9.0".into(),
        request_ts: "9.1".into(),
        repo: repo.into(),
        number,
        head: "a".repeat(40),
        reviewer: reviewer.into(),
        own: false,
        baseline_review: 42,
        executor: fleet::storage::db::SlackReviewExecutor::Thread,
        receipt: None,
        created_at: "2026-12-22T10:00:30.000Z".into(),
        verify_started_at: None,
        result: None,
        reaction: "pending".into(),
        reacted_at: None,
    }
}

fn review_discussion(id: &str) -> NewThread {
    let mut thread = new_thread(id);
    thread.slug = id.into();
    thread.kind = Some(fleet::storage::db::ThreadKind::Discussion);
    thread
}

const DUE: &str = "2026-12-22T10:01:00.000Z";

// it: the next attempt takes over the request, its messages, its count and its follow-up; a request
// that waits for nothing keeps its discussion, and nothing of the refused start stays
#[test]
fn another_attempt_takes_over_the_review_request() {
    use fleet::storage::db::{SlackReview, SlackStart};
    let dir = temp_dir();
    let storage = open(&db_path(&dir));
    let first = waiting_review(&storage, "first", 7);
    let neighbor = waiting_review(&storage, "neighbor", 8);
    for id in ["first", "neighbor"] {
        assert!(storage.attach_slack_review_source(id, "C2", "9.0").unwrap());
    }
    storage.open_review_followup(&first, 1, 2).unwrap();
    storage
        .begin_slack_review_verification("first", DUE)
        .unwrap();
    assert!(
        storage
            .schedule_slack_review_retry("first", DUE, "lost", true)
            .unwrap()
    );
    let retry = |from: &str, id: &str, number: i64| {
        let review = SlackReview {
            thread: id.into(),
            number,
            head: "b".repeat(40),
            baseline_review: 99,
            request_ts: "ignored".into(),
            ..first.clone()
        };
        storage.record_thread_with_slack(
            &review_discussion(id),
            Some(&SlackStart::ReviewRetry {
                from: from.into(),
                review: Box::new(review),
            }),
        )
    };
    for (from, id, number) in [
        ("neighbor", "refused-1", 8),
        ("absent", "refused-2", 7),
        ("first", "refused-3", 8),
    ] {
        assert!(retry(from, id, number).is_err(), "{id}");
        assert!(storage.thread(id).unwrap().is_none(), "{id}");
    }
    assert!(
        retry("first", "refused-running", 7).is_err(),
        "its discussion still runs"
    );
    let failed = fleet::storage::db::ThreadState::Failed;
    storage
        .set_thread_state("first", failed, &Default::default())
        .unwrap();
    retry("first", "second", 7).unwrap();
    assert!(
        retry("second", "refused-4", 7).is_err(),
        "a running attempt is not replaced"
    );

    assert_eq!(
        storage.slack_review_moved_to("first").unwrap().as_deref(),
        Some("second")
    );
    assert!(storage.slack_review_moved_to("second").unwrap().is_none());
    assert!(storage.slack_review("first").unwrap().is_none());
    let moved = storage.slack_review("second").unwrap().unwrap();
    assert_eq!(
        moved,
        SlackReview {
            thread: "second".into(),
            head: "b".repeat(40),
            ..first
        }
    );
    let sources = |id: &str| storage.slack_review_sources(id).unwrap().len();
    assert_eq!((sources("first"), sources("second")), (0, 1));
    let waiting = storage.slack_review_retry("second").unwrap().unwrap();
    assert_eq!((waiting.attempt, waiting.due_at), (1, None));
    assert_eq!(waiting.result, "lost");
    let followup = storage.open_review_followups().unwrap().pop().unwrap();
    assert_eq!(followup.thread, "second");
    assert_eq!(
        followup.verified_head,
        "a".repeat(40),
        "nothing is read before the session opens"
    );
    let working = fleet::storage::db::ThreadState::Working;
    for (delivered, expected) in [
        (false, ("a".repeat(40), 1)),
        (true, ("b".repeat(40), 9_000)),
    ] {
        if delivered {
            storage
                .set_thread_state("second", working, &Default::default())
                .unwrap();
        }
        storage
            .cover_review_followups("second", &"b".repeat(40), 9_000)
            .unwrap();
        let followup = storage.open_review_followups().unwrap().pop().unwrap();
        assert_eq!((followup.verified_head, followup.verified_at), expected);
    }
    assert_eq!(storage.slack_review("neighbor").unwrap().unwrap(), neighbor);
}

// it: an attempt under another GitHub account ignores what that account said before it
#[test]
fn another_attempt_by_another_reviewer_has_its_own_baseline() {
    use fleet::storage::db::{SlackReview, SlackStart, ThreadState};
    for (reviewer, baseline) in [("ME", 42), ("other", 99)] {
        let dir = temp_dir();
        let storage = open(&db_path(&dir));
        let first = waiting_review(&storage, "first", 7);
        storage
            .set_thread_state("first", ThreadState::Failed, &Default::default())
            .unwrap();
        storage
            .schedule_slack_review_retry("first", DUE, "lost", true)
            .unwrap();
        let review = SlackReview {
            thread: "second".into(),
            reviewer: reviewer.into(),
            baseline_review: 99,
            ..first
        };
        storage
            .record_thread_with_slack(
                &review_discussion("second"),
                Some(&SlackStart::ReviewRetry {
                    from: "first".into(),
                    review: Box::new(review),
                }),
            )
            .unwrap();
        let moved = storage.slack_review("second").unwrap().unwrap();
        assert_eq!(moved.baseline_review, baseline, "{reviewer}");
    }
}

// it: every discussion a request went through leads to the one that carries it, until it settles
#[test]
fn every_earlier_discussion_leads_to_the_one_that_runs_the_review() {
    use fleet::storage::db::{SlackReview, SlackStart, ThreadState};
    let dir = temp_dir();
    let storage = open(&db_path(&dir));
    let first = waiting_review(&storage, "first", 7);
    for (from, id) in [("first", "second"), ("second", "third")] {
        storage
            .set_thread_state(from, ThreadState::Failed, &Default::default())
            .unwrap();
        storage
            .schedule_slack_review_retry(from, DUE, "lost", true)
            .unwrap();
        let review = SlackReview {
            thread: id.into(),
            ..first.clone()
        };
        storage
            .record_thread_with_slack(
                &review_discussion(id),
                Some(&SlackStart::ReviewRetry {
                    from: from.into(),
                    review: Box::new(review),
                }),
            )
            .unwrap();
    }
    let leads = |id: &str| storage.slack_review_moved_to(id).unwrap();
    assert_eq!(leads("first").as_deref(), Some("third"));
    assert_eq!(leads("second").as_deref(), Some("third"));
    assert!(leads("third").is_none());
    assert!(
        storage
            .finish_slack_review_reaction("third", false, DUE, 0)
            .unwrap()
    );
    assert!(leads("first").is_none());
}

// it: a request that waits looks only at reviews of its PR asked after it: one without a result, or
// a clean one of the same commit
#[test]
fn only_a_later_review_of_the_same_commit_answers_a_waiting_request() {
    let dir = temp_dir();
    let storage = open(&db_path(&dir));
    let run = waiting_review(&storage, "first", 7);
    let mut later = waiting_review(&storage, "later", 8);
    let raw = rusqlite::Connection::open(db_path(&dir)).unwrap();
    let head = "a".repeat(40);
    let read = || storage.later_slack_review(&run, &head).unwrap();
    assert_eq!(read(), None, "another PR");
    raw.execute(
        "UPDATE slack_reviews SET number = 7, repo = 'O/R' WHERE thread = 'later'",
        [],
    )
    .unwrap();
    assert_eq!(read(), None, "asked at the same time");
    later.created_at = "2026-12-22T10:00:01.000Z".into();
    raw.execute(
        "UPDATE slack_reviews SET created_at = ? WHERE thread = 'later'",
        [&later.created_at],
    )
    .unwrap();
    assert_eq!(read(), Some(None), "it runs");
    let clean = r#"{"verdict":"clean","summary":"ok","review_url":null}"#;
    for (result, answers) in [
        (clean, true),
        (r#"{"verdict":"failed"}"#, false),
        ("x", false),
    ] {
        raw.execute(
            "UPDATE slack_reviews SET result = ? WHERE thread = 'later'",
            [result],
        )
        .unwrap();
        assert_eq!(read(), answers.then(|| Some(clean.to_string())), "{result}");
    }
    raw.execute(
        "UPDATE slack_reviews SET result = ? WHERE thread = 'later'",
        [clean],
    )
    .unwrap();
    let pushed = storage.later_slack_review(&run, &"b".repeat(40)).unwrap();
    assert_eq!(pushed, None, "the PR moved");
}

// it: after a push the owner's request joins the review still running; a follow-up run does not,
// nor does any request join one that ended on the older commit
#[test]
fn only_the_owner_joins_a_running_review_of_an_older_commit() {
    use fleet::storage::db::{Resolved, ThreadResolution};
    let dir = temp_dir();
    let storage = open(&db_path(&dir));
    for (id, number) in [("resolved", 7), ("told", 8)] {
        waiting_review(&storage, id, number);
        let joined = |asked| {
            storage
                .pending_slack_review_for("O/R", number, &"b".repeat(40), "Me", asked)
                .unwrap()
                .map(|run| run.thread)
        };
        assert_eq!(joined(true).as_deref(), Some(id));
        assert_eq!(joined(false), None);
        if id == "told" {
            storage.set_slack_review_result(id, "clean").unwrap();
        } else {
            let done = Resolved {
                resolution: ThreadResolution::Done,
                kept: None,
                head: None,
            };
            fail_thread(&storage, id);
            assert!(storage.resolve_thread(id, &done).unwrap().is_some());
        }
        assert_eq!(joined(true), None, "{id}");
        let same = storage
            .pending_slack_review_for("o/r", number, &"a".repeat(40), "me", true)
            .unwrap();
        assert!(same.is_some(), "{id}");
    }
}

// it: with two reviews of a PR running, the owner's request joins the one of the commit asked for,
// not the oldest
#[test]
fn a_request_joins_the_running_review_of_its_own_commit_first() {
    let dir = temp_dir();
    let storage = open(&db_path(&dir));
    waiting_review(&storage, "first", 7);
    let second = fleet::storage::db::SlackReview {
        request_ts: "9.1".into(),
        head: "b".repeat(40),
        created_at: "2026-12-22T11:00:00.000Z".into(),
        ..waiting_review_row("second", 7)
    };
    let start = fleet::storage::db::SlackStart::Review(Box::new(second));
    storage
        .record_thread_with_slack(&review_discussion("second"), Some(&start))
        .unwrap();
    for (head, thread) in [("b", "second"), ("a", "first"), ("c", "first")] {
        let joined = storage
            .pending_slack_review_for("o/r", 7, &head.repeat(40), "me", true)
            .unwrap();
        assert_eq!(joined.unwrap().thread, thread, "{head}");
    }
}

// it: each scheduled attempt counts, a postponed one does not; a verdict that left for Slack, or
// may have, is never taken back
#[test]
fn a_review_waits_for_its_next_attempt_only_while_its_verdict_is_unsent() {
    let dir = temp_dir();
    let storage = open(&db_path(&dir));
    for (id, number) in [("sent", 7), ("sending", 8), ("done", 9), ("waiting", 10)] {
        waiting_review(&storage, id, number);
        storage.set_slack_review_result(id, "error").unwrap();
    }
    storage
        .insert_slack_post(&NewSlackPost {
            channel: "C1".into(),
            ts: "3.1".into(),
            kind: SlackKind::Review,
            item: "sent".into(),
            thread: Some("sent".into()),
            generation: String::new(),
            posted_at: DUE.into(),
        })
        .unwrap();
    storage
        .begin_slack_sending(SlackKind::Review, "sending", "", "C1", DUE)
        .unwrap();
    let last = storage.slack_review_sources("done").unwrap()[0].id;
    assert!(
        storage
            .finish_slack_review_reaction("done", false, DUE, last)
            .unwrap()
    );
    for id in ["sent", "sending", "done"] {
        assert!(
            !storage
                .schedule_slack_review_retry(id, DUE, "e", true)
                .unwrap(),
            "{id}"
        );
        assert!(storage.slack_review_retry(id).unwrap().is_none(), "{id}");
        assert_eq!(
            storage.slack_review(id).unwrap().unwrap().result.as_deref(),
            Some("error"),
            "{id}"
        );
    }
    for attempt in 1..=2 {
        assert!(
            storage
                .schedule_slack_review_retry("waiting", DUE, "e", true)
                .unwrap()
        );
        let row = storage.slack_review_retry("waiting").unwrap().unwrap();
        assert_eq!((row.attempt, row.due_at.as_deref()), (attempt, Some(DUE)));
    }
    assert_eq!(
        storage.slack_review("waiting").unwrap().unwrap().result,
        None
    );
    let later = "2026-12-22T10:06:00.000Z";
    storage
        .postpone_slack_review_retry("waiting", later)
        .unwrap();
    let row = storage.slack_review_retry("waiting").unwrap().unwrap();
    assert_eq!((row.attempt, row.due_at.as_deref()), (2, Some(later)));
    storage
        .end_slack_review_retry("waiting", &"c".repeat(40), None)
        .unwrap();
    storage
        .postpone_slack_review_retry("waiting", later)
        .unwrap();
    let row = storage.slack_review_retry("waiting").unwrap().unwrap();
    assert_eq!((row.attempt, row.due_at), (2, None));
    assert_eq!(
        storage.slack_review("waiting").unwrap().unwrap().head,
        "c".repeat(40)
    );
}

// it: a run that never opened costs no attempt; the end of the wait is stored with the result that
// closes the review, which replaces no verdict
#[test]
fn a_review_that_stops_waiting_keeps_the_result_that_closes_it() {
    let dir = temp_dir();
    let storage = open(&db_path(&dir));
    waiting_review(&storage, "waiting", 7);
    for (counted, attempt) in [(false, 0), (true, 1), (false, 1)] {
        assert!(
            storage
                .schedule_slack_review_retry("waiting", DUE, "e", counted)
                .unwrap()
        );
        let row = storage.slack_review_retry("waiting").unwrap().unwrap();
        assert_eq!(row.attempt, attempt);
    }
    for (result, kept) in [
        (None, None),
        (Some("over"), Some("over")),
        (Some("late"), Some("over")),
    ] {
        storage
            .end_slack_review_retry("waiting", &"c".repeat(40), result)
            .unwrap();
        let row = storage.slack_review_retry("waiting").unwrap().unwrap();
        assert_eq!(row.due_at, None);
        let review = storage.slack_review("waiting").unwrap().unwrap();
        assert_eq!(review.result.as_deref(), kept);
    }
}

// it: asking again starts the waiting attempt of this PR now, for the account gh uses at that time;
// another PR is left alone
#[test]
fn asking_again_starts_the_waiting_review_now() {
    let dir = temp_dir();
    let storage = open(&db_path(&dir));
    for (id, number) in [("waiting", 7), ("neighbor", 8)] {
        waiting_review(&storage, id, number);
        fail_thread(&storage, id);
        assert!(
            storage
                .schedule_slack_review_retry(id, DUE, "e", true)
                .unwrap()
        );
    }
    let now = "2026-12-22T10:00:30.000Z";
    let ask = |number: i64, reviewer: &str| {
        storage
            .hasten_slack_review_retry(&asked_review("O/R", number, reviewer), now)
            .unwrap()
    };
    assert_eq!(ask(9, "me"), None);
    assert_eq!(ask(7, "other").as_deref(), Some("waiting"));
    let reviewer = |id: &str| storage.slack_review(id).unwrap().unwrap().reviewer;
    assert_eq!(
        (reviewer("waiting"), reviewer("neighbor")),
        ("other".into(), "me".into())
    );
    let row = |id: &str| {
        let row = storage.slack_review_retry(id).unwrap().unwrap();
        (row.attempt, row.due_at)
    };
    assert_eq!(row("waiting"), (0, Some(now.to_string())));
    assert_eq!(row("neighbor"), (1, Some(DUE.to_string())));

    for id in ["waiting", "neighbor"] {
        storage
            .resolve_thread(
                id,
                &Resolved {
                    resolution: ThreadResolution::Owner,
                    head: None,
                    kept: None,
                },
            )
            .unwrap();
        storage.set_resolve_reason(id, Some("abandoned")).unwrap();
    }
    ask(7, "me");
    let reason = |id: &str| storage.thread(id).unwrap().unwrap().resolve_reason;
    assert_eq!(reason("waiting").as_deref(), Some("retried"));
    assert_eq!(reason("neighbor").as_deref(), Some("abandoned"));
}

// it: asking again starts a review that failed or that the owner stopped, as long as its end was
// not told and it left no verdict; its end told meanwhile does not close the new request
#[test]
fn asking_again_starts_an_ended_review_nobody_was_told_about() {
    let dir = temp_dir();
    let storage = open(&db_path(&dir));
    let now = "2026-12-22T10:00:30.000Z";
    let failed = r#"{"verdict":"failed","summary":"lost","review_url":null}"#;
    let approved = r#"{"verdict":"approved","summary":"ok","review_url":null}"#;
    let cases = [
        ("failed", Some(failed), None, true),
        ("lost", None, None, true),
        ("stopped", None, Some(Some("abandoned")), true),
        ("ended", Some(failed), Some(None), true),
        ("approved", Some(approved), None, false),
        (
            "approved-stopped",
            Some(approved),
            Some(Some("abandoned")),
            false,
        ),
        ("told", Some(failed), None, false),
        ("telling", Some(failed), None, false),
    ];
    for (number, (id, result, resolved, starts)) in (7..).zip(cases) {
        waiting_review(&storage, id, number);
        for source in storage.slack_review_sources(id).unwrap() {
            storage.mark_slack_review_source_reset(source.id).unwrap();
        }
        storage
            .begin_slack_review_verification(id, "2026-12-22T10:00:10.000Z")
            .unwrap();
        fail_thread(&storage, id);
        if let Some(result) = result {
            storage.set_slack_review_result(id, result).unwrap();
        }
        if let Some(reason) = resolved {
            storage
                .resolve_thread(
                    id,
                    &Resolved {
                        resolution: ThreadResolution::Owner,
                        head: None,
                        kept: None,
                    },
                )
                .unwrap();
            storage.set_resolve_reason(id, reason).unwrap();
        }
        if id == "told" {
            storage
                .insert_slack_post(&NewSlackPost {
                    channel: "C1".into(),
                    ts: "3.1".into(),
                    kind: SlackKind::Review,
                    item: id.into(),
                    thread: Some(id.into()),
                    generation: String::new(),
                    posted_at: DUE.into(),
                })
                .unwrap();
        }
        if id == "telling" {
            storage
                .begin_slack_sending(SlackKind::Review, id, "", "C1", DUE)
                .unwrap();
        }
        let asked = storage
            .hasten_slack_review_retry(&asked_review("o/r", number, "me"), now)
            .unwrap();
        assert_eq!(asked.as_deref(), starts.then_some(id), "{id}");
        let due = storage
            .slack_review_retry(id)
            .unwrap()
            .map(|row| (row.attempt, row.due_at));
        assert_eq!(due, starts.then(|| (0, Some(now.to_string()))), "{id}");
        let last = |id: &str| storage.slack_review_sources(id).unwrap().pop().unwrap().id;
        if starts {
            let review = storage.slack_review(id).unwrap().unwrap();
            assert_eq!(
                (
                    review.created_at.as_str(),
                    review.result,
                    review.verify_started_at
                ),
                (now, None, None),
                "{id}"
            );
            let shown = storage.slack_review_sources(id).unwrap();
            assert_eq!(
                shown.iter().any(|s| s.reset_status),
                result.is_some(),
                "{id}"
            );
            assert!(
                result.is_none() || shown.iter().all(|s| !s.eyes_done),
                "{id}"
            );
        }
        assert_eq!(
            storage
                .finish_slack_review_reaction(id, false, DUE, last(id))
                .unwrap(),
            !starts,
            "{id}"
        );
    }
}

// it: a request joins the review that runs, even on an older commit, which gets its attempts and
// time back, not the older one that waits
#[test]
fn asking_again_joins_the_review_that_runs_even_on_an_older_commit() {
    for head in ["a", "b"] {
        let dir = temp_dir();
        let storage = open(&db_path(&dir));
        let now = "2026-12-22T10:00:30.000Z";
        for id in ["waiting", "running"] {
            let mut review = waiting_review_row(id, 7);
            review.request_ts = format!("1.{id}");
            storage
                .record_thread_with_slack(
                    &review_discussion(id),
                    Some(&fleet::storage::db::SlackStart::Review(Box::new(review))),
                )
                .unwrap();
        }
        fail_thread(&storage, "waiting");
        assert!(
            storage
                .schedule_slack_review_retry("waiting", DUE, "e", true)
                .unwrap()
        );
        let asked = fleet::storage::db::SlackReview {
            head: head.repeat(40),
            ..asked_review("O/R", 7, "ME")
        };
        let found = storage.hasten_slack_review_retry(&asked, now).unwrap();
        assert_eq!(found.as_deref(), Some("running"));
        let created = |id: &str| storage.slack_review(id).unwrap().unwrap().created_at;
        assert_eq!(created("running"), now);
        assert_ne!(created("waiting"), now);
        let due = storage
            .slack_review_retry("waiting")
            .unwrap()
            .unwrap()
            .due_at;
        assert_eq!(due.as_deref(), Some(DUE));
    }
}

// it: asking again after a push follows the running review once, in its own Slack thread, else in
// the thread of whoever asked from Slack, else for the terminal
#[test]
fn asking_again_after_a_push_follows_the_running_review() {
    let now = "2026-12-22T10:00:30.000Z";
    let at = fleet::time::parse_ms(now).unwrap();
    let slack = ("C9", "9.0", "9.1");
    let terminal = ("", "local-9", "local-9");
    let terminal_again = ("", "local-8", "local-8");
    let own = ("C1", "1.0", "1.1");
    for (running, head, askers, followed) in [
        (terminal, "b", vec![slack, slack], Some(slack)),
        (
            terminal,
            "b",
            vec![terminal],
            Some(("", "local-9", "local-9")),
        ),
        (
            terminal,
            "b",
            vec![terminal, terminal_again],
            Some(("", "local-8", "local-8")),
        ),
        (terminal, "b", vec![terminal, slack], Some(slack)),
        (terminal, "b", vec![slack, terminal], Some(slack)),
        (terminal, "a", vec![slack], None),
        (own, "b", vec![slack, terminal], Some(own)),
        (own, "b", vec![terminal, slack], Some(own)),
        (
            ("C1", "1.0", "followup-1"),
            "b",
            vec![slack],
            Some(("C1", "1.0", "1.0")),
        ),
        (own, "a", vec![slack], None),
    ] {
        let case = format!("{running:?} {head} {askers:?}");
        let dir = temp_dir();
        let storage = open(&db_path(&dir));
        let row = fleet::storage::db::SlackReview {
            channel: running.0.into(),
            root_ts: running.1.into(),
            request_ts: running.2.into(),
            ..waiting_review_row("running", 7)
        };
        storage
            .record_thread_with_slack(
                &review_discussion("running"),
                Some(&fleet::storage::db::SlackStart::Review(Box::new(row))),
            )
            .unwrap();
        for asker in askers {
            let asked = fleet::storage::db::SlackReview {
                channel: asker.0.into(),
                root_ts: asker.1.into(),
                request_ts: asker.2.into(),
                head: head.repeat(40),
                ..asked_review("o/r", 7, "me")
            };
            let found = storage.hasten_slack_review_retry(&asked, now).unwrap();
            assert_eq!(found.as_deref(), Some("running"), "{case}");
        }
        let open = storage.open_review_followups().unwrap();
        assert_eq!(open.len(), usize::from(followed.is_some()), "{case}");
        for (f, place) in open.iter().zip(followed) {
            assert_eq!(
                (
                    f.channel.as_str(),
                    f.root_ts.as_str(),
                    f.request_ts.as_str()
                ),
                place,
                "{case}"
            );
            assert_eq!(
                (f.thread.as_str(), f.verified_head.as_str(), f.verified_at),
                ("running", "a".repeat(40).as_str(), at),
                "{case}"
            );
        }
    }
}

// it: a request made during an automatic run gives its follow-up all its runs back, and opens it
// again when it stopped
#[test]
fn asking_again_gives_a_follow_up_its_runs_back() {
    let dir = temp_dir();
    let storage = open(&db_path(&dir));
    let running = waiting_review_row("running", 7);
    let start = fleet::storage::db::SlackStart::Review(Box::new(running.clone()));
    storage
        .record_thread_with_slack(&review_discussion("running"), Some(&start))
        .unwrap();
    storage.open_review_followup(&running, 1, 1).unwrap();
    let mut spent = storage.open_review_followups().unwrap().remove(0);
    spent.runs = 5;
    storage.save_review_followup(&spent).unwrap();
    let asked = fleet::storage::db::SlackReview {
        head: "b".repeat(40),
        ..asked_review("o/r", 7, "me")
    };
    let now = "2026-12-22T10:00:30.000Z";
    storage.hasten_slack_review_retry(&asked, now).unwrap();
    spent.runs = 0;
    assert_eq!(storage.open_review_followups().unwrap(), [spent]);

    storage
        .close_review_followup("C1", "1.0", "o/r", 7, "expired")
        .unwrap();
    storage.hasten_slack_review_retry(&asked, now).unwrap();
    assert_eq!(storage.open_review_followups().unwrap().len(), 1);
}

// it: a review asked outside Slack that failed answers in the Slack thread that asks for it again,
// whose message may show an earlier review; one asked in Slack keeps its own thread, and so does
// one whose message still has to show another review
#[test]
fn asking_in_slack_takes_over_a_review_asked_outside_it() {
    let now = "2026-12-22T10:00:30.000Z";
    for (case, channel, earlier, adopted) in [
        ("cli", "", None, true),
        ("slack", "C1", None, false),
        ("settled", "", Some(true), true),
        ("pending", "", Some(false), false),
    ] {
        let dir = temp_dir();
        let storage = open(&db_path(&dir));
        let record = |review: fleet::storage::db::SlackReview| {
            storage
                .record_thread_with_slack(
                    &review_discussion(&review.thread.clone()),
                    Some(&fleet::storage::db::SlackStart::Review(Box::new(review))),
                )
                .unwrap();
        };
        if let Some(settled) = earlier {
            record(fleet::storage::db::SlackReview {
                thread: "earlier".into(),
                head: "b".repeat(40),
                ..asked_review("o/r", 7, "me")
            });
            if settled {
                assert!(
                    storage
                        .finish_slack_review_reaction("earlier", false, DUE, 0)
                        .unwrap()
                );
            } else {
                storage.set_slack_review_result("earlier", "clean").unwrap();
            }
        }
        record(fleet::storage::db::SlackReview {
            channel: channel.into(),
            ..waiting_review_row("first", 7)
        });
        fail_thread(&storage, "first");
        assert!(
            storage
                .schedule_slack_review_retry("first", DUE, "e", true)
                .unwrap()
        );
        let found = storage
            .hasten_slack_review_retry(&asked_review("o/r", 7, "me"), now)
            .unwrap();
        assert_eq!(found.as_deref(), Some("first"), "{case}");
        let first = storage.slack_review("first").unwrap().unwrap();
        let anchor = (
            first.channel.as_str(),
            first.root_ts.as_str(),
            first.request_ts.as_str(),
        );
        let expected = if adopted {
            ("C9", "9.0", "9.1")
        } else {
            (channel, "1.0", "1.7")
        };
        assert_eq!(anchor, expected, "{case}");
        let shown: Vec<String> = storage
            .slack_review_sources("first")
            .unwrap()
            .into_iter()
            .filter(|source| source.reset_status && !source.eyes_done)
            .map(|source| source.ts)
            .collect();
        let expected: &[&str] = if adopted { &["9.0", "9.1"] } else { &[] };
        assert_eq!(shown, expected, "{case}");
        // A request without a Slack message changes nothing to where it answers.
        let local = fleet::storage::db::SlackReview {
            channel: String::new(),
            root_ts: "local-1".into(),
            request_ts: "local-1".into(),
            ..asked_review("o/r", 7, "me")
        };
        storage.hasten_slack_review_retry(&local, now).unwrap();
        let again = storage.slack_review("first").unwrap().unwrap();
        assert_eq!(again.request_ts, first.request_ts, "{case}");
    }
}

// it: Slack adopting a running, retrying or simultaneously admitted local review merges into a
// single Slack-anchored follow-up
#[test]
fn adopting_a_running_or_retrying_local_review_merges_into_a_single_slack_followup() {
    let dir = temp_dir();
    let storage = open(&db_path(&dir));
    let now = "2026-12-22T10:00:30.000Z";
    let local_row = fleet::storage::db::SlackReview {
        channel: String::new(),
        root_ts: "local-1".into(),
        request_ts: "local-1".into(),
        ..waiting_review_row("first", 7)
    };
    storage
        .record_thread_with_slack(
            &review_discussion("first"),
            Some(&fleet::storage::db::SlackStart::Review(Box::new(
                local_row.clone(),
            ))),
        )
        .unwrap();
    storage
        .open_review_followup(&local_row, 1_000, 2_000)
        .unwrap();
    let mut spent = storage.open_review_followups().unwrap().remove(0);
    spent.runs = 3;
    storage.save_review_followup(&spent).unwrap();

    // Slack asks for the same head while the local review is running.
    let slack = fleet::storage::db::SlackReview {
        channel: "C9".into(),
        root_ts: "9.0".into(),
        request_ts: "9.1".into(),
        ..asked_review("o/r", 7, "me")
    };
    assert_eq!(
        storage
            .hasten_slack_review_retry(&slack, now)
            .unwrap()
            .as_deref(),
        Some("first")
    );
    let updated = storage.slack_review("first").unwrap().unwrap();
    assert_eq!(
        (
            updated.channel.as_str(),
            updated.root_ts.as_str(),
            updated.request_ts.as_str()
        ),
        ("C9", "9.0", "9.1")
    );
    let open = storage.open_review_followups().unwrap();
    assert_eq!(open.len(), 1);
    assert_eq!(
        (
            open[0].channel.as_str(),
            open[0].root_ts.as_str(),
            open[0].request_ts.as_str(),
            open[0].thread.as_str(),
            open[0].runs,
            open[0].verified_at
        ),
        ("C9", "9.0", "9.1", "first", 0, 1_000)
    );

    // Simultaneous admission race helper adopts a pending local review + migrates its follow-up,
    // and is a no-op once a Slack channel is already set.
    let second_local = fleet::storage::db::SlackReview {
        channel: String::new(),
        root_ts: "local-2".into(),
        request_ts: "local-2".into(),
        ..waiting_review_row("second", 8)
    };
    storage
        .record_thread_with_slack(
            &review_discussion("second"),
            Some(&fleet::storage::db::SlackStart::Review(Box::new(
                second_local.clone(),
            ))),
        )
        .unwrap();
    storage
        .open_review_followup(&second_local, 3_000, 4_000)
        .unwrap();
    assert!(
        storage
            .adopt_running_local_review("second", "C8", "8.0", "8.1", "o/r", 8)
            .unwrap()
    );
    assert!(
        !storage
            .adopt_running_local_review("second", "C7", "7.0", "7.1", "o/r", 8)
            .unwrap()
    );
    let pr8: Vec<_> = storage
        .open_review_followups()
        .unwrap()
        .into_iter()
        .filter(|f| f.number == 8)
        .collect();
    assert_eq!(pr8.len(), 1);
    assert_eq!(
        (pr8[0].channel.as_str(), pr8[0].root_ts.as_str()),
        ("C8", "8.0")
    );

    // A pending local review whose verdict is already stored (before settlement) is also adopted.
    let stored_local = fleet::storage::db::SlackReview {
        channel: String::new(),
        root_ts: "local-3".into(),
        request_ts: "local-3".into(),
        ..waiting_review_row("third", 9)
    };
    storage
        .record_thread_with_slack(
            &review_discussion("third"),
            Some(&fleet::storage::db::SlackStart::Review(Box::new(
                stored_local.clone(),
            ))),
        )
        .unwrap();
    storage
        .set_slack_review_result(
            "third",
            r#"{"verdict":"changes-requested","summary":"1 finding","review_url":null}"#,
        )
        .unwrap();
    storage
        .open_review_followup(&stored_local, 5_000, 6_000)
        .unwrap();
    assert!(
        storage
            .adopt_running_local_review("third", "C6", "6.0", "6.1", "o/r", 9)
            .unwrap()
    );
    let adopted_third = storage.slack_review("third").unwrap().unwrap();
    assert_eq!(
        (
            adopted_third.channel.as_str(),
            adopted_third.root_ts.as_str(),
            adopted_third.request_ts.as_str()
        ),
        ("C6", "6.0", "6.1")
    );
    let pr9: Vec<_> = storage
        .open_review_followups()
        .unwrap()
        .into_iter()
        .filter(|f| f.number == 9)
        .collect();
    assert_eq!(pr9.len(), 1);
    assert_eq!(
        (pr9[0].channel.as_str(), pr9[0].root_ts.as_str()),
        ("C6", "6.0")
    );
}

// it: retention prune keeps a resolved review thread while an open follow-up points to it so
// project-scoped context never loses its project, and prunes it once the follow-up closes
#[test]
fn prune_keeps_review_thread_while_its_followup_is_open() {
    let dir = temp_dir();
    let storage = open(&db_path(&dir));
    let row = fleet::storage::db::SlackReview {
        channel: String::new(),
        root_ts: "local-1".into(),
        request_ts: "local-1".into(),
        ..waiting_review_row("th-kept", 7)
    };
    storage
        .record_thread_with_slack(
            &review_discussion("th-kept"),
            Some(&fleet::storage::db::SlackStart::Review(Box::new(
                row.clone(),
            ))),
        )
        .unwrap();
    storage
        .set_thread_state(
            "th-kept",
            fleet::storage::db::ThreadState::Working,
            &fleet::storage::db::ThreadFields::default(),
        )
        .unwrap();
    assert!(
        storage
            .resolve_thread(
                "th-kept",
                &fleet::storage::db::Resolved {
                    resolution: fleet::storage::db::ThreadResolution::Done,
                    head: None,
                    kept: None,
                },
            )
            .unwrap()
            .is_some()
    );
    assert!(
        storage
            .finish_slack_review_reaction("th-kept", false, "2026-12-22T10:05:00.000Z", 0)
            .unwrap()
    );
    storage.open_review_followup(&row, 1_000, 2_000).unwrap();

    let future = "2099-01-01T00:00:00.000Z";
    storage.prune(future).unwrap();
    assert!(
        storage.thread("th-kept").unwrap().is_some(),
        "thread kept while follow-up is open"
    );

    let snapshot = storage.thread("th-kept").unwrap().unwrap();
    let mut allowed = std::collections::HashSet::new();
    allowed.insert("th-kept".to_string());
    let report = storage
        .prune_threads(&[snapshot], &allowed, i64::MAX, false)
        .unwrap();
    assert!(report.removed.is_empty());
    assert_eq!(
        report.retained.get("th-kept").map(String::as_str),
        Some("open review follow-up")
    );
    assert!(
        storage.thread("th-kept").unwrap().is_some(),
        "manual thread prune protects open review follow-up"
    );

    storage
        .close_review_followup("", "local-1", "o/r", 7, "merged or closed")
        .unwrap();
    storage.prune(future).unwrap();
    assert!(
        storage.thread("th-kept").unwrap().is_none(),
        "thread pruned once follow-up closes"
    );

    // An undelivered local diagnostic keeps both its review and thread past retention, and once
    // delivered its diagnostic receipt is retained for as long as the review stays open so it is
    // never replayed after retention.
    let diag_row = fleet::storage::db::SlackReview {
        channel: String::new(),
        root_ts: "local-diag".into(),
        request_ts: "local-diag".into(),
        ..waiting_review_row("th-diag", 11)
    };
    storage
        .record_thread_with_slack(
            &review_discussion("th-diag"),
            Some(&fleet::storage::db::SlackStart::Review(Box::new(
                diag_row.clone(),
            ))),
        )
        .unwrap();
    storage
        .set_thread_state(
            "th-diag",
            fleet::storage::db::ThreadState::Working,
            &fleet::storage::db::ThreadFields::default(),
        )
        .unwrap();
    storage
        .resolve_thread(
            "th-diag",
            &fleet::storage::db::Resolved {
                resolution: fleet::storage::db::ThreadResolution::Done,
                head: None,
                kept: None,
            },
        )
        .unwrap();
    storage
        .set_slack_review_result(
            "th-diag",
            r#"{"verdict":"inconclusive","summary":"lost","review_url":null}"#,
        )
        .unwrap();
    storage
        .finish_slack_review_reaction("th-diag", true, "2026-12-22T10:05:00.000Z", 0)
        .unwrap();
    storage.prune(future).unwrap();
    assert_eq!(
        storage.undelivered_local_review_diagnostics().unwrap(),
        vec!["th-diag".to_string()],
        "undelivered diagnostic survives retention"
    );
    assert!(storage.thread("th-diag").unwrap().is_some());

    // Record delivery receipt and open a follow-up that keeps the review row alive: pruning must
    // retain the diagnostic receipt so it is never replayed.
    storage
        .open_review_followup(&diag_row, 1_000, 2_000)
        .unwrap();
    storage
        .insert_slack_post(&fleet::storage::db::NewSlackPost {
            channel: "D0DM".into(),
            ts: "11.1".into(),
            kind: fleet::storage::db::SlackKind::Review,
            item: "th-diag".into(),
            thread: Some("th-diag".into()),
            generation: "diagnostic".into(),
            posted_at: "2026-12-22T10:06:00.000Z".into(),
        })
        .unwrap();
    storage
        .slack_mark_rendered(
            "D0DM",
            "11.1",
            0,
            "2026-12-22T10:06:00.000Z",
            Some("2026-12-22T10:06:00.000Z"),
        )
        .unwrap();
    storage.prune(future).unwrap();
    assert!(
        storage
            .undelivered_local_review_diagnostics()
            .unwrap()
            .is_empty(),
        "delivered diagnostic receipt survives retention and does not replay"
    );
}

// it: asking again for a review that runs gives it all its attempts and time back, not to a
// neighbor nor to a settled one
#[test]
fn asking_again_renews_a_running_review() {
    let dir = temp_dir();
    let storage = open(&db_path(&dir));
    let now = "2026-12-22T10:00:30.000Z";
    for (id, number) in [("running", 7), ("neighbor", 8), ("settled", 9)] {
        waiting_review(&storage, id, number);
        assert!(
            storage
                .schedule_slack_review_retry(id, DUE, "e", true)
                .unwrap()
        );
        storage
            .end_slack_review_retry(id, &"c".repeat(40), None)
            .unwrap();
    }
    let last = storage.slack_review_sources("settled").unwrap()[0].id;
    assert!(
        storage
            .finish_slack_review_reaction("settled", false, DUE, last)
            .unwrap()
    );
    for id in ["running", "settled"] {
        storage.renew_slack_review(id, now).unwrap();
    }
    let row = |id: &str| {
        let retry = storage.slack_review_retry(id).unwrap().unwrap();
        let created = storage.slack_review(id).unwrap().unwrap().created_at;
        (retry.attempt, retry.due_at, created == now)
    };
    assert_eq!(row("running"), (0, None, true));
    assert_eq!(row("neighbor"), (1, None, false));
    assert!(!row("settled").2);
}

// it: a failed review whose request is pending raises nothing and reads as starting while it
// waits; a settled one, and any other failed thread, still show
#[test]
fn a_waiting_review_is_not_a_failed_thread() {
    let dir = temp_dir();
    let storage = open(&db_path(&dir));
    for (id, number) in [("waiting", 7), ("settled", 8)] {
        waiting_review(&storage, id, number);
        fail_thread(&storage, id);
    }
    storage.record_thread(&review_discussion("plain")).unwrap();
    fail_thread(&storage, "plain");
    let last = storage.slack_review_sources("settled").unwrap()[0].id;
    assert!(
        storage
            .finish_slack_review_reaction("settled", false, DUE, last)
            .unwrap()
    );
    let ids = |rows: Vec<fleet::storage::db::ThreadRecord>| {
        let mut ids: Vec<String> = rows.into_iter().map(|row| row.id).collect();
        ids.sort();
        ids
    };
    assert_eq!(
        ids(storage.failed_threads("2026-01-01").unwrap()),
        ["plain", "settled"]
    );
    assert_eq!(
        ids(storage.failed_threads_for_decider().unwrap()),
        ["plain", "settled"]
    );
    let shown = || {
        storage
            .recent_slack_reviews("2026-01-01", 10)
            .unwrap()
            .items
            .into_iter()
            .map(|row| (row.review.thread, row.thread_state.unwrap().to_string()))
            .collect::<std::collections::BTreeMap<_, _>>()
    };
    assert_eq!(shown()["waiting"], "failed");
    assert!(
        storage
            .schedule_slack_review_retry(
                "waiting",
                &fleet::time::iso_string(fleet::time::now_ms()),
                "e",
                true
            )
            .unwrap()
    );
    let after = shown();
    assert_eq!(
        (after["waiting"].as_str(), after["settled"].as_str()),
        ("starting", "failed")
    );

    // An attempt nothing starts, or a failure nothing read, is told like any other.
    let hidden = |minutes: i64| {
        let ago = fleet::time::iso_string(fleet::time::now_ms() - minutes * 60_000);
        storage
            .schedule_slack_review_retry("waiting", &ago, "e", true)
            .unwrap();
        let failed = ids(storage.failed_threads("2026-01-01").unwrap());
        assert_eq!(failed, ids(storage.failed_threads_for_decider().unwrap()));
        !failed.contains(&"waiting".to_string())
    };
    assert_eq!((hidden(-120), hidden(9), hidden(11)), (true, true, false));
    assert_eq!(shown()["waiting"], "failed");

    // Its name was freed for an attempt that could not start: it is told all the same. One
    // the owner stopped is not.
    let resolved = |reason: &str| {
        rusqlite::Connection::open(db_path(&dir))
            .unwrap()
            .execute(
                "UPDATE threads SET state = 'resolved', resolve_reason = ?1 WHERE id = 'waiting'",
                [reason],
            )
            .unwrap();
    };
    let postponed = |minutes: i64| {
        let at = fleet::time::iso_string(fleet::time::now_ms() + minutes * 60_000);
        storage.postpone_slack_review_retry("waiting", &at).unwrap();
        let failed = ids(storage.failed_threads("2026-01-01").unwrap());
        assert_eq!(failed, ids(storage.failed_threads_for_decider().unwrap()));
        failed.contains(&"waiting".to_string())
    };
    resolved("abandoned");
    assert!(!postponed(-11));
    resolved("retried");
    assert!(postponed(-11));
    assert_eq!(shown()["waiting"], "failed");
    assert!(!postponed(5));
    assert_eq!(shown()["waiting"], "starting");
    let db = rusqlite::Connection::open(db_path(&dir)).unwrap();
    db.execute("DELETE FROM slack_review_retries", []).unwrap();
    assert_eq!(storage.failed_threads("2026-01-01").unwrap().len(), 2);
    db.execute(
        "UPDATE threads SET updated_at = '2026-12-01T00:00:00.000Z'",
        [],
    )
    .unwrap();
    assert_eq!(storage.failed_threads("2026-01-01").unwrap().len(), 3);
}

// it: (no TS counterpart) a database file written by the TS build opens and reads back
#[test]
fn opens_ts_database() {
    let dir = temp_dir();
    let path = db_path(&dir);
    fs::copy(fixture("ts-v23-populated.sqlite"), &path).expect("copy fixture");
    let t = |n: u32| format!("2026-10-20T00:00:{n:02}.000Z");
    let storage = open(&path);
    assert_eq!(
        storage.settings().expect("settings").schema_version,
        SCHEMA_VERSION
    );
    assert!(storage.paused().expect("paused"));

    let run = storage.run(1).expect("run").expect("run row");
    assert_eq!(run.pid, 4242);
    let alpha = storage.session("s-alpha").expect("session").expect("row");
    assert_eq!(alpha.kind, SessionKind::OneShot);
    assert_eq!(alpha.harness, "claude");
    assert_eq!(alpha.agent.as_deref(), Some("alpha"));
    assert_eq!(alpha.chain.as_deref(), Some("chain-1"));
    assert_eq!(alpha.stack, vec!["alpha"]);
    assert_eq!(alpha.pid, Some(4343));
    assert_eq!(alpha.pid_started_at_ms, Some(1792146761953.25));
    assert_eq!(alpha.outcome, Some(SessionOutcome::Ok));
    assert_eq!(alpha.exit_code, Some(0));
    assert_eq!(alpha.tokens, Some(tokens(15, 7, 2)));
    let pane_session = storage.session("s-pane").expect("session").expect("row");
    assert_eq!(pane_session.kind, SessionKind::Pane);
    assert_eq!(pane_session.harness, "codex");
    assert_eq!(pane_session.agent_name.as_deref(), Some("t1"));
    assert_eq!(pane_session.cwd.as_deref(), Some("/d/t1"));
    assert_eq!(pane_session.thread.as_deref(), Some("t1"));
    assert_eq!(pane_session.workspace_id.as_deref(), Some("w1"));
    assert_eq!(pane_session.pane_id.as_deref(), Some("w1:p1"));

    let a1 = storage.ask("a1").expect("ask").expect("row");
    assert_eq!((a1.from.as_str(), a1.to.as_str()), ("alpha", "beta"));
    assert_eq!(a1.stack, vec!["alpha", "beta"]);
    assert_eq!(a1.request, "what is 6 x 7?");
    assert_eq!(a1.status, AskStatus::Answered);
    assert_eq!(
        (a1.created_at.as_str(), a1.deadline_at.as_str()),
        (t(1).as_str(), t(31).as_str())
    );
    assert_eq!(a1.answer.as_deref(), Some("42"));
    assert_eq!(a1.answered_at, Some(t(2)));
    let a2 = storage.ask("a2").expect("ask").expect("row");
    assert_eq!(a2.to, "thread:t1");
    assert_eq!(a2.status, AskStatus::Open);
    assert_eq!(a2.typed_at, Some(t(4)));

    let q1 = storage.question("q1").expect("question").expect("row");
    assert_eq!(q1.from, QuestionFrom::Agent("alpha".to_string()));
    assert_eq!(q1.project.as_deref(), Some("p1"));
    assert_eq!(q1.text, "Ship it?");
    assert_eq!(
        q1.options,
        vec![
            QuestionOption {
                key: "y".to_string(),
                label: "Yes".to_string()
            },
            QuestionOption {
                key: "n".to_string(),
                label: "No".to_string()
            },
        ]
    );
    assert_eq!(q1.status, QuestionStatus::Answered);
    assert_eq!(q1.created_at, t(5));
    assert_eq!(
        q1.answer,
        Some(QuestionAnswer {
            key: some("y"),
            text: some("go"),
            at: t(6)
        })
    );
    let q2 = storage.question("q2").expect("question").expect("row");
    assert_eq!(q2.from, QuestionFrom::Thread("t1".to_string()));
    assert_eq!(q2.text, "Which branch?");
    assert!(q2.options.is_empty());
    assert_eq!(q2.status, QuestionStatus::Open);
    assert_eq!(q2.answer, None);

    let p1 = storage.proposal("p1").expect("proposal").expect("row");
    assert_eq!(p1.agent, "alpha");
    assert_eq!(p1.project.as_deref(), Some("p1"));
    assert_eq!(p1.tool, "fake.post");
    assert_eq!(
        p1.args,
        json!({ "text": "p1", "n": [1, 2], "nested": { "ok": true, "none": null } })
    );
    assert_eq!(p1.summary, "Post p1");
    assert_eq!(
        p1.preconditions,
        vec![Precondition::PrHead {
            repo: "o/r".to_string(),
            number: 7,
            sha: "abc".to_string()
        }]
    );
    assert_eq!(p1.status, ProposalStatus::Pending);
    assert_eq!(
        (p1.created_at.as_str(), p1.expires_at.as_str()),
        (t(8).as_str(), "2026-10-21T00:00:00.000Z")
    );
    assert_eq!((p1.decision, p1.attempts, p1.external_ref), (None, 0, None));
    let p2 = storage.proposal("p2").expect("proposal").expect("row");
    assert_eq!(p2.status, ProposalStatus::Done);
    assert_eq!(p2.decision, Some(decision(&t(9), "act")));
    assert_eq!(p2.attempts, 1);
    assert_eq!(p2.external_ref.as_deref(), Some("x:1"));
    assert_eq!(p2.settled_at, Some(t(10)));
    assert_eq!(
        p2.preconditions,
        vec![Precondition::TicketUpdated {
            key: "T-1".to_string(),
            updated_at: t(1)
        }]
    );
    let m1 = storage.proposal("m1").expect("proposal").expect("row");
    assert_eq!(m1.tool, "fleet.remember");
    assert_eq!(m1.status, ProposalStatus::Done);
    assert_eq!(m1.decision, Some(decision(&t(11), "cli")));
    assert_eq!(
        m1.preconditions,
        vec![Precondition::PrOpen {
            repo: "o/r".to_string(),
            number: 8
        }]
    );
    let p3 = storage.proposal("p3").expect("proposal").expect("row");
    assert_eq!(p3.status, ProposalStatus::Rejected);
    assert_eq!(
        p3.decision,
        Some(ProposalDecision {
            at: t(12),
            via: "cli".to_string(),
            reason: Some(RejectReason::Style),
            note: some("tone"),
        })
    );
    let memory = storage
        .memory(MemoryScope::Agent, "alpha", 100)
        .expect("memory");
    assert_eq!(memory.len(), 1);
    assert_eq!(
        (
            memory[0].id.as_str(),
            memory[0].text.as_str(),
            memory[0].created_at.as_str()
        ),
        ("m1", "remember this", t(11).as_str())
    );

    let ended = storage.last_tick("alpha").expect("last tick").expect("row");
    assert_eq!(ended.tick.id, "tick:alpha:brief:2026-10-20T11:30");
    assert_eq!(ended.tick.admitted_at, t(15));
    assert_eq!(ended.outcome, None);
    assert_eq!(
        tick_ids(&storage.open_ticks().expect("open")),
        vec!["tick:alpha:brief:2026-10-20T11:30"]
    );
    let first_tick = storage
        .ended_ticks("alpha", "brief", None, 10)
        .expect("ended");
    assert_eq!(
        first_tick,
        vec![EndedTick {
            id: "tick:alpha:brief:2026-10-20T10:30".to_string(),
            outcome: TickOutcome::Error,
            exit_code: Some(0),
        }]
    );
    assert_eq!(
        storage.schedule_cursor("alpha", "brief").expect("cursor"),
        Some(t(15))
    );
    assert!(
        storage
            .interrupted("proposal:p1:unknown")
            .expect("interrupted")
    );
    // recordBrief stamps the owner input with the brief's seenAt (T(18)), after T(17).
    assert_eq!(storage.owner_seen_at().expect("seen"), Some(t(18)));
    let brief = storage.latest_brief().expect("brief").expect("row");
    assert_eq!(
        brief,
        BriefRecord {
            id: "b1".to_string(),
            since: t(0),
            until: t(18),
            created_at: t(18),
            changes: strings(&["alpha: 1 ticks (1 error)"]),
            synthesis: Some(strings(&["one", "two"])),
            status: BriefStatus::Done,
            note: None,
        }
    );

    let t1 = thread_of(&storage, "t1");
    assert_eq!(
        (t1.repo.as_deref(), t1.branch.as_deref(), t1.base.as_deref()),
        (Some("/r"), Some("fleet/t1-t1"), Some("origin/main"))
    );
    assert_eq!(t1.state, ThreadState::Working);
    assert_eq!(t1.session_id.as_deref(), Some("s-pane"));
    assert_eq!(
        t1.pr,
        Some(ThreadPr {
            number: 7,
            url: "https://github.com/o/r/pull/7".to_string(),
            state: PrState::Open,
            waiting: some("review requested"),
        })
    );
    assert_eq!(t1.pr_ready.as_deref(), Some("abc"));
    assert!(t1.checks_passed_at.is_some());
    assert_eq!(t1.kind, ThreadKind::Thread);
    let t2 = thread_of(&storage, "t2");
    assert_eq!(
        (
            t2.parent.as_deref(),
            t2.model.as_deref(),
            t2.effort.as_deref()
        ),
        (Some("t1"), Some("opus"), Some("high"))
    );
    assert_eq!(t2.reported.as_deref(), Some("working||||"));
    let d1 = thread_of(&storage, "d1");
    assert_eq!(d1.kind, ThreadKind::Discussion);
    assert_eq!(d1.state, ThreadState::Working);
    assert_eq!(d1.done_at, Some(t(19)));
    let t3 = thread_of(&storage, "t3");
    assert_eq!(t3.state, ThreadState::Resolved);
    assert_eq!(t3.resolution, Some(ThreadResolution::Merged));
    assert_eq!(t3.resolved_head.as_deref(), Some("def"));
    assert_eq!(t3.kept.as_deref(), Some("worktree kept: x"));

    let started = storage
        .wake("t1:checks-failed:abc")
        .expect("wake")
        .expect("row");
    assert_eq!(
        (
            started.rule,
            started.cause.as_deref(),
            started.event.as_str()
        ),
        (WakeRuleName::ChecksFailed, Some("lint"), "lint")
    );
    assert_eq!(started.session_id.as_deref(), Some("s-pane"));
    assert!(started.started_at.is_some());
    let answered = storage
        .wake("t1:question-answered:q1")
        .expect("wake")
        .expect("row");
    assert_eq!(answered.question_id.as_deref(), Some("q1"));
    assert_eq!(answered.started_at, None);
    let rotated = storage
        .wake("t1:rotated:s-pane:1")
        .expect("wake")
        .expect("row");
    assert_eq!(
        (rotated.rule, rotated.session_id.as_deref()),
        (WakeRuleName::Rotated, Some("s-pane"))
    );
    assert_eq!(
        wake_keys(&storage.pending_wakes("t1").expect("pending")),
        vec!["t1:question-answered:q1", "t1:rotated:s-pane:1"]
    );

    let reviews = storage.reviews_in(ReviewState::ALL, 100).expect("reviews");
    assert_eq!(reviews.len(), 2);
    let r1 = reviews.iter().find(|r| r.id == "r1").expect("r1");
    assert_eq!(
        (r1.repo.as_str(), r1.number, r1.head.as_str()),
        ("o/r", 7, "abc")
    );
    assert_eq!(r1.url, "https://github.com/o/r/pull/7");
    assert_eq!(r1.title, "Add things");
    assert_eq!(r1.author.as_deref(), Some("bob"));
    assert_eq!(r1.state, ReviewState::Reviewed);
    assert_eq!((r1.note.clone(), r1.attempts), (None, 1));
    assert_eq!(r1.session_id.as_deref(), Some("s-alpha"));
    assert_eq!(r1.report.as_deref(), Some("looks fine"));
    assert_eq!(r1.verdict, Some(ReviewVerdict::Approve));
    assert_eq!(
        (
            r1.seen_at.as_str(),
            r1.started_at.clone(),
            r1.ended_at.clone()
        ),
        (t(20).as_str(), Some(t(21)), Some(t(22)))
    );
    let r2 = reviews.iter().find(|r| r.id == "r2").expect("r2");
    assert_eq!((r2.number, r2.head.as_str()), (8, "def"));
    assert_eq!(r2.author, None);
    assert_eq!(r2.state, ReviewState::Skipped);
    assert_eq!(r2.note.as_deref(), Some("draft"));
    assert_eq!(
        (r2.seen_at.as_str(), r2.ended_at.clone()),
        (t(23).as_str(), Some(t(23)))
    );
    storage.close().expect("close");
}

// it: (no TS counterpart) a backup opens with the same rows
#[test]
fn backup_opens_with_the_same_rows() {
    let dir = temp_dir();
    let storage = open(&db_path(&dir));
    let (run, _) = storage.begin_run(7).expect("run");
    storage
        .begin_session("s1", run.id, "claude", None, Some("alpha"), None, None)
        .expect("session");
    storage.set_paused(true).expect("paused");
    storage.record_ask(&ask("a1")).expect("ask");
    let target = dir.path().join("backup.sqlite");
    storage.backup_to(&target).expect("backup");
    storage.close().expect("close");
    let copy = open(&target);
    assert_eq!(
        copy.settings().expect("settings").schema_version,
        SCHEMA_VERSION
    );
    assert!(copy.paused().expect("paused"));
    assert_eq!(copy.run(run.id).expect("run").expect("row").pid, 7);
    assert_eq!(
        copy.session("s1")
            .expect("session")
            .expect("row")
            .agent
            .as_deref(),
        Some("alpha")
    );
    assert_eq!(
        copy.ask("a1").expect("ask").expect("row").request,
        "what is 6 x 7?"
    );
    copy.close().expect("close");
}

const AT: &str = "2026-10-27T00:00:00.000Z";

fn new_ticket(id: &str) -> NewTicket {
    NewTicket {
        id: id.to_string(),
        identifier: "ENG-1".to_string(),
        team: "ENG".to_string(),
        team_id: "team-1".to_string(),
        project: "p1".to_string(),
        title: "Fix the login".to_string(),
        url: "https://linear.app/x/issue/ENG-1".to_string(),
        state: TicketState::Waiting,
        seen_updated_at: AT.to_string(),
        note: None,
        created_at: AT.to_string(),
    }
}

// it: upgrades a populated v27 database to v28, adding the tickets table only
#[test]
fn upgrades_a_populated_v27_database_adding_the_tickets_table() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let v27 = raw(&path);
    for migration in &MIGRATIONS[..27] {
        v27.execute_batch(migration).expect("migration");
    }
    v27.execute_batch(
        "INSERT INTO daemon_runs (pid, started_at) VALUES (1, '2026-10-26T00:00:00.000Z');
        INSERT INTO threads (id, project, slug, dir, task, state, created_by, created_at, updated_at, harness, step) VALUES ('t', 'p1', 'part', '/d', 'task', 'working', 'owner', '2026-10-26T00:00:00.000Z', '2026-10-26T00:00:00.000Z', 'claude', 'one');
        INSERT INTO questions (id, from_thread, chain, digest, text, options, status, created_at) VALUES ('q1', 't', 't', 'd', 'Which?', '[]', 'open', '2026-10-26T00:00:01.000Z');
        PRAGMA user_version = 27;",
    )
    .expect("seed v27");
    drop(v27);
    let storage = open(&path);
    assert_eq!(
        storage.settings().expect("settings").schema_version,
        SCHEMA_VERSION
    );
    let thread = storage.thread("t").expect("thread").expect("row");
    assert_eq!(
        (
            thread.harness.map(|kind| kind.as_str()),
            thread.step.as_deref()
        ),
        (Some("claude"), Some("one"))
    );
    assert!(storage.question("q1").expect("question").is_some());
    assert!(storage.record_ticket(&new_ticket("l1")).expect("record"));
    storage.close().expect("close");
}

// it: records a ticket once, reads it back and patches it, also under a guard
#[test]
fn records_reads_and_patches_a_ticket() {
    let dir = temp_dir();
    let storage = open(&db_path(&dir));
    assert!(storage.record_ticket(&new_ticket("l1")).expect("record"));
    assert!(!storage.record_ticket(&new_ticket("l1")).expect("again"));
    let mut second = new_ticket("l2");
    second.created_at = "2026-10-27T00:00:01.000Z".to_string();
    storage.record_ticket(&second).expect("second");
    let ticket = storage.ticket("l1").expect("read").expect("row");
    assert_eq!(
        (ticket.state, ticket.revision, ticket.attempts, ticket.moved),
        (TicketState::Waiting, 0, 0, false)
    );
    assert_eq!(ticket.updated_at, AT);
    assert_eq!(storage.ticket("none").expect("read"), None);

    let later = "2026-10-27T00:05:00.000Z";
    storage
        .set_ticket(
            "l1",
            &TicketPatch {
                state: Some(TicketState::Triaging),
                hash: Some(Some("h1".to_string())),
                note: Some(Some("n".to_string())),
                moved: Some(true),
                ..TicketPatch::default()
            },
            later,
        )
        .expect("patch");
    let ticket = storage.ticket("l1").expect("read").expect("row");
    assert_eq!(ticket.state, TicketState::Triaging);
    assert_eq!(ticket.hash.as_deref(), Some("h1"));
    assert_eq!(ticket.note.as_deref(), Some("n"));
    assert!(ticket.moved);
    assert_eq!(ticket.updated_at, later);
    storage
        .set_ticket(
            "l1",
            &TicketPatch {
                note: Some(None),
                ..TicketPatch::default()
            },
            later,
        )
        .expect("clear");
    assert_eq!(storage.ticket("l1").expect("read").expect("row").note, None);

    let triaged = TicketPatch {
        state: Some(TicketState::Shadowed),
        triage: Some(Some("{}".to_string())),
        ..TicketPatch::default()
    };
    // The revision moved on: the guarded patch changes nothing.
    assert!(
        !storage
            .set_ticket_if("l1", TicketState::Triaging, 1, &triaged, later)
            .expect("stale")
    );
    // Another state: nothing either.
    assert!(
        !storage
            .set_ticket_if("l1", TicketState::Waiting, 0, &triaged, later)
            .expect("other state")
    );
    assert_eq!(
        storage.ticket("l1").expect("read").expect("row").state,
        TicketState::Triaging
    );
    assert!(
        storage
            .set_ticket_if("l1", TicketState::Triaging, 0, &triaged, later)
            .expect("guarded")
    );
    let ticket = storage.ticket("l1").expect("read").expect("row");
    assert_eq!(
        (ticket.state, ticket.triage.as_deref()),
        (TicketState::Shadowed, Some("{}"))
    );

    let ids = |states: &[TicketState]| -> Vec<String> {
        storage
            .tickets_in(states, 10)
            .expect("in")
            .into_iter()
            .map(|ticket| ticket.id)
            .collect()
    };
    assert_eq!(
        ids(&[TicketState::Waiting, TicketState::Shadowed]),
        ["l1", "l2"]
    );
    assert_eq!(ids(&[TicketState::Waiting]), ["l2"]);
    assert_eq!(
        storage
            .tickets_in(&[TicketState::Waiting], 0)
            .expect("limit"),
        vec![]
    );
    storage.close().expect("close");
}

// it: prune keeps an old answered question while an asking ticket references it, and never deletes tickets
#[test]
fn prune_keeps_the_question_of_an_asking_ticket_and_every_ticket() {
    let dir = temp_dir();
    let storage = open(&db_path(&dir));
    let mut asked = question("q-ticket");
    asked.session_id = None;
    asked.chain = "ticket:ENG-1".to_string();
    storage.record_question(&asked).expect("question");
    let mut other = question("q-other");
    other.session_id = None;
    other.digest = "d2".to_string();
    storage.record_question(&other).expect("other");
    for id in ["q-ticket", "q-other"] {
        let answer = QuestionAnswer {
            key: Some("y".to_string()),
            text: None,
            at: "2026-10-27T00:00:00.000Z".to_string(),
        };
        assert!(storage.answer_question(id, &answer).expect("answer"));
    }
    storage.record_ticket(&new_ticket("l1")).expect("ticket");
    storage
        .set_ticket(
            "l1",
            &TicketPatch {
                state: Some(TicketState::Asking),
                question: Some(Some("q-ticket".to_string())),
                ..TicketPatch::default()
            },
            AT,
        )
        .expect("asking");
    let cut = "2026-12-01T00:00:00.000Z";
    assert_eq!(storage.prune(cut).expect("prune").questions, 1);
    assert!(storage.question("q-ticket").expect("read").is_some());
    assert!(storage.question("q-other").expect("read").is_none());
    // Once the ticket moved on, the question is pruned like any other; the ticket stays.
    storage
        .set_ticket(
            "l1",
            &TicketPatch {
                state: Some(TicketState::Queued),
                ..TicketPatch::default()
            },
            AT,
        )
        .expect("queued");
    assert_eq!(storage.prune(cut).expect("prune").questions, 1);
    assert!(storage.question("q-ticket").expect("read").is_none());
    assert!(storage.ticket("l1").expect("read").is_some());
    storage.close().expect("close");
}

// it: upgrades a populated v29 database to v30, escalating its open owner questions only
#[test]
fn upgrades_a_populated_v29_database_escalating_its_open_owner_questions() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let v29 = raw(&path);
    for migration in &MIGRATIONS[..29] {
        v29.execute_batch(migration).expect("migration");
    }
    v29.execute_batch(
        "INSERT INTO daemon_runs (pid, started_at) VALUES (1, '2026-10-26T00:00:00.000Z');
        INSERT INTO sessions (id, run_id, kind, harness, started_at, agent, chain, stack) VALUES ('s1', 1, 'one-shot', 'claude', '2026-10-26T00:00:01.000Z', 'alpha', 's1', '[\"alpha\"]');
        INSERT INTO threads (id, project, slug, dir, task, state, created_by, created_at, updated_at, resolution, resolved_at, kept) VALUES ('t', 'p1', 'part', '/d', 'task', 'resolved', 'owner', '2026-10-26T00:00:00.000Z', '2026-10-26T00:00:00.000Z', 'merged', '2026-10-26T00:00:09.000Z', 'worktree kept: x');
        INSERT INTO questions (id, from_thread, chain, digest, text, options, status, created_at, coordinator) VALUES ('owner', 't', 't', 'd1', 'Which?', '[]', 'open', '2026-10-26T00:00:01.000Z', 0);
        INSERT INTO questions (id, from_thread, chain, digest, text, options, status, created_at, coordinator) VALUES ('chief', 't', 't', 'd2', 'Which?', '[]', 'open', '2026-10-26T00:00:02.000Z', 1);
        INSERT INTO questions (id, from_thread, chain, digest, text, options, status, created_at, coordinator, answer_key, answered_at) VALUES ('done', 't', 't', 'd3', 'Which?', '[]', 'answered', '2026-10-26T00:00:03.000Z', 0, 'a', '2026-10-26T00:00:04.000Z');
        INSERT INTO proposals (id, agent, chain, digest, session_id, tool, args, summary, preconditions, status, created_at, expires_at) VALUES ('p1', 'alpha', 'c', 'd', 's1', 'fake.note', '{}', 'Note', '[]', 'pending', '2026-10-26T00:00:05.000Z', '2026-10-27T00:00:00.000Z');
        PRAGMA user_version = 29;",
    )
    .expect("seed v29");
    drop(v29);
    let storage = open(&path);
    assert_eq!(
        storage.settings().expect("settings").schema_version,
        SCHEMA_VERSION
    );
    let escalated = |id: &str| {
        storage
            .question(id)
            .expect("question")
            .expect("row")
            .escalated_at
    };
    assert_eq!(
        escalated("owner").as_deref(),
        Some("2026-10-26T00:00:01.000Z")
    );
    assert_eq!(escalated("chief"), None);
    assert_eq!(escalated("done"), None);
    let proposal = storage.proposal("p1").expect("proposal").expect("row");
    assert_eq!((proposal.decider_at, proposal.settled_via), (None, None));
    let thread = thread_of(&storage, "t");
    assert_eq!(
        (
            thread.kept.as_deref(),
            thread.kept_attempts,
            thread.kept_retry_at
        ),
        (Some("worktree kept: x"), 0, None)
    );
    storage.close().expect("close");
}

// it: escalates an open question only, and reads who answered it
#[test]
fn escalates_an_open_question_only_and_records_who_answered() {
    let dir = temp_dir();
    let storage = opened_proposals(&db_path(&dir));
    storage.record_question(&question("q1")).expect("q1");
    let at = "2026-10-27T00:00:00.000Z";
    assert!(
        storage
            .escalate_question("q1", "Ship it, really?", Some("y"), at)
            .expect("escalate")
    );
    let q1 = storage.question("q1").expect("read").expect("row");
    assert_eq!(
        (
            q1.escalated_at.as_deref(),
            q1.escalation.as_deref(),
            q1.recommended.as_deref()
        ),
        (Some(at), Some("Ship it, really?"), Some("y"))
    );
    let answer = QuestionAnswer {
        key: some("y"),
        text: None,
        at: at.to_string(),
    };
    assert!(
        storage
            .answer_question_by("q1", &answer, "owner")
            .expect("answer")
    );
    assert!(
        !storage
            .answer_question_by("q1", &answer, "owner")
            .expect("answered")
    );
    assert!(
        !storage
            .escalate_question("q1", "again", None, at)
            .expect("answered")
    );
    assert!(
        !storage
            .escalate_question("none", "x", None, at)
            .expect("unknown")
    );
    let q1 = storage.question("q1").expect("read").expect("row");
    assert_eq!(
        (q1.answered_by.as_deref(), q1.escalation.as_deref()),
        (Some("owner"), Some("Ship it, really?"))
    );
    storage.close().expect("close");
}

// it: a withdrawn question reopened loses its escalation, its decider mark and who answered it
#[test]
fn a_reopened_question_clears_its_escalation_and_decider_fields() {
    for (key, advice) in [(Some("y"), None), (None, Some("Wait"))] {
        let dir = temp_dir();
        let path = db_path(&dir);
        let storage = open(&path);
        storage.record_thread(&new_thread("t1")).expect("thread");
        let asked = NewQuestion {
            from: QuestionFrom::Thread("t1".to_string()),
            session_id: None,
            ..question("q1")
        };
        storage.ask_question(&asked, false, false).expect("ask");
        let at = "2026-10-27T00:00:00.000Z";
        storage
            .escalate_question_with_recommendation("q1", "Rephrased", key, advice, at)
            .expect("escalate");
        storage.close().expect("close");
        let storage = open(&path);
        assert_eq!(
            storage
                .question("q1")
                .expect("read")
                .expect("row")
                .recommended_text
                .as_deref(),
            advice
        );
        storage
            .mark_decider(&["q1".to_string()], &[], &[], at)
            .expect("mark");
        raw(&path)
            .execute_batch("UPDATE questions SET answered_by = 'interlocutor' WHERE id = 'q1'")
            .expect("by");
        assert!(storage.withdraw_question("q1").expect("withdraw"));
        storage.ask_question(&asked, false, false).expect("reopen");
        let q1 = storage.question("q1").expect("read").expect("row");
        assert_eq!(q1.status, QuestionStatus::Open);
        assert_eq!(
            (
                q1.escalated_at,
                q1.escalation,
                q1.recommended,
                q1.recommended_text,
                q1.answered_by,
                q1.decider_at
            ),
            (None, None, None, None, None, None)
        );
        assert_eq!(q1.opened, 1);
        storage
            .ask_question(&asked, false, false)
            .expect("ask again");
        assert_eq!(
            storage.question("q1").expect("read").expect("row").opened,
            1
        );
        storage.close().expect("close");
    }
}

// it: lists the questions and proposals the decider has not seen, marks them and gives them again after a restart
#[test]
fn lists_marks_and_resets_the_decider_items() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let storage = opened_proposals(&path);
    let t = |n: u32| format!("2026-10-27T00:00:{n:02}.000Z");
    for (id, digest, coordinator, n) in [
        ("q2", "d2", false, 2),
        ("q1", "d1", false, 1),
        ("qc", "d3", true, 0),
    ] {
        let asked = NewQuestion {
            digest: digest.to_string(),
            created_at: t(n),
            ..question(id)
        };
        storage
            .ask_question(&asked, coordinator, false)
            .expect("ask");
    }
    storage
        .record_question(&NewQuestion {
            digest: "d4".to_string(),
            ..question("qe")
        })
        .expect("qe");
    storage
        .escalate_question("qe", "x", None, &t(9))
        .expect("escalate");
    for (id, digest, n) in [("p2", "e2", 2), ("p1", "e1", 1)] {
        storage
            .record_proposal(&NewProposal {
                digest: digest.to_string(),
                created_at: t(n),
                ..new_proposal(id)
            })
            .expect("proposal");
    }
    storage
        .record_proposal(&NewProposal {
            digest: "e3".to_string(),
            status: ProposalStatus::Approved,
            decision: Some(decision(&t(3), "interlocutor")),
            ..new_proposal("p3")
        })
        .expect("p3");
    let unseen_questions =
        |limit: i64| question_ids(&storage.decider_questions(limit).expect("questions"));
    let unseen_proposals =
        |limit: i64| proposal_ids(&storage.decider_proposals(limit).expect("proposals"));
    assert_eq!(unseen_questions(10), vec!["q1", "q2"]);
    assert_eq!(unseen_questions(1), vec!["q1"]);
    assert_eq!(unseen_proposals(10), vec!["p1", "p2"]);
    assert_eq!(
        question_ids(&storage.escalated_questions().expect("escalated")),
        vec!["qe"]
    );

    storage
        .mark_decider(&["q1".to_string()], &["p1".to_string()], &[], &t(20))
        .expect("mark");
    assert_eq!(unseen_questions(10), vec!["q2"]);
    assert_eq!(unseen_proposals(10), vec!["p2"]);
    storage
        .mark_decider(&["q2".to_string()], &["p2".to_string()], &[], &t(21))
        .expect("mark");
    storage
        .answer_question(
            "q2",
            &QuestionAnswer {
                key: some("y"),
                text: None,
                at: t(22),
            },
        )
        .expect("answer");
    storage
        .decide_proposal(
            "p2",
            ProposalStatus::Rejected,
            &decision(&t(22), "interlocutor"),
        )
        .expect("decide");
    assert!(unseen_questions(10).is_empty());
    assert!(unseen_proposals(10).is_empty());
    let q2 = storage.question("q2").expect("read").expect("row");
    assert_eq!(q2.decider_at.as_deref(), Some(t(21).as_str()));
    storage.close().expect("close");
}

// it: reads the decisions the owner did not make, from answers, decisions and settlements
#[test]
fn reads_the_decisions_the_owner_did_not_make() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let storage = opened_proposals(&path);
    let t = |n: u32| format!("2026-10-27T00:00:{n:02}.000Z");
    for (id, digest, by) in [
        ("q1", "d1", "interlocutor"),
        ("q2", "d2", "owner"),
        ("q3", "d3", "thread:t9"),
    ] {
        storage
            .record_question(&NewQuestion {
                digest: digest.to_string(),
                ..question(id)
            })
            .expect("question");
        let answer = QuestionAnswer {
            key: some("y"),
            text: None,
            at: t(5),
        };
        storage.answer_question_by(id, &answer, by).expect("answer");
    }
    storage
        .record_question(&NewQuestion {
            digest: "d4".to_string(),
            ..question("q4")
        })
        .expect("q4");
    storage
        .answer_question_by(
            "q4",
            &QuestionAnswer {
                key: None,
                text: some("free"),
                at: t(2),
            },
            "interlocutor",
        )
        .expect("answer");
    for (id, digest, via) in [
        ("p1", "e1", "interlocutor"),
        ("p2", "e2", "board"),
        ("p3", "e3", "proposer"),
    ] {
        storage
            .record_proposal(&NewProposal {
                digest: digest.to_string(),
                status: ProposalStatus::Approved,
                decision: Some(decision(&t(6), via)),
                ..new_proposal(id)
            })
            .expect("proposal");
    }
    raw(&path)
        .execute_batch("UPDATE proposals SET status = 'unknown' WHERE id IN ('p1', 'p2'); UPDATE proposals SET note = 'checked' WHERE id = 'p3'; UPDATE questions SET answer_text = 'only the api' WHERE id = 'q3'")
        .expect("unknown");
    storage
        .settle_proposal("p1", ProposalStatus::Done, &t(8), "interlocutor")
        .expect("settle");
    storage
        .settle_proposal("p2", ProposalStatus::Done, &t(9), "cli")
        .expect("settle");
    let decided = storage.decided_since(&t(3)).expect("decided");
    let rows: Vec<(&str, &str, &str, &str)> = decided
        .iter()
        .map(|row| {
            (
                row.at.as_str(),
                row.by.as_str(),
                row.what.as_str(),
                row.answer.as_str(),
            )
        })
        .collect();
    assert_eq!(
        rows,
        vec![
            (t(5).as_str(), "interlocutor", "Ship it?", "Yes"),
            (t(5).as_str(), "thread:t9", "Ship it?", "Yes"),
            (t(6).as_str(), "interlocutor", "Post a note", "done"),
            (t(6).as_str(), "proposer", "Post a note", "approved"),
            (t(8).as_str(), "interlocutor", "Post a note", "done"),
        ]
    );
    assert_eq!(storage.decided_since(&t(0)).expect("all").len(), 6);
    let origins: Vec<(&str, Option<&str>, Option<&str>)> = decided
        .iter()
        .map(|row| {
            (
                row.kind.as_str(),
                row.project.as_deref(),
                row.from.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        origins,
        vec![
            ("question", Some("p1"), Some("alpha")),
            ("question", Some("p1"), Some("alpha")),
            ("proposal", Some("p1"), Some("alpha")),
            ("proposal", Some("p1"), Some("alpha")),
            ("proposal", Some("p1"), Some("alpha")),
        ]
    );
    let notes: Vec<Option<&str>> = decided.iter().map(|row| row.note.as_deref()).collect();
    assert_eq!(
        notes,
        vec![None, Some("only the api"), None, Some("checked"), None]
    );
    storage.close().expect("close");
}

#[test]
fn counts_the_cleanup_attempts_of_a_kept_thread_and_lists_the_kept_ones_not_given_to_the_decider() {
    let dir = temp_dir();
    let storage = open(&db_path(&dir));
    for id in ["t1", "t2", "t3"] {
        storage.record_thread(&new_thread(id)).expect("thread");
        storage
            .set_thread_state(id, ThreadState::Working, &no_fields())
            .expect("working");
        storage
            .resolve_thread(
                id,
                &Resolved {
                    resolution: ThreadResolution::Merged,
                    head: None,
                    kept: some("worktree kept: x"),
                },
            )
            .expect("resolve");
    }
    let t = |n: u32| format!("2026-10-27T00:00:{n:02}.000Z");
    storage.kept_retry("t1", 1, Some(&t(10))).expect("t1");
    let kept = || -> Vec<String> {
        storage
            .kept_to_clean()
            .expect("kept")
            .into_iter()
            .map(|thread| thread.id)
            .collect()
    };
    assert_eq!(kept(), vec!["t1", "t2", "t3"]);
    storage
        .mark_decider(&[], &[], &["t2".to_string()], &t(20))
        .expect("given");
    assert_eq!(kept(), vec!["t1", "t3"]);
    let t1 = thread_of(&storage, "t1");
    assert_eq!((t1.kept_attempts, t1.kept_retry_at), (1, Some(t(10))));
    assert_eq!(thread_of(&storage, "t2").decider_at, Some(t(20)));
    assert_eq!(thread_of(&storage, "t3").kept_attempts, 0);
    storage.close().expect("close");
}

// it: upgrades a populated v30 database to v31, counting no reopening and starting the Slack tables empty
#[test]
fn upgrades_a_populated_v30_database_to_slack_storage() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let v30 = raw(&path);
    for migration in &MIGRATIONS[..30] {
        v30.execute_batch(migration).expect("migration");
    }
    v30.execute_batch(
        "INSERT INTO daemon_runs (pid, started_at) VALUES (1, '2026-10-26T00:00:00.000Z');
        INSERT INTO sessions (id, run_id, kind, harness, started_at, agent, chain, stack) VALUES ('s1', 1, 'one-shot', 'claude', '2026-10-26T00:00:01.000Z', 'alpha', 's1', '[\"alpha\"]');
        INSERT INTO questions (id, from_agent, chain, digest, session_id, text, options, status, created_at) VALUES ('q1', 'alpha', 's1', 'd1', 's1', 'Which?', '[]', 'open', '2026-10-26T00:00:02.000Z');
        PRAGMA user_version = 30;",
    )
    .expect("seed v30");
    drop(v30);
    let storage = open(&path);
    assert_eq!(
        storage.settings().expect("settings").schema_version,
        SCHEMA_VERSION
    );
    let q1 = storage.question("q1").expect("question").expect("row");
    assert_eq!((q1.text.as_str(), q1.opened), ("Which?", 0));
    assert!(storage.slack_posts_to_check().expect("posts").is_empty());
    assert!(storage.slack_inbox_pending().expect("inbox").is_empty());
    storage.close().expect("close");
}

#[test]
fn upgrades_a_v31_database_keeping_every_slack_post_and_its_index() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let v31 = raw(&path);
    for migration in &MIGRATIONS[..31] {
        v31.execute_batch(migration).expect("migration");
    }
    v31.execute_batch(
        "INSERT INTO slack_posts (channel, ts, kind, item, thread, generation, rev, rendered_rev, unsure_at, mode, posted_at, closed_at) VALUES
            ('D1', '1.1', 'ready', 't1:abc', 't1', '0', 2, 1, '2026-10-27T00:00:00.000Z', 'buttons', '2026-10-27T00:00:00.000Z', NULL),
            ('D1', '1.2', 'question', 'q1', NULL, '0', 1, 1, NULL, 'confirm', '2026-10-27T00:00:01.000Z', '2026-10-27T00:01:00.000Z');
        PRAGMA user_version = 31;",
    )
    .expect("seed v31");
    drop(v31);
    let storage = open(&path);
    let ready = storage
        .slack_post("D1", "1.1")
        .expect("read")
        .expect("ready");
    assert_eq!(
        (
            ready.kind,
            ready.item.as_str(),
            ready.thread.as_deref(),
            ready.rev,
            ready.rendered_rev,
            ready.unsure_at.as_deref()
        ),
        (
            SlackKind::Ready,
            "t1:abc",
            Some("t1"),
            2,
            1,
            Some("2026-10-27T00:00:00.000Z")
        )
    );
    let question = storage
        .slack_post("D1", "1.2")
        .expect("read")
        .expect("question");
    assert_eq!(
        (question.mode, question.closed_at.as_deref()),
        (SlackMode::Confirm, Some("2026-10-27T00:01:00.000Z"))
    );
    assert!(
        storage
            .insert_slack_post(&slack_post(SlackKind::Event, "e1", "", "1.3"))
            .expect("event post")
    );
    let checked: Vec<String> = storage
        .slack_posts_to_check()
        .expect("posts")
        .into_iter()
        .map(|post| post.ts)
        .collect();
    assert_eq!(checked, ["1.1", "1.3"]);
    storage.close().expect("close");
    let index: String = raw(&path)
        .query_row(
            "SELECT sql FROM sqlite_master WHERE type = 'index' AND name = 'slack_posts_to_check'",
            [],
            |row| row.get(0),
        )
        .expect("index");
    assert!(
        index.contains("WHERE closed_at IS NULL OR rendered_rev < rev OR unsure_at IS NOT NULL")
    );
}

// it: upgrades a populated v32 database to the current schema keeping its Slack posts, inbox and events with their indexes
#[test]
fn upgrades_a_populated_v32_database_keeping_rows_and_indexes() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let v32 = raw(&path);
    for migration in &MIGRATIONS[..32] {
        v32.execute_batch(migration).expect("migration");
    }
    v32.execute_batch(
        "INSERT INTO slack_posts (channel, ts, kind, item, thread, generation, rev, rendered_rev, posted_at) VALUES
            ('D1', '1.1', 'event', 'e1', NULL, '', 2, 1, '2026-10-28T00:00:00.000Z');
        INSERT INTO slack_inbox (channel, ts, kind, text, state, created_at) VALUES
            ('D1', '2.1', 'chief', 'hello', 'queued', '2026-10-28T00:00:00.000Z');
        INSERT INTO owner_events (id, kind, subject, body, created_at) VALUES
            ('e1', 'thread', 't1', '{}', '2026-10-28T00:00:00.000Z');
        PRAGMA user_version = 32;",
    )
    .expect("seed v32");
    drop(v32);
    let storage = open(&path);
    let post = storage
        .slack_post("D1", "1.1")
        .expect("read")
        .expect("post");
    assert_eq!(
        (post.kind, post.rev, post.rendered_rev),
        (SlackKind::Event, 2, 1)
    );
    let inbox = storage
        .slack_inbox("D1", "2.1")
        .expect("read")
        .expect("row");
    assert_eq!(
        (inbox.kind, inbox.state),
        (SlackInboxKind::Chief, SlackInboxState::Queued)
    );
    let event = storage.event("e1").expect("read").expect("event");
    assert_eq!(
        (event.kind, event.subject.as_str()),
        (EventKind::Thread, "t1")
    );
    assert!(
        storage
            .insert_slack_post(&slack_post(SlackKind::Progress, "t1", "", "1.2"))
            .expect("progress post")
    );
    assert!(
        storage
            .insert_slack_inbox(&slack_inbox_row("2.2", SlackInboxKind::Command))
            .expect("command row")
    );
    storage.close().expect("close");
    let db = raw(&path);
    db.execute_batch(
        "INSERT INTO owner_events (id, kind, subject, body, created_at) VALUES
            ('b1', 'budget', 't1', '{}', '2026-10-28T00:00:01.000Z'),
            ('r1', 'report', 'tick1', '{}', '2026-10-28T00:00:02.000Z');
        INSERT INTO slack_digest (kind, item, generation, line, captured_at) VALUES ('event', 'e1', '', 'line', '2026-10-28T00:00:00.000Z');
        INSERT INTO slack_sending (kind, item, generation, channel, started_at) VALUES ('event', 'e1', '', 'D1', '2026-10-28T00:00:00.000Z');
        INSERT INTO slack_watch (id, channel, message_id, post_at) VALUES (1, 'D1', 'Q1', '2026-10-28T00:00:00.000Z');",
    )
    .expect("new tables and kinds");
    assert!(
        db.execute(
            "INSERT INTO owner_events (id, kind, subject, body, created_at) VALUES ('b2', 'budget', 't1', '{}', '2026-10-28T00:00:03.000Z')",
            [],
        )
        .is_err(),
        "one open budget event per thread"
    );
    assert!(
        db.execute("INSERT INTO slack_watch (id, channel, message_id, post_at) VALUES (2, 'D1', 'Q2', 'x')", [])
            .is_err()
    );
    let indexes: Vec<String> = db
        .prepare("SELECT name FROM sqlite_master WHERE type = 'index' AND name IN ('slack_posts_to_check', 'slack_inbox_state', 'owner_events_one_open', 'owner_events_open', 'owner_events_created') ORDER BY name")
        .expect("prepare")
        .query_map([], |row| row.get(0))
        .expect("query")
        .collect::<Result<_, _>>()
        .expect("names");
    assert_eq!(
        indexes,
        [
            "owner_events_created",
            "owner_events_one_open",
            "owner_events_open",
            "slack_inbox_state",
            "slack_posts_to_check"
        ]
    );
    let one_open: String = db
        .query_row(
            "SELECT sql FROM sqlite_master WHERE name = 'owner_events_one_open'",
            [],
            |row| row.get(0),
        )
        .expect("sql");
    assert!(one_open.contains("'budget'"));
    let plan: (i64, Option<String>) = db
        .query_row("SELECT count(*), NULL FROM pragma_table_info('threads') WHERE name IN ('plan', 'budget_from')", [], |row| Ok((row.get(0)?, row.get(1)?)))
        .expect("columns");
    assert_eq!(plan.0, 2);
}

fn slack_post(kind: SlackKind, item: &str, generation: &str, ts: &str) -> NewSlackPost {
    NewSlackPost {
        channel: "D1".to_string(),
        ts: ts.to_string(),
        kind,
        item: item.to_string(),
        thread: (kind == SlackKind::Ready).then(|| {
            item.rsplit_once(':')
                .map_or(item, |(thread, _)| thread)
                .to_string()
        }),
        generation: generation.to_string(),
        posted_at: "2026-10-28T00:00:00.000Z".to_string(),
    }
}

// it: keeps every inbox row when migration 35 lets the inbox take mention rows
#[test]
fn upgrades_a_v34_inbox_to_take_mentions_keeping_its_rows() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let v34 = raw(&path);
    for migration in &MIGRATIONS[..34] {
        v34.execute_batch(migration).expect("migration");
    }
    v34.execute_batch(
        "INSERT INTO slack_inbox (channel, ts, thread_ts, kind, target, text, state, created_at) VALUES
            ('D1', '2.1', '2.0', 'command', 'start', 'start alpha x', 'running', '2026-10-28T00:00:00.000Z');
        PRAGMA user_version = 34;",
    )
    .expect("seed v34");
    drop(v34);
    let storage = open(&path);
    let row = storage
        .slack_inbox("D1", "2.1")
        .expect("read")
        .expect("row");
    assert_eq!(
        (
            row.kind,
            row.thread_ts.as_deref(),
            row.target.as_deref(),
            row.text.as_str(),
            row.state
        ),
        (
            SlackInboxKind::Command,
            Some("2.0"),
            Some("start"),
            "start alpha x",
            SlackInboxState::Running
        )
    );
    let mention = SlackInboxRow {
        channel: "C9".to_string(),
        ..slack_inbox_row("3.1", SlackInboxKind::Mention)
    };
    assert!(storage.insert_slack_inbox(&mention).expect("mention row"));
    assert_eq!(
        storage.next_chief_inbox().expect("next").map(|row| row.ts),
        Some("3.1".to_string())
    );
}

// it: keeps every wake when migration 36 lets the wakes table take job-done and turn-failed
#[test]
fn upgrades_a_v35_database_keeping_its_wakes_and_accepting_job_done_and_turn_failed() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let v35 = raw(&path);
    for migration in &MIGRATIONS[..35] {
        v35.execute_batch(migration).expect("migration");
    }
    v35.execute_batch(
        "INSERT INTO threads (id, project, slug, dir, task, state, created_by, created_at, updated_at) VALUES
            ('t1', 'p', 's', '/d', 'task', 'working', 'owner', '2026-10-28T00:00:00.000Z', '2026-10-28T00:00:00.000Z');
        INSERT INTO wakes (key, thread, rule, event, created_at) VALUES
            ('k1', 't1', 'handover', 'handed over', '2026-10-28T00:00:00.000Z');
        PRAGMA user_version = 35;",
    )
    .expect("seed v35");
    drop(v35);
    let storage = open(&path);
    storage
        .record_wakes(
            "t1",
            &[
                wake("k2", WakeRuleName::JobDone, "job j1 exited 0"),
                wake("k3", WakeRuleName::TurnFailed, "your last turn stopped"),
            ],
        )
        .expect("record");
    let rules: Vec<WakeRuleName> = storage
        .pending_wakes("t1")
        .expect("pending")
        .iter()
        .map(|wake| wake.rule)
        .collect();
    assert_eq!(
        rules,
        vec![
            WakeRuleName::Handover,
            WakeRuleName::JobDone,
            WakeRuleName::TurnFailed
        ]
    );
}

// it: prune keeps the last chief row of a thread that read a viewed channel, so the thread never gets decisions back
#[test]
fn prune_keeps_the_last_chief_row_that_read_a_viewed_channel() {
    let dir = temp_dir();
    let storage = open(&db_path(&dir));
    for (ts, target) in [
        ("1.05", Some("C06OLD")),
        ("1.1", Some("C07VIEW")),
        ("1.2", None),
    ] {
        let row = SlackInboxRow {
            target: target.map(str::to_string),
            state: SlackInboxState::Done,
            created_at: OLD.to_string(),
            thread_ts: Some("1.0".to_string()),
            ..slack_inbox_row(ts, SlackInboxKind::Chief)
        };
        assert!(storage.insert_slack_inbox(&row).expect("row"));
    }
    storage.prune(BEFORE).expect("prune");
    assert!(storage.slack_inbox("D1", "1.05").expect("read").is_none());
    assert!(storage.slack_inbox("D1", "1.1").expect("read").is_some());
    assert!(storage.slack_inbox("D1", "1.2").expect("read").is_none());
    assert_eq!(
        storage
            .slack_thread_viewed("D1", "1.0")
            .expect("viewed")
            .as_deref(),
        Some("C07VIEW")
    );
    storage.close().expect("close");
}

fn slack_inbox_row(ts: &str, kind: SlackInboxKind) -> SlackInboxRow {
    SlackInboxRow {
        channel: "D1".to_string(),
        ts: ts.to_string(),
        thread_ts: None,
        kind,
        target: None,
        text: "hello".to_string(),
        state: SlackInboxState::Queued,
        created_at: "2026-10-28T00:00:00.000Z".to_string(),
    }
}

// it: records a Slack post once per message and per item generation, and reads it by either key
#[test]
fn records_a_slack_post_once_and_reads_it_by_message_or_item() {
    let dir = temp_dir();
    let storage = open(&db_path(&dir));
    let post = slack_post(SlackKind::Question, "q1", "0", "1.1");
    assert!(storage.insert_slack_post(&post).expect("insert"));
    assert!(!storage.insert_slack_post(&post).expect("same message"));
    assert!(
        !storage
            .insert_slack_post(&slack_post(SlackKind::Question, "q1", "0", "1.2"))
            .expect("same item")
    );
    assert!(
        storage
            .insert_slack_post(&slack_post(SlackKind::Question, "q1", "1", "1.3"))
            .expect("new generation")
    );
    let row = storage.slack_post("D1", "1.1").expect("read").expect("row");
    assert_eq!(
        (row.kind, row.item.as_str(), row.generation.as_str()),
        (SlackKind::Question, "q1", "0")
    );
    assert_eq!(
        (
            row.rev,
            row.rendered_rev,
            row.mode,
            row.unsure_at,
            row.closed_at
        ),
        (0, 0, SlackMode::Buttons, None, None)
    );
    assert_eq!(
        storage
            .slack_post_of(SlackKind::Question, "q1", "1")
            .expect("by item")
            .expect("row")
            .ts,
        "1.3"
    );
    assert!(storage.slack_post("D1", "9.9").expect("none").is_none());
    assert!(
        storage
            .slack_post_of(SlackKind::Proposal, "q1", "0")
            .expect("none")
            .is_none()
    );
    storage.close().expect("close");
}

// it: changes a Slack post mode only on its current rev
#[test]
fn changes_a_slack_post_mode_only_on_its_current_rev() {
    let dir = temp_dir();
    let storage = open(&db_path(&dir));
    storage
        .insert_slack_post(&slack_post(SlackKind::Proposal, "p1", "", "1.1"))
        .expect("insert");
    assert_eq!(
        storage
            .slack_set_mode("D1", "1.1", 0, SlackMode::Confirm)
            .expect("confirm"),
        Some(1)
    );
    assert_eq!(
        storage
            .slack_set_mode("D1", "1.1", 0, SlackMode::Reasons)
            .expect("stale"),
        None
    );
    assert_eq!(
        storage
            .slack_set_mode("D1", "1.1", 1, SlackMode::Buttons)
            .expect("cancel"),
        Some(2)
    );
    assert_eq!(
        storage
            .slack_set_mode("D1", "9.9", 0, SlackMode::Buttons)
            .expect("unknown"),
        None
    );
    let row = storage.slack_post("D1", "1.1").expect("read").expect("row");
    assert_eq!((row.rev, row.mode), (2, SlackMode::Buttons));
    storage.close().expect("close");
}

// it: lists the Slack posts that need work and clears them only by a confirmed update
#[test]
fn lists_slack_posts_needing_work_and_marks_them_rendered() {
    let dir = temp_dir();
    let storage = open(&db_path(&dir));
    for (item, ts) in [("p1", "1.1"), ("p2", "1.2"), ("p3", "1.3")] {
        storage
            .insert_slack_post(&slack_post(SlackKind::Proposal, item, "", ts))
            .expect("insert");
    }
    let ts_of = || -> Vec<String> {
        storage
            .slack_posts_to_check()
            .expect("list")
            .into_iter()
            .map(|post| post.ts)
            .collect()
    };
    assert_eq!(ts_of(), vec!["1.1", "1.2", "1.3"]);
    let t = |n: u32| format!("2026-10-28T00:{n:02}:00.000Z");
    storage
        .slack_mark_rendered("D1", "1.1", 0, &t(1), Some(&t(1)))
        .expect("close 1");
    assert_eq!(ts_of(), vec!["1.2", "1.3"]);
    let closed = storage.slack_post("D1", "1.1").expect("read").expect("row");
    assert_eq!(closed.closed_at, Some(t(1)));
    storage
        .slack_mark_rendered("D1", "1.1", 0, &t(2), Some(&t(2)))
        .expect("close again");
    assert_eq!(
        storage
            .slack_post("D1", "1.1")
            .expect("read")
            .expect("row")
            .closed_at,
        Some(t(1))
    );
    storage
        .slack_mark_rendered("D1", "1.2", 0, &t(1), Some(&t(1)))
        .expect("close 2");
    storage
        .slack_mark_rendered("D1", "1.3", 0, &t(1), Some(&t(1)))
        .expect("close 3");
    assert!(ts_of().is_empty());
    assert_eq!(
        storage
            .slack_set_mode("D1", "1.2", 0, SlackMode::Confirm)
            .expect("closed"),
        None
    );
    storage
        .insert_slack_post(&slack_post(SlackKind::Proposal, "p4", "", "1.4"))
        .expect("insert");
    storage
        .slack_set_mode("D1", "1.4", 0, SlackMode::Reasons)
        .expect("reasons");
    storage
        .slack_mark_rendered("D1", "1.4", 0, &t(1), None)
        .expect("old rev");
    assert_eq!(ts_of(), vec!["1.4"]);
    storage
        .slack_mark_rendered("D1", "1.4", 1, &t(1), Some(&t(1)))
        .expect("current rev");
    assert_eq!(
        storage
            .slack_post("D1", "1.4")
            .expect("read")
            .expect("row")
            .rendered_rev,
        1
    );
    storage
        .slack_mark_rendered("D1", "1.4", 0, &t(1), None)
        .expect("older rev");
    assert_eq!(
        storage
            .slack_post("D1", "1.4")
            .expect("read")
            .expect("row")
            .rendered_rev,
        1
    );
    assert!(ts_of().is_empty());
    storage
        .slack_set_unsure("D1", "1.4", &t(10))
        .expect("unsure");
    assert_eq!(ts_of(), vec!["1.4"]);
    storage
        .slack_mark_rendered("D1", "1.4", 1, &t(10), None)
        .expect("too soon");
    assert_eq!(ts_of(), vec!["1.4"]);
    storage
        .slack_mark_rendered("D1", "1.4", 1, "2026-10-28T00:11:00.000Z", None)
        .expect("exactly 60 s after");
    assert_eq!(ts_of(), vec!["1.4"]);
    storage
        .slack_mark_rendered("D1", "1.4", 1, "2026-10-28T00:11:00.001Z", None)
        .expect("over 60 s after");
    assert!(ts_of().is_empty());
    storage.close().expect("close");
}

// it: queues an owner message once, lists the ones to handle in message order and sets their state
#[test]
fn queues_slack_inbox_rows_once_and_lists_the_ones_to_handle() {
    let dir = temp_dir();
    let storage = open(&db_path(&dir));
    let first = slack_inbox_row("2.2", SlackInboxKind::Chief);
    assert!(storage.insert_slack_inbox(&first).expect("insert"));
    let again = SlackInboxRow {
        text: "changed".to_string(),
        ..first.clone()
    };
    assert!(!storage.insert_slack_inbox(&again).expect("redelivered"));
    assert_eq!(
        storage.slack_inbox("D1", "2.2").expect("read"),
        Some(first.clone())
    );
    let topo = SlackInboxRow {
        thread_ts: some("2.2"),
        target: some("fleet"),
        ..slack_inbox_row("1.1", SlackInboxKind::Topo)
    };
    assert!(storage.insert_slack_inbox(&topo).expect("topo"));
    assert!(
        storage
            .insert_slack_inbox(&slack_inbox_row("3.3", SlackInboxKind::Answer))
            .expect("answer")
    );
    let pending = || -> Vec<String> {
        storage
            .slack_inbox_pending()
            .expect("pending")
            .into_iter()
            .map(|row| row.ts)
            .collect()
    };
    assert_eq!(pending(), vec!["1.1", "2.2", "3.3"]);
    storage
        .set_slack_inbox_state("D1", "2.2", SlackInboxState::Running)
        .expect("running");
    storage
        .set_slack_inbox_state("D1", "1.1", SlackInboxState::Done)
        .expect("done");
    storage
        .set_slack_inbox_state("D1", "3.3", SlackInboxState::Interrupted)
        .expect("interrupted");
    assert_eq!(pending(), vec!["2.2"]);
    assert_eq!(
        storage
            .slack_inbox("D1", "2.2")
            .expect("read")
            .expect("row")
            .state,
        SlackInboxState::Running
    );
    assert_eq!(
        storage
            .slack_inbox("D1", "1.1")
            .expect("read")
            .expect("row")
            .target,
        some("fleet")
    );
    storage.close().expect("close");
}

// it: prunes closed Slack posts and finished inbox rows, and ready posts only once their thread is gone
#[test]
fn prunes_slack_posts_and_inbox_rows() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let storage = open(&path);
    storage
        .record_thread(&new_thread("live"))
        .expect("live thread");
    let old = "2026-01-01T00:00:00.000Z";
    let new = "2026-10-01T00:00:00.000Z";
    let cut = "2026-06-01T00:00:00.000Z";
    for (kind, item, ts) in [
        (SlackKind::Question, "q-old", "1.1"),
        (SlackKind::Question, "q-new", "1.2"),
        (SlackKind::Question, "q-open", "1.3"),
        (SlackKind::Proposal, "p-old", "1.4"),
        (SlackKind::Unknown, "u-old", "1.5"),
        (SlackKind::Ready, "live:7", "1.6"),
        (SlackKind::Ready, "gone:7", "1.7"),
        (SlackKind::Ready, "gone:8", "1.8"),
    ] {
        storage
            .insert_slack_post(&slack_post(kind, item, "", ts))
            .expect("insert");
    }
    for (ts, at) in [
        ("1.1", Some(old)),
        ("1.2", Some(new)),
        ("1.4", Some(old)),
        ("1.5", Some(old)),
        ("1.6", Some(old)),
        ("1.7", Some(old)),
        ("1.8", Some(new)),
    ] {
        storage
            .slack_mark_rendered("D1", ts, 0, old, at)
            .expect("close");
    }
    for (ts, state, at) in [
        ("2.1", SlackInboxState::Done, old),
        ("2.2", SlackInboxState::Interrupted, old),
        ("2.3", SlackInboxState::Done, new),
        ("2.4", SlackInboxState::Queued, old),
        ("2.5", SlackInboxState::Running, old),
    ] {
        let mut row = slack_inbox_row(ts, SlackInboxKind::Chief);
        row.state = state;
        row.created_at = at.to_string();
        storage.insert_slack_inbox(&row).expect("inbox");
    }
    storage.prune(cut).expect("prune");
    let posts: Vec<String> = ["1.1", "1.2", "1.3", "1.4", "1.5", "1.6", "1.7", "1.8"]
        .into_iter()
        .filter(|ts| storage.slack_post("D1", ts).expect("read").is_some())
        .map(str::to_string)
        .collect();
    assert_eq!(posts, vec!["1.2", "1.3", "1.6", "1.8"]);
    let inbox: Vec<String> = ["2.1", "2.2", "2.3", "2.4", "2.5"]
        .into_iter()
        .filter(|ts| storage.slack_inbox("D1", ts).expect("read").is_some())
        .map(str::to_string)
        .collect();
    assert_eq!(inbox, vec!["2.3", "2.4", "2.5"]);
    storage.close().expect("close");
}

// it: keeps a closed ready post once pruned only while its thread lives, so a sweep after prune on a gone thread may post again
#[test]
fn a_ready_post_of_a_live_thread_survives_every_prune() {
    let dir = temp_dir();
    let storage = open(&db_path(&dir));
    storage.record_thread(&new_thread("t1")).expect("thread");
    let post = slack_post(SlackKind::Ready, "t1:7", "abc", "1.1");
    storage.insert_slack_post(&post).expect("insert");
    storage
        .slack_mark_rendered(
            "D1",
            "1.1",
            0,
            "2026-01-01T00:00:00.000Z",
            Some("2026-01-01T00:00:00.000Z"),
        )
        .expect("close");
    storage.prune("2026-10-01T00:00:00.000Z").expect("prune");
    assert!(
        !storage
            .insert_slack_post(&slack_post(SlackKind::Ready, "t1:7", "abc", "1.2"))
            .expect("again")
    );
    storage.close().expect("close");
}

// it: hides decisions made through Slack from the decided feed
#[test]
fn the_decided_feed_hides_slack_decisions_and_settlements() {
    let dir = temp_dir();
    let storage = opened_proposals(&db_path(&dir));
    let t = |n: u32| format!("2026-10-28T00:00:{n:02}.000Z");
    for (id, digest, via) in [("p1", "e1", "slack"), ("p2", "e2", "interlocutor")] {
        storage
            .record_proposal(&NewProposal {
                digest: digest.to_string(),
                status: ProposalStatus::Approved,
                decision: Some(decision(&t(5), via)),
                ..new_proposal(id)
            })
            .expect("proposal");
    }
    raw(&db_path(&dir))
        .execute_batch("UPDATE proposals SET status = 'unknown' WHERE id IN ('p1', 'p2')")
        .expect("unknown");
    storage
        .settle_proposal("p1", ProposalStatus::Done, &t(8), "slack")
        .expect("settle");
    storage
        .settle_proposal("p2", ProposalStatus::Done, &t(9), "interlocutor")
        .expect("settle");
    let by: Vec<(String, String)> = storage
        .decided_since(&t(0))
        .expect("decided")
        .into_iter()
        .map(|row| (row.at, row.by))
        .collect();
    assert_eq!(
        by,
        vec![
            (t(5), "interlocutor".to_string()),
            (t(9), "interlocutor".to_string())
        ]
    );
    storage.close().expect("close");
}

// it: lists the pending and unknown proposals the decider left to the owner, oldest first
#[test]
fn lists_the_proposals_the_decider_left_to_the_owner() {
    let dir = temp_dir();
    let t = |n: u32| format!("2026-10-27T00:00:{n:02}.000Z");
    let storage = opened_proposals(&db_path(&dir));
    for (id, age) in [("p1", 3), ("p2", 1), ("p3", 2), ("p4", 4), ("p5", 5)] {
        storage
            .record_proposal(&NewProposal {
                created_at: t(age),
                digest: id.to_string(),
                ..new_proposal(id)
            })
            .expect("proposal");
    }
    raw(&db_path(&dir))
        .execute_batch("UPDATE proposals SET status = 'unknown' WHERE id = 'p3'; UPDATE proposals SET status = 'rejected' WHERE id = 'p4'")
        .expect("states");
    storage
        .mark_decider(
            &[],
            &[
                "p1".to_string(),
                "p2".to_string(),
                "p3".to_string(),
                "p4".to_string(),
            ],
            &[],
            &t(9),
        )
        .expect("mark");
    assert_eq!(
        proposal_ids(&storage.owner_proposals().expect("list")),
        ["p2", "p3", "p1"]
    );
    storage.close().expect("close");
}

// it: prunes digest lines posted more than 7 days ago and keeps pending and recent ones
#[test]
fn prunes_old_posted_digest_lines() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let storage = open(&path);
    let now = fleet::time::now_ms();
    let ago = |days: i64| fleet::time::iso_string(now - days * 24 * 3_600_000);
    for (item, days) in [("old", 8), ("recent", 2)] {
        storage
            .capture_digest("event", item, "", item, &ago(days + 1))
            .expect("capture");
    }
    storage
        .capture_digest("event", "pending", "", "pending", &ago(0))
        .expect("capture");
    storage
        .mark_digest_posted(&ago(9), &ago(8))
        .expect("old posted");
    storage
        .mark_digest_posted(&ago(3), &ago(2))
        .expect("recent posted");
    storage.prune("2000-01-01T00:00:00.000Z").expect("prune");
    let raw = raw(&path);
    let items: Vec<String> = raw
        .prepare("SELECT item FROM slack_digest ORDER BY item")
        .expect("prepare")
        .query_map([], |row| row.get(0))
        .expect("query")
        .map(|row| row.expect("row"))
        .collect();
    assert_eq!(items, ["pending", "recent"]);
}

#[test]
fn upgrades_populated_v37_preserving_source_receipts_and_subscriptions() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let conn = raw(&path);
    for migration in &MIGRATIONS[..37] {
        conn.execute_batch(migration).expect("v37 migration");
    }
    conn.pragma_update(None, "user_version", 37)
        .expect("version");
    drop(conn);
    // Populate through the current API, then remove only the new empty tables to freeze v37.
    let db = open(&path);
    db.record_thread(&new_thread("t1")).expect("thread");
    db.set_thread_state("t1", ThreadState::Sleeping, &ThreadFields::default())
        .expect("sleeping");
    db.set_subscription(&fleet::storage::db::Subscription {
        thread: "t1".into(),
        source: "github".into(),
        key: "o/r#1".into(),
        following: true,
    })
    .expect("subscription");
    db.record_source_event(
        &fleet::storage::db::SourceEvent {
            id: "e1".into(),
            source: "github".into(),
            key: "o/r#1".into(),
            generation: "one".into(),
            text: "observed".into(),
            mode: "observe".into(),
            state: "observed".into(),
            policy_version: 1,
            created_at: now_iso(),
            decision: None,
        },
        &[],
        None,
    )
    .expect("receipt");
    drop(db);
    let conn = raw(&path);
    conn.execute_batch(&format!("{UNDO_V69}{UNDO_V68}{}ALTER TABLE sessions DROP COLUMN runtime; DROP TABLE thread_pr_targets; DROP TABLE ci_steps; DROP TABLE ci_reads; DROP TABLE ci_incidents; DROP TABLE deferred_handovers; DROP TABLE queued_starts; DROP TABLE queue_caps; DROP TABLE health_buckets; ALTER TABLE owner_prs DROP COLUMN review; DROP TABLE tech_pr_messages; DROP TABLE tech_pr_scans; ALTER TABLE questions DROP COLUMN recommended_text; DROP TABLE pr_autofix; ALTER TABLE sessions DROP COLUMN stage; ALTER TABLE sessions DROP COLUMN profile; DROP TABLE relays; ALTER TABLE slack_reviews DROP COLUMN evidence_at; ALTER TABLE slack_reviews DROP COLUMN evidence_key; ALTER TABLE threads DROP COLUMN note; ALTER TABLE threads DROP COLUMN note_at; DROP INDEX sessions_one_shot; ALTER TABLE sessions DROP COLUMN ask_id; DROP TABLE slack_notification_routes; DROP TABLE automation_runs; DROP TABLE automation_rules; DROP TABLE slack_review_sources; DROP TABLE slack_reviews; DROP TABLE ahead_processes; DROP TABLE ahead_runs; DROP TABLE ahead_jobs; ALTER TABLE owner_events DROP COLUMN tick; ALTER TABLE tickets DROP COLUMN tick; ALTER TABLE tickets DROP COLUMN specialist; ALTER TABLE questions DROP COLUMN tick; ALTER TABLE threads DROP COLUMN limited_until; ALTER TABLE threads DROP COLUMN profile; ALTER TABLE threads DROP COLUMN primary_profile; ALTER TABLE threads DROP COLUMN primary_until; PRAGMA user_version=37;", UNDO_V67)).expect("freeze v37");
    drop(conn);
    let db = open(&path);
    assert_eq!(
        db.subscribers("github", "o/r#1", None)
            .expect("subscribers"),
        vec!["t1"]
    );
    assert_eq!(
        db.source_event("e1").expect("receipt").expect("row").state,
        "observed"
    );
    assert!(db.ahead_jobs(None, 10).expect("new jobs").is_empty());
    drop(db);
    let conn = raw(&path);
    assert_eq!(user_version(&conn), SCHEMA_VERSION);
    assert_eq!(violations(&conn), 0);
}

// it: upgrades a v40 database to v41 keeping its threads and an interrupted handover, and keeps a profile across reopens
#[test]
fn upgrades_a_v40_database_keeping_threads_and_a_handover_and_keeps_a_profile() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let db = open(&path);
    db.record_thread(&new_thread("t1")).expect("thread");
    db.hand_over(
        "t1",
        &fleet::storage::db::Handover {
            harness: Some(fleet::config::schema::HarnessKind::Pi),
            profile: None,
            model: None,
            effort: None,
            step: Some("Implement.".into()),
            from: Some("s1".into()),
            key: "t1:handover:1".into(),
            event: "handed over to pi".into(),
            primary: None,
        },
    )
    .expect("handover");
    drop(db);
    raw(&path)
        .execute_batch(&format!("{UNDO_V69}{UNDO_V68}{}ALTER TABLE sessions DROP COLUMN runtime; DROP TABLE thread_pr_targets; DROP TABLE ci_steps; DROP TABLE ci_reads; DROP TABLE ci_incidents; DROP TABLE deferred_handovers; DROP TABLE queued_starts; DROP TABLE queue_caps; DROP TABLE health_buckets; ALTER TABLE owner_prs DROP COLUMN review; DROP TABLE tech_pr_messages; DROP TABLE tech_pr_scans; ALTER TABLE questions DROP COLUMN recommended_text; DROP TABLE pr_autofix; ALTER TABLE sessions DROP COLUMN stage; ALTER TABLE sessions DROP COLUMN profile; DROP TABLE relays; ALTER TABLE slack_reviews DROP COLUMN evidence_at; ALTER TABLE slack_reviews DROP COLUMN evidence_key; ALTER TABLE threads DROP COLUMN note; ALTER TABLE threads DROP COLUMN note_at; DROP INDEX sessions_one_shot; ALTER TABLE sessions DROP COLUMN ask_id; DROP TABLE slack_notification_routes; ALTER TABLE owner_events DROP COLUMN tick; ALTER TABLE tickets DROP COLUMN tick; ALTER TABLE tickets DROP COLUMN specialist; ALTER TABLE questions DROP COLUMN tick; ALTER TABLE threads DROP COLUMN limited_until; ALTER TABLE threads DROP COLUMN profile; ALTER TABLE threads DROP COLUMN primary_profile; ALTER TABLE threads DROP COLUMN primary_until; ALTER TABLE slack_reviews DROP COLUMN executor; ALTER TABLE slack_reviews DROP COLUMN receipt; DROP TABLE slack_review_sources; PRAGMA user_version = 40", UNDO_V67))
        .expect("downgrade");
    let db = open(&path);
    let thread = db.thread("t1").expect("read").expect("t1");
    assert_eq!(thread.harness, Some(fleet::config::schema::HarnessKind::Pi));
    assert_eq!(thread.handover_from.as_deref(), Some("s1"));
    assert_eq!(thread.profile, None);
    db.set_thread_profile(
        "t1",
        Some(fleet::config::schema::HarnessKind::Pi),
        Some("pi-glm"),
        false,
    )
    .expect("profile");
    drop(db);
    assert_eq!(user_version(&raw(&path)), SCHEMA_VERSION);
    let db = open(&path);
    let thread = db.thread("t1").expect("read").expect("t1");
    assert_eq!(thread.profile.as_deref(), Some("pi-glm"));
    assert_eq!(thread.handover_from.as_deref(), Some("s1"));
}

// it: upgrades a v41 database to v42 keeping its threads, and keeps a usage-limit mark across reopens
#[test]
fn upgrades_a_v41_database_and_keeps_a_usage_limit_mark() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let db = open(&path);
    db.record_thread(&new_thread("t1")).expect("thread");
    drop(db);
    raw(&path)
        .execute_batch(&format!("{UNDO_V69}{UNDO_V68}{}ALTER TABLE sessions DROP COLUMN runtime; DROP TABLE thread_pr_targets; DROP TABLE ci_steps; DROP TABLE ci_reads; DROP TABLE ci_incidents; DROP TABLE deferred_handovers; DROP TABLE queued_starts; DROP TABLE queue_caps; DROP TABLE health_buckets; ALTER TABLE owner_prs DROP COLUMN review; DROP TABLE tech_pr_messages; DROP TABLE tech_pr_scans; ALTER TABLE questions DROP COLUMN recommended_text; DROP TABLE pr_autofix; ALTER TABLE sessions DROP COLUMN stage; ALTER TABLE sessions DROP COLUMN profile; DROP TABLE relays; ALTER TABLE slack_reviews DROP COLUMN evidence_at; ALTER TABLE slack_reviews DROP COLUMN evidence_key; ALTER TABLE threads DROP COLUMN note; ALTER TABLE threads DROP COLUMN note_at; DROP INDEX sessions_one_shot; ALTER TABLE sessions DROP COLUMN ask_id; DROP TABLE slack_notification_routes; ALTER TABLE owner_events DROP COLUMN tick; ALTER TABLE tickets DROP COLUMN tick; ALTER TABLE tickets DROP COLUMN specialist; ALTER TABLE questions DROP COLUMN tick; ALTER TABLE threads DROP COLUMN limited_until; ALTER TABLE threads DROP COLUMN primary_profile; ALTER TABLE threads DROP COLUMN primary_until; ALTER TABLE slack_reviews DROP COLUMN executor; ALTER TABLE slack_reviews DROP COLUMN receipt; DROP TABLE slack_review_sources; PRAGMA user_version = 41", UNDO_V67))
        .expect("downgrade");
    let db = open(&path);
    assert_eq!(
        db.thread("t1").expect("read").expect("t1").limited_until,
        None
    );
    db.set_limited_until("t1", Some("2026-10-30T14:00:00.000Z"))
        .expect("limited");
    drop(db);
    assert_eq!(user_version(&raw(&path)), SCHEMA_VERSION);
    let db = open(&path);
    assert_eq!(
        db.thread("t1")
            .expect("read")
            .expect("t1")
            .limited_until
            .as_deref(),
        Some("2026-10-30T14:00:00.000Z")
    );
    db.set_limited_until("t1", None).expect("cleared");
    assert_eq!(
        db.thread("t1").expect("read").expect("t1").limited_until,
        None
    );
}

#[test]
fn answers_an_agents_last_one_shot_without_its_tick_sessions_or_panes() {
    let dir = temp_dir();
    let storage = open(&db_path(&dir));
    let (run, _) = storage.begin_run(1).expect("begin run");
    assert_eq!(storage.last_one_shot("alpha").expect("last"), None);
    storage
        .begin_session(
            "ask",
            run.id,
            "claude",
            None,
            Some("alpha"),
            Some("c1"),
            None,
        )
        .expect("ask");
    storage
        .end_session(
            "ask",
            &SessionEnd {
                outcome: SessionOutcome::Ok,
                exit_code: Some(0),
                tokens: None,
            },
        )
        .expect("end");
    let ticked = tick(
        "tick:alpha:brief:2026-10-17T10:30",
        "2026-10-17T08:30:00.000Z",
        "alpha",
    );
    storage
        .advance_schedule("alpha", "brief", &ticked.admitted_at, Some(&ticked))
        .expect("advance");
    storage
        .begin_session(
            "ticked",
            run.id,
            "claude",
            None,
            Some("alpha"),
            Some(&ticked.id),
            None,
        )
        .expect("tick session");
    let pane = PaneFields {
        agent_name: "alpha".into(),
        cwd: "/w".into(),
        thread: None,
    };
    storage
        .begin_session(
            "pane",
            run.id,
            "claude",
            Some(&pane),
            Some("alpha"),
            None,
            None,
        )
        .expect("pane");
    storage
        .begin_session("beta", run.id, "claude", None, Some("beta"), None, None)
        .expect("beta");
    let last = storage.last_one_shot("alpha").expect("last").expect("one");
    assert_eq!(
        (last.id.as_str(), last.outcome.as_deref()),
        ("ask", Some("ok"))
    );
    storage
        .begin_session("asked", run.id, "claude", None, Some("alpha"), None, None)
        .expect("asked");
    let last = storage.last_one_shot("alpha").expect("last").expect("one");
    assert_eq!((last.id.as_str(), last.outcome.as_deref()), ("asked", None));
}

#[test]
fn notification_routes_and_claims_survive_reopen_and_only_confirmed_roots_are_reused() {
    use fleet::storage::db::{NewSlackPost, SlackKind, SlackNotificationRoute};
    let dir = temp_dir();
    let path = db_path(&dir);
    let storage = open(&path);
    let route = SlackNotificationRoute {
        channel: "C1".into(),
        subject: "pr:a/b#7".into(),
        root_ts: None,
        created_at: "2026-11-09T10:00:00.000Z".into(),
    };
    storage
        .begin_slack_notification_sending("a", &route)
        .unwrap();
    assert!(
        storage
            .slack_notification_root_pending("C1", &route.subject, "2026-11-08T10:00:00.000Z")
            .unwrap()
    );
    assert!(
        !storage
            .slack_notification_root_pending("C2", &route.subject, "2026-11-08T10:00:00.000Z")
            .unwrap()
    );
    assert!(
        !storage
            .slack_notification_root_pending("C1", &route.subject, &route.created_at)
            .unwrap()
    );
    assert_eq!(
        storage
            .slack_notification_parent("C1", &route.subject, "0")
            .unwrap(),
        None
    );
    let mut rebound = route.clone();
    rebound.root_ts = Some("wrong".into());
    storage
        .begin_slack_notification_sending("a", &rebound)
        .unwrap();
    assert_eq!(
        storage.slack_notification_route("a").unwrap(),
        Some(route.clone())
    );
    storage.close().unwrap();
    let storage = open(&path);
    assert_eq!(
        storage.slack_notification_route("a").unwrap(),
        Some(route.clone())
    );
    storage
        .insert_slack_post(&NewSlackPost {
            channel: "C1".into(),
            ts: "10.0".into(),
            kind: SlackKind::Event,
            item: "a".into(),
            thread: None,
            generation: String::new(),
            posted_at: route.created_at.clone(),
        })
        .unwrap();
    assert_eq!(
        storage
            .slack_notification_parent("C1", &route.subject, "0")
            .unwrap()
            .as_deref(),
        Some("10.0")
    );
    assert_eq!(
        storage
            .slack_notification_parent("C1", &route.subject, "2026-11-10")
            .unwrap(),
        None
    );
    storage
        .begin_slack_notification_sending("reply", &rebound)
        .unwrap();
    assert!(
        !storage
            .slack_notification_root_pending("C1", &route.subject, "0")
            .unwrap()
    );
}

#[test]
fn notification_route_claim_and_batch_acknowledgement_roll_back_atomically() {
    use fleet::storage::db::SlackNotificationRoute;
    let dir = temp_dir();
    let path = db_path(&dir);
    let storage = open(&path);
    let db = raw(&path);
    db.execute_batch("CREATE TRIGGER reject_claim BEFORE INSERT ON slack_sending BEGIN SELECT RAISE(ABORT,'refused'); END;").unwrap();
    let route = SlackNotificationRoute {
        channel: "C1".into(),
        subject: "one".into(),
        root_ts: None,
        created_at: "now".into(),
    };
    assert!(
        storage
            .begin_slack_notification_sending("x", &route)
            .is_err()
    );
    assert!(storage.slack_notification_route("x").unwrap().is_none());
    db.execute_batch("CREATE TRIGGER reject_ack BEFORE INSERT ON interruptions WHEN NEW.key='second' BEGIN SELECT RAISE(ABORT,'refused'); END;").unwrap();
    assert!(
        storage
            .record_interruptions(&["first", "second"], "now")
            .is_err()
    );
    assert!(!storage.interrupted("first").unwrap());
}

#[test]
fn v49_slack_posts_and_ambiguous_sends_survive_notification_migration() {
    use fleet::storage::db::SlackKind;
    let dir = temp_dir();
    let path = db_path(&dir);
    let db = raw(&path);
    for migration in &MIGRATIONS[..49] {
        db.execute_batch(migration).unwrap();
    }
    db.execute_batch("INSERT INTO slack_posts(channel,ts,kind,item,generation,posted_at) VALUES ('C1','1.0','event','old','','then'); INSERT INTO slack_sending(kind,item,generation,channel,started_at) VALUES ('event','unsure','','C1','then'); PRAGMA user_version=49;").unwrap();
    drop(db);
    let storage = open(&path);
    assert!(storage.slack_post("C1", "1.0").unwrap().is_some());
    assert!(
        storage
            .slack_sending(SlackKind::Event, "unsure", "")
            .unwrap()
            .is_some()
    );
    assert!(storage.slack_notification_route("old").unwrap().is_none());
    assert!(
        storage
            .slack_notification_route("unsure")
            .unwrap()
            .is_none()
    );
}

#[test]
fn pruning_keeps_ambiguous_routes_but_removes_unreferenced_old_routes() {
    use fleet::storage::db::SlackNotificationRoute;
    let dir = temp_dir();
    let storage = open(&db_path(&dir));
    let old = "2026-11-01T10:00:00.000Z";
    let route = SlackNotificationRoute {
        channel: "C1".into(),
        subject: "same".into(),
        root_ts: None,
        created_at: old.into(),
    };
    storage
        .begin_slack_notification_sending("pending", &route)
        .unwrap();
    storage
        .begin_slack_notification_sending("abandoned", &route)
        .unwrap();
    storage
        .end_slack_sending(SlackKind::Event, "abandoned", "")
        .unwrap();
    storage
        .begin_slack_notification_sending("posted", &route)
        .unwrap();
    storage
        .insert_slack_post(&NewSlackPost {
            channel: "C1".into(),
            ts: "1.0".into(),
            kind: SlackKind::Event,
            item: "posted".into(),
            thread: None,
            generation: String::new(),
            posted_at: old.into(),
        })
        .unwrap();
    storage
        .slack_mark_rendered("C1", "1.0", 0, old, Some(old))
        .unwrap();
    storage.prune("2026-11-09T10:00:00.000Z").unwrap();
    assert!(
        storage
            .slack_notification_route("pending")
            .unwrap()
            .is_some()
    );
    assert!(
        storage
            .slack_notification_route("abandoned")
            .unwrap()
            .is_none()
    );
    assert!(
        storage
            .slack_notification_route("posted")
            .unwrap()
            .is_none()
    );
}

#[test]
fn a_watcher_review_keeps_its_lifecycle_evidence() {
    use fleet::storage::db::{SlackReview, SlackReviewExecutor};
    let dir = temp_dir();
    let storage = open(&db_path(&dir));
    let row = SlackReview {
        thread: "w-00000000000000000000000000000001".into(),
        channel: "D123".into(),
        root_ts: "1.0".into(),
        request_ts: "1.1".into(),
        repo: "o/r".into(),
        number: 7,
        head: "a".repeat(40),
        reviewer: "me".into(),
        own: false,
        baseline_review: 0,
        executor: SlackReviewExecutor::Watcher,
        receipt: None,
        created_at: "2026-11-13T00:00:00.000Z".into(),
        verify_started_at: None,
        result: None,
        reaction: "pending".into(),
        reacted_at: None,
    };
    storage.insert_slack_review(&row).unwrap();
    let id = row.thread.as_str();
    assert_eq!(storage.slack_review_evidence(id).unwrap(), None);
    storage
        .set_slack_review_evidence(id, "Council 1 running", "2026-11-13T00:05:00.000Z")
        .unwrap();
    assert_eq!(
        storage.slack_review_evidence(id).unwrap(),
        Some((
            "Council 1 running".into(),
            "2026-11-13T00:05:00.000Z".into()
        ))
    );
    storage.close().unwrap();
    let storage = open(&db_path(&dir));
    assert!(storage.slack_review_evidence(id).unwrap().is_some());
    storage.close().unwrap();
}

fn relay_question(id: &str, chain: &str) -> NewQuestion {
    NewQuestion {
        id: id.to_string(),
        from: QuestionFrom::Thread("t1".to_string()),
        project: some("p1"),
        chain: chain.to_string(),
        digest: id.to_string(),
        session_id: None,
        text: "Plan READY. go?".to_string(),
        options: vec![QuestionOption {
            key: "go".to_string(),
            label: "Go".to_string(),
        }],
        created_at: "2026-11-14T00:00:00.000Z".to_string(),
    }
}

// it: keeps a relay row, writes it only from the phase it read, fences a verdict by attempt and records authors once
#[test]
fn keeps_a_relay_and_fences_its_writes() {
    use fleet::storage::db::{Handover, RelayPhase, RelayRecord};
    let dir = temp_dir();
    let storage = open(&db_path(&dir));
    record(&storage, "t1");
    let relay = RelayRecord::new("t1", "fable", "sonnet", "anthropic");
    storage.create_relay(&relay).expect("create");
    assert_eq!(storage.relay("t1").expect("read"), Some(relay.clone()));
    assert_eq!(storage.live_relays().expect("live"), vec![relay.clone()]);
    storage.relay_author("t1", "zai").expect("author");
    storage.relay_author("t1", "zai").expect("author");
    let read = storage.relay("t1").expect("read").expect("row");
    assert_eq!(read.authors, strings(&["anthropic", "zai"]));
    let judging = RelayRecord {
        phase: RelayPhase::Judging,
        attempt: some("a1"),
        print: some("p1"),
        adversary: some("sol"),
        adversary_family: some("openai"),
        runs: 1,
        ..read.clone()
    };
    assert!(
        !storage
            .put_relay(&judging, RelayPhase::Asking)
            .expect("put")
    );
    assert!(
        storage
            .put_relay(&judging, RelayPhase::Planning)
            .expect("put")
    );
    assert!(
        !storage
            .relay_verdict("t1", "a0", "approve", "ok")
            .expect("stale")
    );
    assert!(
        storage
            .relay_verdict("t1", "a1", "approve", "ok")
            .expect("verdict")
    );
    assert!(
        !storage
            .relay_verdict("t1", "a1", "contest", "no")
            .expect("twice")
    );
    let read = storage.relay("t1").expect("read").expect("row");
    assert_eq!(
        (read.verdict.as_deref(), read.findings.as_deref()),
        (Some("approve"), Some("ok"))
    );
    let implementing = RelayRecord {
        phase: RelayPhase::Implementing,
        ..read.clone()
    };
    let handover = |key: &str| Handover {
        harness: None,
        profile: some("sonnet"),
        model: None,
        effort: None,
        step: some("Implement."),
        from: None,
        key: key.to_string(),
        event: "handed over".to_string(),
        primary: None,
    };
    assert_eq!(
        storage
            .relay_hand_over(&handover("t1:relay:1"), &implementing, RelayPhase::Asking)
            .expect("refused"),
        None
    );
    assert_eq!(thread_of(&storage, "t1").profile, None);
    storage
        .ask_owner(&relay_question("q1", "relay:contested:abc"), None)
        .expect("orphan");
    let thread = storage
        .relay_hand_over(&handover("t1:relay:2"), &implementing, RelayPhase::Judging)
        .expect("hand over")
        .expect("written");
    assert_eq!(thread.profile.as_deref(), Some("sonnet"));
    assert_eq!(
        storage.question("q1").expect("read").expect("row").status,
        QuestionStatus::Withdrawn
    );
    assert_eq!(
        storage.relay("t1").expect("read").expect("row").phase,
        RelayPhase::Implementing
    );
    storage.relay_author("t1", "openai").expect("author");
    assert_eq!(
        storage.relay("t1").expect("read").expect("row").authors,
        strings(&["anthropic", "zai"])
    );
    let stopped = RelayRecord {
        phase: RelayPhase::Stopped,
        ..implementing
    };
    assert!(
        storage
            .put_relay(&stopped, RelayPhase::Implementing)
            .expect("put")
    );
    assert!(storage.live_relays().expect("live").is_empty());
}

// it: asks the owner a relay question no thread path sees: plan, escalated, out of the thread's own lists and of the watchdog hold
#[test]
fn asks_the_owner_a_relay_question_apart_from_the_thread_ones() {
    let dir = temp_dir();
    let storage = open(&db_path(&dir));
    record(&storage, "t1");
    let asked = storage
        .ask_owner(&relay_question("q1", "relay:go:abc"), Some("go"))
        .expect("ask");
    assert_eq!(asked.status, QuestionStatus::Open);
    assert!(asked.escalated_at.is_some());
    assert_eq!(asked.recommended.as_deref(), Some("go"));
    assert!(storage.is_plan_question("q1").expect("plan"));
    assert!(storage.decider_questions(10).expect("decider").is_empty());
    assert_eq!(storage.open_thread_question("t1").expect("open"), None);
    assert!(
        storage
            .questions_from_thread("t1", 10)
            .expect("from")
            .is_empty()
    );
    assert!(!storage.watchdog_held("t1").expect("held"));
    storage
        .answer_question_by(
            "q1",
            &QuestionAnswer {
                key: some("go"),
                text: None,
                at: "2026-11-14T00:01:00.000Z".to_string(),
            },
            "owner",
        )
        .expect("answer");
    assert!(!storage.waiting_answer("t1").expect("waiting"));
    assert!(
        storage
            .undelivered_answers()
            .expect("undelivered")
            .is_empty()
    );
    assert!(!storage.watchdog_held("t1").expect("held"));
}

// it: upgrades a populated v55 database: old sessions keep no profile or stage, new ones store theirs
#[test]
fn v56_session_labels_upgrade_and_round_trip() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let db = raw(&path);
    for migration in &MIGRATIONS[..55] {
        db.execute_batch(migration).unwrap();
    }
    db.execute_batch(&format!(
        "INSERT INTO daemon_runs (id, pid, started_at) VALUES (1, 1, '{OLD}');
        INSERT INTO sessions (id, run_id, kind, harness, started_at, chain) VALUES
            ('old', 1, 'one-shot', 'codex', '{OLD}', 'plan-adversary:t1');
        PRAGMA user_version = 55;"
    ))
    .unwrap();
    drop(db);
    let storage = open(&path);
    let old = storage.session("old").unwrap().unwrap();
    assert_eq!((old.profile, old.stage), (None, None));
    let (run, _) = storage.begin_run(2).unwrap();
    storage
        .begin_labeled_session(
            "pane",
            run.id,
            "claude",
            Some(&pane("t1", "/d/t1", Some("t1"))),
            None,
            None,
            None,
            &SessionLabel {
                profile: Some("fable".into()),
                stage: Some(SessionStage::Plan),
                follow_up: false,
                launch: None,
            },
        )
        .unwrap();
    storage
        .begin_labeled_session(
            "judge",
            run.id,
            "codex",
            None,
            None,
            Some("plan-adversary:t1"),
            None,
            &SessionLabel {
                profile: Some("sol".into()),
                stage: Some(SessionStage::Adversary),
                follow_up: false,
                launch: None,
            },
        )
        .unwrap();
    storage
        .begin_session(
            "other",
            run.id,
            "codex",
            None,
            None,
            Some("plan-adversary:t2"),
            None,
        )
        .unwrap();
    storage.close().unwrap();
    let storage = open(&path);
    let pane = storage.session("pane").unwrap().unwrap();
    assert_eq!(pane.profile.as_deref(), Some("fable"));
    assert_eq!(pane.stage, Some(SessionStage::Plan));
    let judges = storage.adversary_sessions("t1").unwrap();
    let ids: Vec<&str> = judges.iter().map(|session| session.id.as_str()).collect();
    assert_eq!(ids, vec!["old", "judge"]);
    assert_eq!(judges[1].profile.as_deref(), Some("sol"));
    assert_eq!(judges[1].stage, Some(SessionStage::Adversary));
    let bad = raw(&path).execute("UPDATE sessions SET stage = 'judge' WHERE id = 'pane'", []);
    assert!(bad.is_err());
    storage.close().unwrap();
}

// it: upgrades a v56 database keeping legacy pr_autofix and watcher rows readable without blocking thread reviews
#[test]
fn upgrades_v56_and_preserves_legacy_pr_autofix_and_watcher_rows() {
    use fleet::storage::db::{SlackReview, SlackReviewExecutor};
    let dir = temp_dir();
    let path = db_path(&dir);
    let v56 = raw(&path);
    for migration in &MIGRATIONS[..56] {
        v56.execute_batch(migration).expect("migration");
    }
    v56.execute_batch("PRAGMA user_version = 56").expect("v56");
    drop(v56);
    let storage = open(&path);
    assert_eq!(
        storage.settings().expect("settings").schema_version,
        SCHEMA_VERSION
    );
    // Historical pr_autofix rows remain tolerated on disk and readable by metrics().
    raw(&path)
        .execute(
            "INSERT INTO pr_autofix (repo, number, passes, head, state, findings, detail, thread, requested_heads, clean_head, updated_at, delivered, starts, claimed_at)
             VALUES ('o/r', 7, 1, 'a', 'fixing', 2, 'detail', 't1', '[]', NULL, '2026-11-13T00:00:00.000Z', 1, 1, 100)",
            [],
        )
        .expect("insert legacy pr_autofix");
    let (metrics, _) = storage
        .metrics("2026-01-01T00:00:00.000Z", "2026-12-31T23:59:59.000Z")
        .expect("metrics");
    assert_eq!(metrics["autofix"]["prs"], 1);
    // A legacy pending watcher review row stays decodable, does not block a new thread
    // review on the same foreign PR, and a pending thread review is still deduplicated.
    let head = "a".repeat(40);
    let watcher_row = SlackReview {
        thread: "w-00000000000000000000000000000002".into(),
        channel: "C123".into(),
        root_ts: "1.0".into(),
        request_ts: "1.1".into(),
        repo: "o/r".into(),
        number: 7,
        head: head.clone(),
        reviewer: "me".into(),
        own: false,
        baseline_review: 0,
        executor: SlackReviewExecutor::Watcher,
        receipt: None,
        created_at: "2026-11-13T00:00:00.000Z".into(),
        verify_started_at: None,
        result: None,
        reaction: "pending".into(),
        reacted_at: None,
    };
    storage.insert_slack_review(&watcher_row).expect("watcher");
    assert_eq!(
        storage
            .pending_slack_review_for("o/r", 7, &head, "me", false)
            .expect("pending without thread"),
        None
    );
    let thread_row = SlackReview {
        thread: "t-new-review".into(),
        request_ts: "1.2".into(),
        executor: SlackReviewExecutor::Thread,
        ..watcher_row
    };
    storage.insert_slack_review(&thread_row).expect("thread");
    assert_eq!(
        storage
            .pending_slack_review_for("o/r", 7, &head, "me", false)
            .expect("pending thread")
            .map(|r| r.thread),
        Some("t-new-review".to_string())
    );
    // Sharing the same Slack parent transfers source ownership to the new thread row so the
    // retired watcher row cannot overwrite reactions on the shared parent message.
    assert_eq!(
        storage
            .slack_message_reviews("C123", "1.0")
            .expect("owner")
            .pop()
            .map(|review| review.thread),
        Some("t-new-review".to_string())
    );
    storage.close().expect("close");
}

fn metrics_fixture() -> (tempfile::TempDir, Storage) {
    let dir = temp_dir();
    let storage = open(&db_path(&dir));
    let conn = raw(&db_path(&dir));
    conn.execute_batch(r#"
        INSERT INTO questions (id,from_agent,chain,digest,text,options,status,created_at,
            escalated_at,recommended,recommended_text,answer_key,answer_text,answered_at) VALUES
        ('key','a','c','1','q','[]','answered','2026-11-01T00:00:00.000Z',
            '2026-11-07T00:00:00.000Z','a',NULL,'a',NULL,'2026-11-07T00:00:02.000Z'),
        ('text','a','c','2','q','[]','answered','2026-11-08T00:00:00.000Z',
            '2026-11-08T00:00:00.000Z',NULL,'do it',NULL,'do it','2026-11-08T00:00:04.000Z'),
        ('key2','a','c','8','q','[]','answered','2026-11-08T00:00:00.000Z',
            '2026-11-08T00:00:00.000Z','a',NULL,'a',NULL,'2026-11-08T00:00:02.000Z'),
        ('other','a','c','3','q','[]','answered','2026-11-08T00:00:00.000Z',
            '2026-11-08T00:00:00.000Z','a',NULL,'b',NULL,'2026-11-08T00:00:06.000Z'),
        ('bare','a','c','4','q','[]','open','2026-11-08T00:00:00.000Z',
            '2026-11-08T00:00:00.000Z',NULL,NULL,NULL,NULL,NULL),
        ('future-answer','a','c','5','q','[]','answered','2026-11-08T00:00:00.000Z',
            '2026-11-08T00:00:00.000Z','a',NULL,'a',NULL,'2026-11-15T00:00:00.000Z'),
        ('old','a','c','6','q','[]','answered','2026-11-01T00:00:00.000Z',
            '2026-11-06T23:59:59.999Z','a',NULL,'a',NULL,'2026-11-08T00:00:00.000Z'),
        ('end','a','c','7','q','[]','open','2026-11-14T00:00:00.000Z',
            '2026-11-14T00:00:00.000Z',NULL,NULL,NULL,NULL,NULL);
        INSERT INTO owner_events (id,kind,subject,body,created_at,acted_at) VALUES
        ('acted','ready','1','{}','2026-11-07T00:00:00.000Z','2026-11-08T00:00:00.000Z'),
        ('unacted','ready','2','{}','2026-11-08T00:00:00.000Z',NULL),
        ('future','ready','3','{}','2026-11-08T00:00:00.000Z','2026-11-15T00:00:00.000Z'),
        ('old','ready','4','{}','2026-11-06T23:59:59.999Z','2026-11-08T00:00:00.000Z');
        INSERT INTO slack_posts(channel,ts,kind,item,generation,posted_at) VALUES
        ('c','1','event','acted','','2026-11-08T00:00:00.000Z'),
        ('c','2','review','r','','2026-11-08T00:00:00.000Z'),
        ('c','3','event','old','','2026-11-06T23:59:59.999Z'),
        ('c','4','event','future','','2026-11-14T00:00:00.000Z');
        INSERT INTO slack_digest(kind,item,generation,line,captured_at,posted_at) VALUES
        ('event','1','','line','2026-11-01T00:00:00.000Z','2026-11-08T00:00:00.000Z'),
        ('event','2','','line','2026-11-08T00:00:00.000Z','2026-11-08T00:00:00.000Z'),
        ('event','3','','line','2026-11-09T00:00:00.000Z','2026-11-09T00:00:00.000Z'),
        ('event','old','','line','2026-11-01T00:00:00.000Z','2026-11-06T23:59:59.999Z'),
        ('event','pending','','line','2026-11-08T00:00:00.000Z',NULL);
        INSERT INTO slack_reviews(thread,channel,root_ts,request_ts,repo,number,head,reviewer,
            own,baseline_review,created_at,result,reacted_at) VALUES
        ('approved','c','1','1','O/R',1,'head','owner',0,0,'2026-11-07T00:00:00.000Z',
            '{"verdict":"approved","review_url":"https://github.com/O/R/pull/1#pullrequestreview-11"}',
            '2026-11-07T00:00:02.000Z'),
        ('changes','c','2','2','O/R',2,'head','owner',0,0,'2026-11-08T00:00:00.000Z',
            '{"verdict":"changes-requested","review_url":"https://github.com/O/R/pull/2#pullrequestreview-12"}',
            '2026-11-08T00:00:04.000Z'),
        ('own','c','3','3','O/R',3,'head','owner',1,0,'2026-11-08T00:00:00.000Z',
            '{"verdict":"commented","review_url":null}','2026-11-08T00:00:06.000Z'),
        ('dry','c','9','9','O/R',9,'head','owner',0,0,'2026-11-08T00:00:00.000Z',
            '{"verdict":"commented","review_url":null}','2026-11-08T00:00:05.000Z'),
        ('failed','c','4','4','O/R',4,'head','owner',0,0,'2026-11-08T00:00:00.000Z',
            '{"verdict":"failed"}','2026-11-08T00:00:08.000Z'),
        ('pending','c','5','5','O/R',5,'head','owner',0,0,'2026-11-08T00:00:00.000Z',NULL,NULL),
        ('bad','c','6','6','O/R',6,'head','owner',0,0,'2026-11-08T00:00:00.000Z',
            'invalid json','2026-11-08T00:00:10.000Z'),
        ('old','c','7','7','O/R',7,'head','owner',0,0,'2026-11-06T23:59:59.999Z',
            '{"verdict":"approved"}','2026-11-08T00:00:00.000Z'),
        ('future','c','8','8','O/R',8,'head','owner',0,0,'2026-11-14T00:00:00.000Z',NULL,NULL);
        INSERT INTO threads(id,project,slug,dir,task,state,error,created_by,created_at,updated_at) VALUES
        ('lost','p','lost','/d','task','failed','session lost','owner','2026-11-01T00:00:00.000Z','2026-11-08T00:00:00.000Z'),
        ('spawn','p','spawn','/d','task','failed','spawn failed','owner','2026-11-07T00:00:00.000Z','2026-11-08T00:00:00.000Z'),
        ('long','p','long','/d','task','failed','herdr: ' || printf('%.100c', 'x'),'owner','2026-11-01T00:00:00.000Z','2026-11-08T00:00:00.000Z'),
        ('old','p','old','/d','task','failed','old failure','owner','2026-11-01T00:00:00.000Z','2026-11-06T23:59:59.999Z'),
        ('live','p','live','/d','task','working',NULL,'owner','2026-11-07T00:00:00.000Z','2026-11-08T00:00:00.000Z'),
        ('future','p','future','/d','task','failed','future','owner','2026-11-14T00:00:00.000Z','2026-11-14T00:00:00.000Z');
        INSERT INTO pr_autofix(repo,number,passes,head,state,findings,updated_at) VALUES
        ('o/r',1,2,'h','exhausted',3,'2026-11-08T00:00:00.000Z'),
        ('o/r',2,1,'h','fixing',2,'2026-11-08T00:00:00.000Z'),
        ('o/r',3,0,'h','clean',0,'2026-11-08T00:00:00.000Z'),
        ('o/r',4,2,'h','exhausted',9,'2026-11-06T23:59:59.999Z');
        INSERT INTO source_events(id,source,source_key,generation,text,mode,state,policy_version,created_at,decision) VALUES
        ('steer','owner','t','1','go','auto','done',1,'2026-11-07T00:00:00.000Z','owner steer'),
        ('relay','owner','t','4','go','auto','done',1,'2026-11-08T00:00:00.000Z','chief steer from the owner''s Slack DM'),
        ('relay-msg','owner','t','5','go','auto','done',1,'2026-11-08T00:00:00.000Z','chief steer from the owner''s Slack message'),
        ('reply','owner','t','2','go','auto','done',1,'2026-11-08T00:00:00.000Z','owner reply'),
        ('old','owner','t','3','go','auto','done',1,'2026-11-06T23:59:59.999Z','owner steer');
    "#).unwrap();
    (dir, storage)
}

#[test]
fn metrics_aggregate_retained_records_with_half_open_window() {
    let (dir, storage) = metrics_fixture();
    let since = "2026-11-07T00:00:00.000Z";
    let until = "2026-11-14T00:00:00.000Z";
    let observer = raw(&db_path(&dir));
    let version: i64 = observer
        .pragma_query_value(None, "data_version", |r| r.get(0))
        .unwrap();
    let (metrics, reviews) = storage.metrics(since, until).unwrap();
    assert_eq!(
        metrics["escalations"],
        json!({"total":6,"answered":4,"meanAnswerDelayMs":3500.0})
    );
    assert_eq!(
        metrics["recommendations"],
        json!({"withRecommendation":5,"share":5.0/6.0,
        "answeredWithRecommendation":4,"followed":3,"followedShare":0.75})
    );
    assert_eq!(
        metrics["notifications"],
        json!({"total":3,"acted":1,"actedShare":1.0/3.0})
    );
    assert_eq!(
        metrics["slackPosts"],
        json!({"immediate":2,"digestPosts":2,"digestItems":3,"pendingDigestItems":1})
    );
    assert_eq!(
        metrics["reviewRequests"],
        json!({"total":7,"byVerdict":{
        "approved":1,"changes-requested":1,"commented":2,"failed":1,"pending":1,"unknown":1},"meanTimeToVerdictMs":5000.0})
    );
    assert_eq!(
        metrics["githubVerdicts"],
        json!({"matched":0,"mismatched":0,"unavailable":2,"notApplicable":5})
    );
    assert_eq!(reviews.len(), 2);
    assert_eq!(
        metrics["failedThreads"],
        json!({"total":3,"byCause":{
            format!("herdr: {}", "x".repeat(73)):1,"session lost":1,"spawn failed":1}})
    );
    assert_eq!(
        metrics["autofix"],
        json!({"prs":3,"passes":3,"leftovers":5,"exhausted":1})
    );
    assert_eq!(metrics["ownerInteractions"]["steers"], 1);
    assert_eq!(metrics["ownerInteractions"]["relayedSteers"], 2);
    assert!(metrics["ownerInteractions"]["panePrompts"].is_null());
    assert!(
        metrics["ownerInteractions"]["note"]
            .as_str()
            .unwrap()
            .contains("unavailable")
    );
    assert_eq!(
        metrics["threadStarts"],
        json!({"total":2,"byDay":{"2026-11-07":2}})
    );
    assert_eq!(metrics, storage.metrics(since, until).unwrap().0);
    assert_eq!(
        version,
        observer
            .pragma_query_value(None, "data_version", |r| r.get::<_, i64>(0))
            .unwrap()
    );
    assert_eq!(user_version(&raw(&db_path(&dir))), SCHEMA_VERSION);
}

#[test]
fn metrics_empty_window_has_null_ratios_and_delays() {
    let dir = temp_dir();
    let storage = open(&db_path(&dir));
    let (metrics, reviews) = storage
        .metrics("2026-11-07T00:00:00.000Z", "2026-11-14T00:00:00.000Z")
        .unwrap();
    assert!(reviews.is_empty());
    for value in [
        &metrics["recommendations"]["share"],
        &metrics["recommendations"]["followedShare"],
        &metrics["notifications"]["actedShare"],
        &metrics["escalations"]["meanAnswerDelayMs"],
        &metrics["reviewRequests"]["meanTimeToVerdictMs"],
    ] {
        assert!(value.is_null(), "{value}");
    }
    assert_eq!(metrics["failedThreads"], json!({"total":0,"byCause":{}}));
}

#[test]
fn metrics_github_comparison_checks_verdict_head_reviewer_and_link() {
    let (_dir, storage) = metrics_fixture();
    let (_, reviews) = storage
        .metrics("2026-11-07T00:00:00.000Z", "2026-11-14T00:00:00.000Z")
        .unwrap();
    let approved = reviews.iter().find(|r| r.thread == "approved").unwrap();
    let actual = json!({"id":11,"state":"APPROVED","commit_id":"head","user":{"login":"OWNER"},
        "html_url":"https://github.com/O/R/pull/1#pullrequestreview-11","submitted_at":"2026-11-07T00:00:01.000Z"});
    assert_eq!(
        fleet::storage::db::metrics_review_endpoint(approved).as_deref(),
        Some("repos/O/R/pulls/1/reviews/11")
    );
    assert!(fleet::storage::db::metrics_review_matches(
        approved, &actual
    ));
    for (pointer, value) in [
        ("/state", json!("CHANGES_REQUESTED")),
        ("/commit_id", json!("other")),
        ("/user/login", json!("other")),
        (
            "/html_url",
            json!("https://github.com/O/R/pull/2#pullrequestreview-11"),
        ),
        ("/submitted_at", json!("2026-11-01T00:00:00.000Z")),
    ] {
        let mut wrong = actual.clone();
        *wrong.pointer_mut(pointer).unwrap() = value;
        assert!(
            !fleet::storage::db::metrics_review_matches(approved, &wrong),
            "{pointer}"
        );
    }
    let changes = reviews.iter().find(|r| r.thread == "changes").unwrap();
    let mut changed = actual.clone();
    changed["state"] = json!("CHANGES_REQUESTED");
    changed["id"] = json!(12);
    changed["html_url"] = json!("https://github.com/O/R/pull/2#pullrequestreview-12");
    changed["submitted_at"] = json!("2026-11-08T00:00:01.000Z");
    for state in ["CHANGES_REQUESTED", "COMMENTED"] {
        changed["state"] = json!(state);
        assert!(
            fleet::storage::db::metrics_review_matches(changes, &changed),
            "{state}"
        );
    }
    let mut bad = approved.clone();
    bad.result = Some(r#"{"verdict":"approved","review_url":"https://evil.test/O/R/pull/1#pullrequestreview-11"}"#.into());
    assert!(fleet::storage::db::metrics_review_endpoint(&bad).is_none());
}

#[test]
fn an_owner_thread_is_found_only_in_its_own_channel_and_kinds() {
    let dir = tempfile::tempdir().unwrap();
    let storage = open(&dir.path().join("fleet.db"));
    let row = |channel: &str, ts: &str, thread: Option<&str>, kind: SlackInboxKind| SlackInboxRow {
        channel: channel.into(),
        ts: ts.into(),
        thread_ts: thread.map(str::to_string),
        kind,
        target: None,
        text: "owner".into(),
        state: SlackInboxState::Done,
        created_at: "2026-01-01T00:00:00.000Z".into(),
    };
    for row in [
        row("C1", "1.0", None, SlackInboxKind::Chief),
        row("C2", "2.1", Some("2.0"), SlackInboxKind::Mention),
        row("C3", "3.0", None, SlackInboxKind::Topo),
        row("C3", "3.1", Some("3.0"), SlackInboxKind::Command),
    ] {
        storage.insert_slack_inbox(&row).unwrap();
    }
    assert!(storage.slack_owner_thread("C1", "1.0").unwrap());
    assert!(storage.slack_owner_thread("C2", "2.0").unwrap());
    // The same root in another channel holds no owner row.
    assert!(!storage.slack_owner_thread("C9", "1.0").unwrap());
    assert!(!storage.slack_owner_thread("C1", "2.0").unwrap());
    assert!(!storage.slack_owner_thread("C2", "1.0").unwrap());
    // Rows the router does not run for the chief do not count.
    assert!(!storage.slack_owner_thread("C3", "3.0").unwrap());
}

#[test]
fn upgrades_v58_owner_prs_without_inventing_review_approval() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let conn = raw(&path);
    for migration in &MIGRATIONS[..58] {
        conn.execute_batch(migration).unwrap();
    }
    conn.execute_batch("INSERT INTO owner_prs(repo,number,url,title,draft,ready,seen) VALUES('o/r',7,'https://github.com/o/r/pull/7','kept',0,1,'[\"feedback-id\"]'); PRAGMA user_version=58;").unwrap();
    drop(conn);
    let storage = open(&path);
    let pr = storage.owner_pr("o/r", 7).unwrap().unwrap();
    assert!(pr.ready);
    assert_eq!(pr.seen, ["feedback-id"]);
    assert!(pr.review.is_none());
    assert!(storage.tech_pr_messages("CTECHPR").unwrap().is_empty());
    assert!(storage.tech_pr_scan("CTECHPR").unwrap().is_none());
}

// S4 baseline regression: the migration must preserve a populated v59 database.
#[test]
fn v59_health_upgrade_preserves_populated_sessions_and_wakes() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let db = raw(&path);
    for sql in &MIGRATIONS[..59] {
        db.execute_batch(sql).unwrap();
    }
    db.pragma_update(None, "user_version", 59).unwrap();
    db.execute_batch("INSERT INTO daemon_runs(id,pid,started_at) VALUES (1,42,'2026-11-16T12:00:00.000Z');
        INSERT INTO sessions(id,run_id,kind,harness,started_at) VALUES ('s-health',1,'one-shot','claude','2026-11-16T12:00:00.000Z');
        INSERT INTO threads(id,project,slug,dir,task,state,created_by,created_at,updated_at) VALUES ('t-health','p','health','/scratch','keep','sleeping','owner','2026-11-16T12:00:00.000Z','2026-11-16T12:00:00.000Z');
        INSERT INTO wakes(key,thread,rule,event,created_at) VALUES ('health','t-health','resumed','e','2026-11-16T12:00:00.000Z');").unwrap();
    let before: Vec<(String, String)> = ["sessions", "wakes"]
        .into_iter()
        .map(|table| {
            let sql: String = db
                .query_row("SELECT sql FROM sqlite_master WHERE name=?", [table], |r| {
                    r.get(0)
                })
                .unwrap();
            (table.to_string(), sql)
        })
        .collect();
    drop(db);
    let storage = open(&path);
    assert_eq!(storage.settings().unwrap().schema_version, SCHEMA_VERSION);
    let db = raw(&path);
    for (table, sql) in before {
        let expected = if table == "sessions" {
            format!(
                "{}, runtime TEXT, mode TEXT, follow_up INTEGER NOT NULL DEFAULT 0, launch TEXT, factory_order TEXT)",
                sql.strip_suffix(')').unwrap()
            )
        } else if table == "wakes" {
            format!("{}, head TEXT)", sql.strip_suffix(')').unwrap())
        } else {
            sql
        };
        assert_eq!(
            db.query_row::<String, _, _>(
                "SELECT sql FROM sqlite_master WHERE name=?",
                [&table],
                |r| r.get(0)
            )
            .unwrap(),
            expected
        );
        assert_eq!(
            db.query_row::<i64, _, _>(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
                .unwrap(),
            1
        );
    }
    let order: Option<String> = db
        .query_row(
            "SELECT factory_order FROM sessions WHERE id='s-health'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(order.is_none());
    assert_eq!(
        db.query_row::<i64, _, _>("SELECT count(*) FROM health_buckets", [], |r| r.get(0))
            .unwrap(),
        0
    );
    assert_eq!(violations(&db), 0);
    storage.close().unwrap();
}

// describe: queued thread starts (migration 61)

fn queued(id: &str, queue: &str, slug: &str) -> NewQueuedStart {
    NewQueuedStart {
        id: id.to_string(),
        queue: queue.to_string(),
        project: "p1".to_string(),
        slug: slug.to_string(),
        params: json!({ "project": "p1", "slug": slug, "task": "do it" }),
        created_by: "owner".to_string(),
        parent: None,
    }
}

fn item_state(storage: &Storage, id: &str) -> (QueuedStartState, Option<String>) {
    let item = storage.queue_item(id).unwrap().expect("item");
    (item.state, item.thread)
}

// it: upgrades a v60 database with both queue tables empty
#[test]
fn upgrades_a_v60_database_with_empty_queue_tables() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let db = raw(&path);
    for sql in &MIGRATIONS[..60] {
        db.execute_batch(sql).unwrap();
    }
    db.pragma_update(None, "user_version", 60).unwrap();
    drop(db);
    let storage = open(&path);
    assert_eq!(storage.settings().unwrap().schema_version, SCHEMA_VERSION);
    assert!(storage.queue_items().unwrap().is_empty());
    assert_eq!(storage.queue_cap("night").unwrap(), 1);
    storage.close().unwrap();
    let db = raw(&path);
    for table in ["queued_starts", "queue_caps"] {
        assert_eq!(
            db.query_row::<i64, _, _>(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
                .unwrap(),
            0
        );
    }
    assert_eq!(violations(&db), 0);
}

// it: lists a queue oldest first, counts its busy slots by thread state and ends an item only while it is queued
#[test]
fn queued_starts_keep_age_order_caps_and_end_only_from_queued() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let storage = open(&path);
    assert_eq!(storage.queue_add(&queued("q-b", "night", "b")).unwrap(), 0);
    assert_eq!(storage.queue_add(&queued("q-a", "night", "a")).unwrap(), 1);
    assert_eq!(storage.queue_add(&queued("q-c", "other", "c")).unwrap(), 0);
    assert_eq!(storage.queue_next("night").unwrap().unwrap().id, "q-b");
    assert_eq!(
        ids_of(&storage.queue_waiting().unwrap(), |item| &item.id),
        strings(&["q-b", "q-a", "q-c"])
    );
    let b = storage.queue_item("q-b").unwrap().unwrap();
    assert_eq!(b.params["task"], "do it");
    assert_eq!(
        (b.state, &b.thread, &b.error),
        (QueuedStartState::Queued, &None, &None)
    );
    assert!(
        !serde_json::to_string(&b).unwrap().contains("do it"),
        "a listed item carries no task text"
    );
    assert_eq!(storage.queued_slug("p1", "a").unwrap(), some("q-a"));
    assert_eq!(storage.queued_slug("p2", "a").unwrap(), None);

    assert_eq!(storage.queue_cap("night").unwrap(), 1);
    storage.set_queue_cap("night", 3, "owner").unwrap();
    storage.set_queue_cap("night", 2, "owner").unwrap();
    assert!(storage.set_queue_cap("night", 0, "owner").is_err());
    assert!(storage.set_queue_cap("night", 9, "owner").is_err());
    assert_eq!(storage.queue_cap("night").unwrap(), 2);
    assert_eq!(storage.queue_cap("other").unwrap(), 1);

    assert!(
        storage
            .queue_end("q-a", QueuedStartState::Started, "x")
            .is_err()
    );
    assert!(
        storage
            .queue_end("q-a", QueuedStartState::Failed, "refused")
            .unwrap()
    );
    assert!(
        !storage
            .queue_end("q-a", QueuedStartState::Cancelled, "again")
            .unwrap()
    );
    assert!(
        !storage
            .queue_end("q-none", QueuedStartState::Cancelled, "gone")
            .unwrap()
    );
    let a = storage.queue_item("q-a").unwrap().unwrap();
    assert_eq!(
        (a.state, a.error),
        (QueuedStartState::Failed, some("refused"))
    );
    assert_eq!(storage.queued_slug("p1", "a").unwrap(), None);
    assert_eq!(storage.queue_next("night").unwrap().unwrap().id, "q-b");

    let mut thread = new_thread("t-b");
    thread.slug = "b".into();
    storage.record_queued_thread(&thread, "q-b").unwrap();
    assert_eq!(
        item_state(&storage, "q-b"),
        (QueuedStartState::Started, some("t-b"))
    );
    assert_eq!(storage.queue_next("night").unwrap(), None);
    let db = raw(&path);
    for (state, busy) in [
        ("starting", 1),
        ("working", 1),
        ("blocked", 1),
        ("sleeping", 0),
        ("resolved", 0),
        ("failed", 0),
    ] {
        db.execute("UPDATE threads SET state = ? WHERE id = 't-b'", [state])
            .unwrap();
        assert_eq!(storage.queue_busy("night").unwrap(), busy, "{state}");
        assert_eq!(storage.queue_busy("other").unwrap(), 0);
        let listed = ids_of(&storage.queue_items().unwrap(), |item| &item.id);
        assert_eq!(listed.contains(&"q-b".to_string()), busy == 1, "{state}");
        assert!(listed.contains(&"q-a".to_string()) && listed.contains(&"q-c".to_string()));
    }
    db.execute(
        "UPDATE queued_starts SET updated_at = ? WHERE id = 'q-a'",
        [OLD],
    )
    .unwrap();
    assert_eq!(
        ids_of(&storage.queue_items().unwrap(), |item| &item.id),
        strings(&["q-c"])
    );
    assert!(
        db.execute_batch("UPDATE queued_starts SET state = 'started' WHERE id = 'q-c'")
            .is_err(),
        "a started item names its thread"
    );
    storage.close().unwrap();
}

// it: records a queued start's thread and its `started` state together, or neither
#[test]
fn a_queued_start_and_its_thread_are_written_in_one_transaction() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let storage = open(&path);
    storage.record_thread(&new_thread("t-dup")).unwrap();
    for (id, slug) in [("q-1", "one"), ("q-2", "two"), ("q-3", "three")] {
        storage.queue_add(&queued(id, "night", slug)).unwrap();
    }
    assert!(
        storage
            .record_queued_thread(&new_thread("t-dup"), "q-1")
            .is_err(),
        "the thread insert fails"
    );
    assert_eq!(
        item_state(&storage, "q-1"),
        (QueuedStartState::Queued, None)
    );

    storage
        .queue_end("q-2", QueuedStartState::Cancelled, "removed")
        .unwrap();
    let refused = err_text(storage.record_queued_thread(&new_thread("t-2"), "q-2"));
    assert_eq!(
        refused,
        "storage: record thread: queued start q-2 is not queued"
    );
    assert!(storage.thread("t-2").unwrap().is_none());
    assert_eq!(
        item_state(&storage, "q-2"),
        (QueuedStartState::Cancelled, None)
    );
    assert!(
        storage
            .record_queued_thread(&new_thread("t-x"), "q-none")
            .is_err()
    );
    assert!(storage.thread("t-x").unwrap().is_none());

    let started = storage
        .record_queued_thread(&new_thread("t-3"), "q-3")
        .unwrap();
    assert_eq!(started.state, ThreadState::Starting);
    assert!(
        storage
            .record_queued_thread(&new_thread("t-4"), "q-3")
            .is_err(),
        "an item starts once"
    );
    assert!(storage.thread("t-4").unwrap().is_none());
    storage.close().unwrap();
    let reopened = open(&path);
    assert_eq!(
        item_state(&reopened, "q-1"),
        (QueuedStartState::Queued, None)
    );
    assert_eq!(
        item_state(&reopened, "q-3"),
        (QueuedStartState::Started, some("t-3"))
    );
    reopened.close().unwrap();
}

// it: prune keeps queued items and the sessions that queued them, and deletes ended items past the cut
#[test]
fn prune_keeps_queued_items_and_their_sessions_and_deletes_ended_ones() {
    let dir = temp_dir();
    let path = db_path(&dir);
    open(&path).close().unwrap();
    raw(&path)
        .execute_batch(&format!(
            "INSERT INTO daemon_runs (id, pid, started_at, ended_at, clean, reason) VALUES
                (1, 1, '{OLD}', '{OLD}', 1, 'clean'),
                (2, 2, '{OLD}', '{OLD}', 1, 'clean'),
                (3, 3, '{NEW}', NULL, 0, NULL);
            INSERT INTO sessions (id, run_id, kind, harness, started_at, ended_at, agent) VALUES
                ('s-spec', 1, 'one-shot', 'claude', '{OLD}', '{OLD}', 'alpha'),
                ('s-done', 1, 'one-shot', 'claude', '{OLD}', '{OLD}', 'alpha');
            INSERT INTO queued_starts (id, queue, project, slug, params, created_by, state, error, created_at, updated_at) VALUES
                ('q-wait', 'night', 'p1', 'wait', '{{}}', 's-spec', 'queued', NULL, '{OLD}', '{OLD}'),
                ('q-old', 'night', 'p1', 'old', '{{}}', 's-done', 'cancelled', 'removed', '{OLD}', '{OLD}'),
                ('q-oldf', 'night', 'p1', 'oldf', '{{}}', 'owner', 'failed', 'refused', '{OLD}', '{OLD}'),
                ('q-new', 'night', 'p1', 'new', '{{}}', 'owner', 'failed', 'refused', '{OLD}', '{NEW}');"
        ))
        .unwrap();
    let storage = open(&path);
    storage.prune(BEFORE).unwrap();
    assert!(storage.session("s-spec").unwrap().is_some());
    assert!(storage.session("s-done").unwrap().is_none());
    assert!(storage.queue_item("q-wait").unwrap().is_some());
    assert!(storage.queue_item("q-old").unwrap().is_none());
    assert!(storage.queue_item("q-oldf").unwrap().is_none());
    assert!(storage.queue_item("q-new").unwrap().is_some());
    assert!(
        storage
            .queue_end("q-wait", QueuedStartState::Cancelled, "removed")
            .unwrap()
    );
    storage.prune(BEFORE).unwrap();
    assert!(
        storage.session("s-spec").unwrap().is_none(),
        "an ended item keeps no session"
    );
    storage.close().unwrap();
    assert_eq!(violations(&raw(&path)), 0);
}

// it: pruning a thread deletes its started item; pruning a parent keeps its queued item and the session that queued it
#[test]
fn pruning_a_thread_deletes_its_started_item_and_keeps_queued_items_of_its_parent() {
    let dir = temp_dir();
    let path = db_path(&dir);
    open(&path).close().unwrap();
    raw(&path)
        .execute_batch(&format!(
            "INSERT INTO daemon_runs (id, pid, started_at, ended_at, clean, reason) VALUES
                (1, 1, '{OLD}', '{OLD}', 1, 'clean'),
                (2, 2, '{OLD}', '{OLD}', 1, 'clean'),
                (3, 3, '{NEW}', NULL, 0, NULL);
            INSERT INTO threads (id, project, slug, dir, task, state, created_by, created_at, updated_at, resolution, resolved_at) VALUES
                ('coord', 'p1', 'coord', '/d', 't', 'resolved', 'owner', '{OLD}', '{OLD}', 'owner', '{OLD}'),
                ('done', 'p1', 'done', '/d', 't', 'resolved', 'owner', '{OLD}', '{OLD}', 'owner', '{OLD}'),
                ('coord2', 'p1', 'coord2', '/d', 't', 'resolved', 'owner', '{OLD}', '{OLD}', 'owner', '{OLD}'),
                ('done2', 'p1', 'done2', '/d', 't', 'resolved', 'owner', '{OLD}', '{OLD}', 'owner', '{OLD}');
            INSERT INTO sessions (id, run_id, kind, harness, started_at, ended_at, thread) VALUES
                ('s-coord', 1, 'pane', 'claude', '{OLD}', '{OLD}', 'coord'),
                ('s-coord2', 1, 'pane', 'claude', '{OLD}', '{OLD}', 'coord2');
            INSERT INTO queued_starts (id, queue, project, slug, params, created_by, parent, state, thread, created_at, updated_at) VALUES
                ('q-started', 'night', 'p1', 'done', '{{}}', 'owner', NULL, 'started', 'done', '{OLD}', '{OLD}'),
                ('q-child', 'night', 'p1', 'child', '{{}}', 's-coord', 'coord', 'queued', NULL, '{OLD}', '{OLD}'),
                ('q-started2', 'night', 'p1', 'done2', '{{}}', 'owner', NULL, 'started', 'done2', '{OLD}', '{OLD}'),
                ('q-child2', 'night', 'p1', 'child2', '{{}}', 's-coord2', 'coord2', 'queued', NULL, '{OLD}', '{OLD}');"
        ))
        .unwrap();
    let storage = open(&path);
    storage
        .set_thread_kept("coord2", Some("worktree kept"))
        .unwrap();
    storage
        .set_thread_kept("done2", Some("worktree kept"))
        .unwrap();
    assert_eq!(storage.prune(BEFORE).unwrap().threads, 2);
    assert!(storage.thread("coord").unwrap().is_none());
    assert!(storage.queue_item("q-started").unwrap().is_none());
    let child = storage.queue_item("q-child").unwrap().unwrap();
    assert_eq!(
        (child.state, child.parent.as_deref()),
        (QueuedStartState::Queued, Some("coord"))
    );
    assert!(storage.session("s-coord").unwrap().is_some());

    let (snapshots, _) = storage.thread_prune_page("", 50).unwrap();
    let allowed: std::collections::HashSet<String> =
        snapshots.iter().map(|thread| thread.id.clone()).collect();
    let commit = storage
        .prune_threads(&snapshots, &allowed, i64::MAX, false)
        .unwrap();
    assert_eq!(commit.removed, strings(&["coord2", "done2"]));
    assert!(storage.queue_item("q-started2").unwrap().is_none());
    assert_eq!(
        item_state(&storage, "q-child2"),
        (QueuedStartState::Queued, None)
    );
    assert!(storage.session("s-coord2").unwrap().is_some());
    storage.close().unwrap();
    assert_eq!(violations(&raw(&path)), 0);
}

fn deferred(id: &str, thread: &str) -> NewDeferredHandover {
    NewDeferredHandover {
        id: id.to_string(),
        thread: thread.to_string(),
        step: "Next.".to_string(),
        harness: Some(fleet::config::schema::HarnessKind::Pi),
        profile: None,
        model: Some("zai/glm-5.3".to_string()),
        effort: None,
        author_kind: "coordinator".to_string(),
        author_name: Some("lead".to_string()),
        waits_on: "pane-busy".to_string(),
    }
}

fn seed_threads(path: &Path, ids: &[&str]) {
    let rows: Vec<String> = ids
        .iter()
        .map(|id| {
            format!("('{id}', 'p1', '{id}', '/d', 't', 'working', 'owner', '{OLD}', '{OLD}')")
        })
        .collect();
    raw(path)
        .execute_batch(&format!(
            "INSERT INTO threads (id, project, slug, dir, task, state, created_by, created_at, updated_at) VALUES {}",
            rows.join(", ")
        ))
        .unwrap();
}

#[test]
fn upgrades_a_v61_database_with_an_empty_deferred_handovers_table() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let db = raw(&path);
    for sql in &MIGRATIONS[..61] {
        db.execute_batch(sql).unwrap();
    }
    db.pragma_update(None, "user_version", 61).unwrap();
    drop(db);
    let storage = open(&path);
    assert_eq!(storage.settings().unwrap().schema_version, SCHEMA_VERSION);
    assert!(storage.waiting_handovers().unwrap().is_empty());
    storage.close().unwrap();
    let db = raw(&path);
    assert_eq!(
        db.query_row::<i64, _, _>("SELECT count(*) FROM deferred_handovers", [], |r| r.get(0))
            .unwrap(),
        0
    );
    assert_eq!(violations(&db), 0);
}

#[test]
fn records_one_waiting_handover_per_thread_and_ends_it_only_from_waiting() {
    let dir = temp_dir();
    let path = db_path(&dir);
    open(&path).close().unwrap();
    seed_threads(&path, &["t1", "t2"]);
    let storage = open(&path);
    let first = storage.defer_handover(&deferred("h1", "t1")).unwrap();
    assert_eq!(first.state, DeferredHandoverState::Waiting);
    assert_eq!(
        (first.author_kind.as_str(), first.author_name.as_deref()),
        ("coordinator", Some("lead"))
    );
    assert_eq!(first.waits_on, "pane-busy");
    assert_eq!(first.error, None);
    let created = fleet::time::parse_ms(&first.created_at).unwrap();
    let expires = fleet::time::parse_ms(&first.expires_at).unwrap();
    assert_eq!(expires - created, 30 * 60 * 1000);
    let refused = storage
        .defer_handover(&deferred("h2", "t1"))
        .unwrap_err()
        .message()
        .to_string();
    assert!(
        refused.contains("thread t1 already has a handover waiting (h1)"),
        "{refused}"
    );
    let missing = storage
        .defer_handover(&deferred("hx", "nope"))
        .unwrap_err()
        .message()
        .to_string();
    assert!(missing.contains("no thread nope"), "{missing}");
    raw(&path)
        .execute("UPDATE threads SET state = 'resolved' WHERE id = 't2'", [])
        .unwrap();
    let resolved = storage
        .defer_handover(&deferred("hy", "t2"))
        .unwrap_err()
        .message()
        .to_string();
    assert!(
        resolved.contains("thread t2: the thread is resolved"),
        "{resolved}"
    );
    raw(&path)
        .execute("UPDATE threads SET state = 'working' WHERE id = 't2'", [])
        .unwrap();
    storage.defer_handover(&deferred("h3", "t2")).unwrap();
    assert_eq!(storage.waiting_handover("t1").unwrap().unwrap().id, "h1");
    assert_eq!(
        storage
            .waiting_handovers()
            .unwrap()
            .into_iter()
            .map(|item| item.id)
            .collect::<Vec<_>>(),
        strings(&["h1", "h3"])
    );
    assert!(
        storage
            .end_deferred_handover("h1", DeferredHandoverState::Expired, "input", None)
            .unwrap()
    );
    assert!(
        !storage
            .end_deferred_handover("h1", DeferredHandoverState::Applied, "input", None)
            .unwrap()
    );
    assert!(
        storage
            .end_deferred_handover("h3", DeferredHandoverState::Waiting, "input", None)
            .is_err()
    );
    let ended = storage.deferred_handover("h1").unwrap().unwrap();
    assert_eq!(
        (ended.state, ended.waits_on.as_str()),
        (DeferredHandoverState::Expired, "input")
    );
    assert!(storage.waiting_handover("t1").unwrap().is_none());
    storage.defer_handover(&deferred("h4", "t1")).unwrap();
    assert!(
        storage
            .end_deferred_handover(
                "h4",
                DeferredHandoverState::Cancelled,
                "question",
                Some("the thread was resolved")
            )
            .unwrap()
    );
    let recent = storage.ended_handovers(0).unwrap();
    assert_eq!(
        recent
            .iter()
            .map(|item| (item.id.as_str(), item.error.as_deref()))
            .collect::<Vec<_>>(),
        vec![("h4", Some("the thread was resolved")), ("h1", None)]
    );
    assert!(storage.ended_handovers(i64::MAX).unwrap().is_empty());
    storage.close().unwrap();
    assert_eq!(violations(&raw(&path)), 0);
}

#[test]
fn prunes_ended_deferred_handovers_and_those_of_a_pruned_thread() {
    let dir = temp_dir();
    let path = db_path(&dir);
    open(&path).close().unwrap();
    raw(&path)
        .execute_batch(&format!(
            "INSERT INTO threads (id, project, slug, dir, task, state, created_by, created_at, updated_at, resolution, resolved_at) VALUES
                ('gone', 'p1', 'gone', '/d', 't', 'resolved', 'owner', '{OLD}', '{OLD}', 'owner', '{OLD}');
            INSERT INTO threads (id, project, slug, dir, task, state, created_by, created_at, updated_at) VALUES
                ('live', 'p1', 'live', '/d', 't', 'working', 'owner', '{OLD}', '{OLD}');
            INSERT INTO deferred_handovers (id, thread, step, author_kind, state, waits_on, created_at, expires_at, updated_at) VALUES
                ('old-ended', 'live', 's', 'owner', 'expired', 'input', '{OLD}', '{OLD}', '{OLD}'),
                ('new-ended', 'live', 's', 'owner', 'cancelled', 'input', '{NEW}', '{NEW}', '{NEW}'),
                ('old-waiting', 'live', 's', 'owner', 'waiting', 'input', '{OLD}', '{OLD}', '{OLD}'),
                ('of-gone', 'gone', 's', 'owner', 'applied', 'input', '{OLD}', '{OLD}', '{OLD}');"
        ))
        .unwrap();
    let storage = open(&path);
    storage.prune(BEFORE).unwrap();
    assert!(storage.deferred_handover("old-ended").unwrap().is_none());
    assert!(storage.deferred_handover("of-gone").unwrap().is_none());
    assert!(storage.deferred_handover("new-ended").unwrap().is_some());
    assert!(storage.deferred_handover("old-waiting").unwrap().is_some());
    assert!(storage.thread("gone").unwrap().is_none());
    storage.close().unwrap();
    assert_eq!(violations(&raw(&path)), 0);
}

/// Coordinators `c-open`, `c-resolved`, `c-failed`, each with one worker
/// `w-*` that handed it a question `q-*`, and a top-level `lone` that asked.
fn coordinated_questions() -> (tempfile::TempDir, Storage) {
    let dir = temp_dir();
    let storage = opened_proposals(&db_path(&dir));
    for (coordinator, state) in [
        ("c-open", ThreadState::Working),
        ("c-resolved", ThreadState::Resolved),
        ("c-failed", ThreadState::Failed),
    ] {
        let worker = coordinator.replace("c-", "w-");
        let asked = coordinator.replace("c-", "q-");
        storage.record_thread(&new_thread(coordinator)).expect("c");
        storage
            .record_thread(&NewThread {
                parent: Some(coordinator.to_string()),
                ..new_thread(&worker)
            })
            .expect("w");
        storage
            .set_thread_state(&worker, ThreadState::Working, &no_fields())
            .expect("worker");
        storage
            .set_thread_state(coordinator, state, &no_fields())
            .expect("coordinator");
        let new = NewQuestion {
            from: QuestionFrom::Thread(worker),
            digest: asked.clone(),
            created_at: "2026-10-26T00:00:00.000Z".to_string(),
            ..question(&asked)
        };
        storage.ask_question(&new, true, false).expect("ask");
    }
    storage.record_thread(&new_thread("lone")).expect("lone");
    let own = NewQuestion {
        from: QuestionFrom::Thread("lone".to_string()),
        digest: "q-lone".to_string(),
        created_at: "2026-10-26T00:00:00.000Z".to_string(),
        ..question("q-lone")
    };
    storage.ask_question(&own, false, false).expect("ask");
    (dir, storage)
}

// it: gives the decider a question flagged for a coordinator once the coordinator is resolved or failed, and keeps the open coordinator's question skipped
#[test]
fn gives_the_decider_an_orphan_workers_question_but_not_an_open_coordinators() {
    let (_dir, storage) = coordinated_questions();
    assert_eq!(
        question_ids(&storage.decider_questions(10).expect("decider")),
        vec!["q-resolved", "q-failed", "q-lone"]
    );
    storage
        .set_thread_state("c-open", ThreadState::Resolved, &no_fields())
        .expect("resolve");
    assert_eq!(
        question_ids(&storage.decider_questions(10).expect("decider")),
        vec!["q-open", "q-resolved", "q-failed", "q-lone"]
    );
}

// it: lists an orphan worker's open question after the 15 minutes wait, and not an open coordinator's
#[test]
fn escalates_an_orphan_workers_waiting_question_but_not_an_open_coordinators() {
    let (_dir, storage) = coordinated_questions();
    let waiting = |storage: &Storage| {
        question_ids(
            &storage
                .waiting_questions("2026-10-25T00:00:00.000Z", "2026-10-27T00:00:00.000Z")
                .expect("waiting"),
        )
    };
    assert_eq!(waiting(&storage), vec!["q-resolved", "q-failed", "q-lone"]);
    storage
        .set_thread_state("c-open", ThreadState::Failed, &no_fields())
        .expect("fail");
    assert_eq!(
        waiting(&storage),
        vec!["q-open", "q-resolved", "q-failed", "q-lone"]
    );
}

// it: still takes the coordinator-flagged question of a worker that failed, once its coordinator is resolved or failed
#[test]
fn takes_the_question_of_a_failed_worker_whose_coordinator_is_gone() {
    let (_dir, storage) = coordinated_questions();
    for worker in ["w-open", "w-resolved", "w-failed"] {
        storage
            .set_thread_state(worker, ThreadState::Failed, &no_fields())
            .expect("fail worker");
    }
    assert_eq!(
        question_ids(&storage.decider_questions(10).expect("decider")),
        vec!["q-resolved", "q-failed", "q-lone"]
    );
    assert_eq!(
        question_ids(
            &storage
                .waiting_questions("2026-10-25T00:00:00.000Z", "2026-10-27T00:00:00.000Z")
                .expect("waiting")
        ),
        vec!["q-resolved", "q-failed", "q-lone"]
    );
}

// it: lists an orphan worker among the top-level progress threads, and not a worker of an open coordinator
#[test]
fn lists_an_orphan_worker_among_the_progress_threads() {
    let (_dir, storage) = coordinated_questions();
    let listed = |storage: &Storage| {
        thread_ids(
            &storage
                .progress_threads("2000-01-01T00:00:00.000Z")
                .expect("progress"),
        )
    };
    let ids = listed(&storage);
    assert!(ids.contains(&"w-resolved".to_string()), "{ids:?}");
    assert!(ids.contains(&"w-failed".to_string()), "{ids:?}");
    assert!(!ids.contains(&"w-open".to_string()), "{ids:?}");
    storage
        .set_thread_state("w-resolved", ThreadState::Failed, &no_fields())
        .expect("fail");
    let ids = listed(&storage);
    assert!(!ids.contains(&"w-resolved".to_string()), "{ids:?}");
    assert!(ids.contains(&"w-failed".to_string()), "{ids:?}");
    storage
        .set_thread_state("w-resolved", ThreadState::Working, &no_fields())
        .expect("working");
    let open = storage.thread("w-open").expect("read").expect("row");
    let orphan = storage.thread("w-resolved").expect("read").expect("row");
    assert!(storage.has_open_coordinator(&open).expect("open"));
    assert!(!storage.is_orphan(&open).expect("orphan"));
    assert!(!storage.has_open_coordinator(&orphan).expect("open"));
    assert!(storage.is_orphan(&orphan).expect("orphan"));
}

#[test]
fn ci_history_uses_only_shown_wakes_and_fences_observations_by_pr_and_time() {
    use fleet::storage::db::CiChecks;
    let dir = temp_dir();
    let path = db_path(&dir);
    let storage = open(&path);
    storage.record_thread(&new_thread("t1")).unwrap();
    let run = storage.begin_run(1).unwrap().0.id;
    storage
        .begin_session("s1", run, "codex", None, None, None, None)
        .unwrap();
    storage
        .observe_ci(
            "t1",
            "one/app#7",
            "abc",
            CiChecks::Failed,
            "2026-10-01T09:00:00Z",
        )
        .unwrap();
    let pending = storage
        .record_wakes(
            "t1",
            &[wake(
                "t1:checks-failed:abc",
                WakeRuleName::ChecksFailed,
                "failure",
            )],
        )
        .unwrap();
    storage
        .finish_wake("t1", &[pending[0].id], &[], "s1", ThreadState::Working)
        .unwrap();
    storage
        .observe_ci(
            "t1",
            "one/app#7",
            "abc",
            CiChecks::Running,
            "2026-10-01T09:01:00Z",
        )
        .unwrap();
    storage
        .observe_ci(
            "t1",
            "one/app#7",
            "def",
            CiChecks::Running,
            "2026-10-01T09:02:00Z",
        )
        .unwrap();
    storage
        .observe_ci(
            "t1",
            "one/app#7",
            "old",
            CiChecks::Failed,
            "2026-10-01T09:01:30Z",
        )
        .unwrap();
    storage
        .observe_ci(
            "t1",
            "two/app#7",
            "def",
            CiChecks::Failed,
            "2026-10-01T09:03:00Z",
        )
        .unwrap();
    storage
        .observe_ci(
            "t1",
            "two/app#7",
            "ghi",
            CiChecks::Failed,
            "2026-10-01T09:04:00Z",
        )
        .unwrap();
    drop(storage);
    let stored = open(&path);
    let history = stored.ci_incidents("t1").unwrap();
    assert_eq!(history.len(), 3);
    let old = &history[2];
    let timeline = old.timeline("9999");
    assert!(timeline.contains("Wake delivery unconfirmed"));
    assert!(timeline.contains("new commit def observed"));
    assert!(timeline.contains("2026-10-01T09:02:00Z CI running on def"));
    assert!(!timeline.contains("CI passed"));
    let brief = stored
        .changed_ci("2026-10-01T09:01:00Z", "2026-10-01T09:02:00Z", 100)
        .unwrap();
    assert_eq!(brief.items, std::slice::from_ref(old));
}

#[test]
fn successful_rerun_on_the_same_commit_does_not_imply_a_new_commit() {
    use fleet::storage::db::CiChecks;
    let dir = temp_dir();
    let db = open(&db_path(&dir));
    db.record_thread(&new_thread("t1")).unwrap();
    let observe =
        |head: &str, checks, at: &str| db.observe_ci("t1", "o/r#7", head, checks, at).unwrap();
    observe("a", CiChecks::Passed, "02");
    observe("old", CiChecks::Failed, "01");
    assert!(db.ci_incidents("t1").unwrap().is_empty());
    observe("b", CiChecks::Failed, "03");
    observe("b", CiChecks::Running, "04");
    observe("b", CiChecks::Passed, "05");
    observe("c", CiChecks::Passed, "06");
    let history = db.ci_incidents("t1").unwrap();
    assert_eq!(history.len(), 1);
    let line = history[0].timeline("06");
    assert!(line.contains("CI rerunning on the original commit"));
    assert!(line.contains("CI passed on the original commit"));
    assert!(!line.contains("new commit"));
    assert!(!history[0].timeline("04").contains("CI passed"));
    assert_eq!(db.changed_ci("04", "05", 1).unwrap().total, 1);
    observe("b", CiChecks::Failed, "07");
    db.mark_ci_unobserved("t1", "07.1").unwrap();
    open(&db_path(&dir))
        .observe_ci("t1", "o/r#7", "b", CiChecks::Failed, "07.2")
        .unwrap();
    assert_eq!(db.changed_ci("07", "07.2", 1).unwrap().total, 0);
    observe("b", CiChecks::Running, "08");
    observe("b", CiChecks::Failed, "09");
    observe("b", CiChecks::Failed, "10");
    assert_eq!(db.changed_ci("08", "09", 1).unwrap().total, 1);
    assert_eq!(db.changed_ci("09", "10", 1).unwrap().total, 0);
    assert_eq!(db.ci_incidents("t1").unwrap().len(), 2);
    observe("c", CiChecks::Running, "11");
    db.mark_ci_unobserved("t1", "11.1").unwrap();
    let reopened = open(&db_path(&dir));
    assert!(
        !reopened
            .ci_allows_pending("t1", "o/r#7", "c", "11")
            .unwrap()
    );
    reopened
        .observe_ci("t1", "o/r#7", "d", CiChecks::Passed, "12")
        .unwrap();
    let line = db.ci_incidents("t1").unwrap()[0].timeline("12");
    for expected in [
        "CI failed again on the original commit",
        "new commit c observed",
        "CI running on c",
        "new commit d observed",
        "CI passed on d",
    ] {
        assert!(line.contains(expected), "{line}");
    }
}

#[test]
fn v63_upgrade_keeps_the_automation_hold_without_inventing_ci_receipts() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let db = raw(&path);
    for migration in &MIGRATIONS[..63] {
        db.execute_batch(migration).unwrap();
    }
    db.execute_batch("INSERT INTO threads(id,project,slug,dir,task,state,created_by,created_at,updated_at)
        VALUES ('t','p','fix','/tmp','task','sleeping','owner','at','at');
        INSERT INTO wakes(key,thread,rule,event,created_at,started_at) VALUES ('t:checks-failed:abc','t','checks-failed','lint','at','at');
        INSERT INTO owner_events(id,kind,subject,body,created_at,acted_at) VALUES ('e','red','o/r#7','{}','at','at');
        INSERT INTO automation_runs(automation,event,subject,outcome,created_at,action)
        VALUES ('rule','e','o/r#7','verify-needed','at','start');
        PRAGMA user_version=63").unwrap();
    drop(db);
    let upgraded = open(&path);
    assert!(upgraded.automation_needs_verification("e").unwrap());
    assert!(upgraded.wake("t:checks-failed:abc").unwrap().is_some());
    assert!(upgraded.ci_incidents("t").unwrap().is_empty());
    assert_eq!(violations(&raw(&path)), 0);
}

#[test]
fn v64_upgrade_preserves_sessions_and_records_runtime_on_new_panes() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let db = raw(&path);
    for migration in &MIGRATIONS[..64] {
        db.execute_batch(migration).unwrap();
    }
    db.execute_batch(
        "INSERT INTO daemon_runs(id, pid, started_at) VALUES (1, 99, '2026-11-20T00:00:00.000Z');
         INSERT INTO sessions(id, run_id, kind, harness, agent_name, cwd, workspace_id, pane_id, pid, pid_started_at_ms, started_at)
         VALUES ('s-legacy', 1, 'pane', 'claude', 'alpha', '/w', 'w-old', 'p-old', 4242, 1700000000000.0, '2026-11-20T00:00:01.000Z');
         PRAGMA user_version = 64;",
    )
    .unwrap();
    drop(db);

    let upgraded = open(&path);
    assert_eq!(upgraded.settings().unwrap().schema_version, SCHEMA_VERSION);
    let legacy = upgraded.session("s-legacy").unwrap().expect("legacy row");
    assert_eq!(legacy.workspace_id.as_deref(), Some("w-old"));
    assert_eq!(legacy.pane_id.as_deref(), Some("p-old"));
    assert_eq!(legacy.pid, Some(4242));
    assert_eq!(legacy.runtime, None);

    upgraded
        .begin_session(
            "s-new",
            1,
            "claude",
            Some(&pane("beta", "/w", None)),
            None,
            None,
            None,
        )
        .unwrap();
    upgraded
        .set_session_pane("s-new", "w-hc", "p-hc", "hc")
        .unwrap();
    let created = upgraded.session("s-new").unwrap().expect("new row");
    assert_eq!(created.runtime.as_deref(), Some("hc"));
    assert_eq!(violations(&raw(&path)), 0);
}

#[test]
fn last_session_in_workspace_requires_matching_runtime() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let storage = open(&path);
    let (run, _) = storage.begin_run(1).unwrap();

    // 1. Older legacy row (runtime NULL) in w1
    storage
        .begin_session(
            "s-legacy",
            run.id,
            "claude",
            Some(&pane("legacy", "/w", None)),
            None,
            None,
            None,
        )
        .unwrap();
    storage
        .set_session_pane("s-legacy", "w1", "p-legacy", "herdr")
        .unwrap();
    storage
        .end_session(
            "s-legacy",
            &SessionEnd {
                outcome: SessionOutcome::Ended,
                exit_code: None,
                tokens: None,
            },
        )
        .unwrap();
    raw(&path)
        .execute(
            "UPDATE sessions SET runtime = NULL WHERE id = 's-legacy'",
            [],
        )
        .unwrap();

    // 2. Newer ended session from a foreign runtime ("hc") colliding on w1
    storage
        .begin_session(
            "s-hc",
            run.id,
            "claude",
            Some(&pane("hc-agent", "/w", None)),
            None,
            None,
            None,
        )
        .unwrap();
    storage
        .set_session_pane("s-hc", "w1", "p-hc", "hc")
        .unwrap();
    storage
        .end_session(
            "s-hc",
            &SessionEnd {
                outcome: SessionOutcome::Ended,
                exit_code: None,
                tokens: None,
            },
        )
        .unwrap();

    assert!(
        storage
            .last_session_in_workspace("w1", "herdr")
            .unwrap()
            .is_none(),
        "a legacy row without a runtime gives no workspace ownership"
    );

    // Querying for "hc" returns the newer "hc" row.
    let for_hc = storage
        .last_session_in_workspace("w1", "hc")
        .unwrap()
        .expect("hc row visible to hc");
    assert_eq!(for_hc.id, "s-hc");

    // When only a foreign runtime row exists for w2, querying the active runtime returns None.
    storage
        .begin_session(
            "s-only-hc",
            run.id,
            "claude",
            Some(&pane("hc-only", "/w", None)),
            None,
            None,
            None,
        )
        .unwrap();
    storage
        .set_session_pane("s-only-hc", "w2", "p-only-hc", "hc")
        .unwrap();
    storage
        .end_session(
            "s-only-hc",
            &SessionEnd {
                outcome: SessionOutcome::Ended,
                exit_code: None,
                tokens: None,
            },
        )
        .unwrap();
    assert!(
        storage
            .last_session_in_workspace("w2", "herdr")
            .unwrap()
            .is_none(),
        "foreign-only workspace must not match active runtime"
    );
}

#[test]
fn upgrades_a_schema_65_database_and_keeps_its_events_and_prs() {
    use fleet::storage::db::{EventChanges, NewEvent};
    let dir = temp_dir();
    let path = db_path(&dir);
    let old = raw(&path);
    for migration in &MIGRATIONS[..65] {
        old.execute_batch(migration).expect("migration");
    }
    old.pragma_update(None, "user_version", 65)
        .expect("version");
    old.execute_batch(
        "INSERT INTO owner_events (id,kind,subject,body,created_at) VALUES
            ('e-red','red','o/r#7','{}','2026-11-01T00:00:00.000Z'),
            ('e-approved','approved','o/r#8','{}','2026-11-01T00:00:00.000Z');
         INSERT INTO owner_prs (repo,number,url,title,draft,ready,red,seen) VALUES
            ('o/r',7,'https://github.com/o/r/pull/7','Fix 7',0,1,'a','[]');",
    )
    .expect("rows");
    drop(old);
    let storage = open(&path);
    assert_eq!(
        storage.event("e-red").expect("read").expect("event").kind,
        EventKind::Red
    );
    assert_eq!(
        storage
            .event("e-approved")
            .expect("read")
            .expect("event")
            .kind,
        EventKind::Approved
    );
    let prs = storage.owner_prs().expect("prs");
    assert_eq!(prs.len(), 1);
    assert_eq!(prs[0].red.as_deref(), Some("a"));
    assert_eq!(prs[0].conflict, None);
    let ids = storage
        .apply_events(
            &EventChanges {
                events: vec![NewEvent {
                    kind: EventKind::Conflict,
                    subject: "o/r#7".into(),
                    body: serde_json::json!({}),
                    thread: None,
                }],
                ..EventChanges::default()
            },
            "2026-11-23T00:00:00.000Z",
        )
        .expect("events");
    assert_eq!(
        storage.event(&ids[0]).expect("read").expect("event").kind,
        EventKind::Conflict
    );
    storage.close().expect("close");
    let db = raw(&path);
    let indexes: Vec<String> = db
        .prepare("SELECT name FROM sqlite_master WHERE type='index' AND tbl_name='owner_events' AND name NOT LIKE 'sqlite_%' ORDER BY name")
        .expect("prepare")
        .query_map([], |row| row.get(0))
        .expect("rows")
        .map(|name| name.expect("name"))
        .collect();
    assert_eq!(
        indexes,
        [
            "idx_owner_events_feedback",
            "idx_owner_events_kind_subject",
            "idx_owner_events_open_created",
            "idx_owner_events_routine",
            "idx_owner_events_subject_nocase",
            "idx_owner_events_thread",
            "idx_owner_events_tick",
            "owner_events_created",
            "owner_events_one_open",
            "owner_events_open",
            "schedule_reports"
        ]
    );
    let table: String = db
        .query_row(
            "SELECT sql FROM sqlite_master WHERE name='owner_events'",
            [],
            |row| row.get(0),
        )
        .expect("schema");
    assert!(table.contains("'conflict'"), "{table}");
}

#[test]
fn upgrades_a_schema_78_database_and_lets_a_spend_event_in() {
    use fleet::storage::db::{EventChanges, NewEvent};
    let dir = temp_dir();
    let path = db_path(&dir);
    let old = raw(&path);
    for migration in &MIGRATIONS[..78] {
        old.execute_batch(migration).expect("migration");
    }
    old.pragma_update(None, "user_version", 78)
        .expect("version");
    old.execute_batch(
        "INSERT INTO owner_events (id,kind,subject,body,created_at) VALUES
            ('e-budget','budget','t1','{}','2026-11-01T00:00:00.000Z'),
            ('e-red','red','o/r#7','{}','2026-11-01T00:00:00.000Z');",
    )
    .expect("rows");
    assert!(
        old.execute("INSERT INTO owner_events (id,kind,subject,body,created_at) VALUES ('x','spend','t1:2026-11-01','{}','2026-11-01T00:00:00.000Z')", [])
            .is_err()
    );
    drop(old);
    let storage = open(&path);
    assert_eq!(
        storage.settings().expect("settings").schema_version,
        SCHEMA_VERSION
    );
    let kept = storage.event("e-budget").expect("read").expect("event");
    assert_eq!(kept.kind, EventKind::Budget);
    assert!(storage.event("e-red").expect("read").is_some());
    let spend = |subject: &str| EventChanges {
        events: vec![NewEvent {
            kind: EventKind::Spend,
            subject: subject.into(),
            body: serde_json::json!({}),
            thread: Some("t1".into()),
        }],
        ..EventChanges::default()
    };
    let at = "2026-11-02T00:00:00.000Z";
    assert!(
        !storage
            .has_event(EventKind::Spend, "t1:2026-11-02")
            .expect("has")
    );
    assert_eq!(
        storage
            .apply_events(&spend("t1:2026-11-02"), at)
            .expect("add")
            .len(),
        1
    );
    assert!(
        storage
            .has_event(EventKind::Spend, "t1:2026-11-02")
            .expect("has")
    );
    assert!(
        storage
            .apply_events(&spend("t1:2026-11-02"), at)
            .expect("again")
            .is_empty()
    );
    storage.close().expect("close");
    let db = raw(&path);
    let index: String = db
        .query_row(
            "SELECT sql FROM sqlite_master WHERE name='owner_events_one_open'",
            [],
            |row| row.get(0),
        )
        .expect("index");
    assert!(index.contains("'budget', 'spend'"), "{index}");
    let indexes: Vec<String> = db
        .prepare("SELECT name FROM sqlite_master WHERE type='index' AND tbl_name='owner_events' AND name NOT LIKE 'sqlite_%' ORDER BY name")
        .expect("prepare")
        .query_map([], |row| row.get(0))
        .expect("rows")
        .map(|name| name.expect("name"))
        .collect();
    assert_eq!(
        indexes,
        [
            "idx_owner_events_feedback",
            "idx_owner_events_kind_subject",
            "idx_owner_events_open_created",
            "idx_owner_events_routine",
            "idx_owner_events_subject_nocase",
            "idx_owner_events_thread",
            "idx_owner_events_tick",
            "owner_events_created",
            "owner_events_one_open",
            "owner_events_open",
            "schedule_reports"
        ]
    );
}

#[test]
fn a_plan_question_is_reminded_once_across_a_restart() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let storage = open(&path);
    let asked = |id: &str| NewQuestion {
        id: id.to_string(),
        from: QuestionFrom::Agent("alpha".to_string()),
        project: None,
        chain: id.to_string(),
        digest: id.to_string(),
        session_id: None,
        text: "Approve?".to_string(),
        options: vec![],
        created_at: "2026-11-01T00:00:00.000Z".to_string(),
    };
    storage
        .ask_question(&asked("q-plan"), false, true)
        .expect("plan");
    storage
        .ask_question(&asked("q-plain"), false, false)
        .expect("plain");
    for id in ["q-plan", "q-plain"] {
        assert!(
            storage
                .escalate_question(id, "Approve?", None, "2026-11-01T00:00:00.000Z")
                .expect("escalate")
        );
    }
    let early = "2026-11-01T01:59:59.999Z";
    assert!(
        storage
            .remind_plan_questions("2026-10-31T00:00:00.000Z", early)
            .expect("early")
            .is_empty()
    );
    assert_eq!(
        storage
            .remind_plan_questions("2026-11-01T00:00:00.000Z", "2026-11-01T02:00:00.000Z")
            .expect("due"),
        ["q-plan"]
    );
    storage.close().expect("close");
    let storage = open(&path);
    assert!(
        storage
            .remind_plan_questions("2026-11-02T00:00:00.000Z", "2026-11-02T00:00:00.000Z")
            .expect("restart")
            .is_empty()
    );
    let reminded = storage
        .reminded_questions("2026-11-01T00:00:00.000Z")
        .expect("reminded");
    assert_eq!(reminded.len(), 1);
    assert_eq!(reminded[0].id, "q-plan");
}

#[test]
fn prune_keeps_a_conflict_events_tick_and_its_running_tick() {
    use fleet::storage::db::{EventChanges, NewEvent};
    let dir = temp_dir();
    let path = db_path(&dir);
    let storage = open(&path);
    let event = |kind, number| NewEvent {
        kind,
        subject: format!("o/r#{number}"),
        body: serde_json::json!({}),
        thread: None,
    };
    let ids = storage
        .apply_events(
            &EventChanges {
                events: vec![
                    event(EventKind::Conflict, 7),
                    event(EventKind::Conflict, 9),
                    event(EventKind::Ended, 7),
                    event(EventKind::Ended, 9),
                ],
                ..EventChanges::default()
            },
            "2026-10-01T00:00:00.000Z",
        )
        .expect("events");
    assert_eq!(ids.len(), 4);
    storage.close().expect("close");
    let db = raw(&path);
    db.execute_batch(
        "INSERT INTO ticks (id,agent,trigger,slot,admitted_at,outcome,ended_at)
         WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x+1 FROM n WHERE x < 12)
         SELECT 'k-'||printf('%02d',x),'acmeco-backend','events','','2026-10-01T00:00:'||printf('%02d',x)||'.000Z','ok','2026-10-01T00:01:00.000Z' FROM n;
         INSERT INTO ticks (id,agent,trigger,slot,admitted_at) VALUES ('k-run','acmeco-backend','events','','2026-10-01T00:05:00.000Z');",
    )
    .expect("ticks");
    db.execute_batch(&format!(
        "UPDATE owner_events SET tick='k-01' WHERE id='{0}';
         UPDATE owner_events SET tick='k-run', closed_at='2026-10-01T00:02:00.000Z', outcome='Thread gone' WHERE id='{1}';
         UPDATE owner_events SET tick='k-02', closed_at=NULL, outcome=NULL WHERE id='{2}';
         UPDATE owner_events SET tick='k-run' WHERE id='{3}';",
        ids[0], ids[1], ids[2], ids[3]
    ))
    .expect("links");
    drop(db);
    let storage = open(&path);
    storage.prune("2027-01-01T00:00:00.000Z").expect("prune");
    assert!(
        storage.event(&ids[0]).expect("read").is_some(),
        "open conflict event"
    );
    assert!(
        storage.event(&ids[1]).expect("read").is_some(),
        "closed conflict event whose tick still runs"
    );
    assert!(
        storage.event(&ids[2]).expect("read").is_some(),
        "open ended event"
    );
    assert!(
        storage.event(&ids[3]).expect("read").is_none(),
        "closed ended event whose tick still runs"
    );
    storage.close().expect("close");
    let db = raw(&path);
    let kept: Vec<String> = db
        .prepare("SELECT id FROM ticks WHERE id IN ('k-01','k-02','k-run') ORDER BY id")
        .expect("prepare")
        .query_map([], |row| row.get(0))
        .expect("rows")
        .map(|id| id.expect("tick"))
        .collect();
    assert_eq!(
        kept,
        ["k-01", "k-run"],
        "only the conflict event's finished tick survives"
    );
}

#[test]
fn v69_upgrade_keeps_open_sessions_on_base_and_records_the_mode_on_new_ones() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let db = raw(&path);
    for migration in &MIGRATIONS[..69] {
        db.execute_batch(migration).unwrap();
    }
    db.execute_batch(
        "INSERT INTO daemon_runs(id, pid, started_at) VALUES (1, 99, '2026-11-26T00:00:00.000Z');
         INSERT INTO sessions(id, run_id, kind, harness, agent_name, cwd, thread, started_at, profile)
         VALUES ('s-open', 1, 'pane', 'claude', 'alpha', '/w', 't1', '2026-11-26T00:00:01.000Z', 'plain');
         PRAGMA user_version = 69;",
    )
    .unwrap();
    let v69: Vec<String> = schema_sql(&db);
    drop(db);

    let upgraded = open(&path);
    assert_eq!(upgraded.settings().unwrap().schema_version, SCHEMA_VERSION);
    let legacy = upgraded.session("s-open").unwrap().expect("legacy row");
    assert_eq!(legacy.mode, None);
    assert_eq!(legacy.launch, None);
    assert_eq!(legacy.ended_at, None);
    assert_eq!(legacy.profile.as_deref(), Some("plain"));

    upgraded.set_mode(Some("perso"));
    upgraded
        .begin_session(
            "s-new",
            1,
            "pi",
            Some(&pane("beta", "/w", None)),
            None,
            None,
            None,
        )
        .unwrap();
    assert_eq!(
        upgraded
            .session("s-new")
            .unwrap()
            .expect("new row")
            .mode
            .as_deref(),
        Some("perso")
    );
    upgraded.set_mode(None);
    upgraded
        .begin_session("s-base", 1, "claude", None, None, None, None)
        .unwrap();
    assert_eq!(
        upgraded.session("s-base").unwrap().expect("base row").mode,
        None
    );
    assert_eq!(violations(&raw(&path)), 0);
    drop(upgraded);

    // The rollback path: drop the column and step the version back.
    let back = raw(&path);
    back.execute_batch("ALTER TABLE wakes DROP COLUMN head; DROP TABLE slack_review_sources; DROP TABLE slack_reviews;")
        .unwrap();
    for sql in v69.iter().filter(|sql| sql.starts_with("slack_review")) {
        back.execute_batch(sql.split_once(':').unwrap().1).unwrap();
    }
    back.execute_batch("DROP TABLE owner_events;").unwrap();
    for sql in v69.iter().filter(|sql| sql.starts_with("owner_events")) {
        back.execute_batch(sql.split_once(':').unwrap().1).unwrap();
    }
    back.execute_batch(undo_desktop!("ALTER TABLE relays DROP COLUMN go; ALTER TABLE queue_caps DROP COLUMN hold; ALTER TABLE tickets DROP COLUMN move_attempts; ALTER TABLE questions DROP COLUMN reminded_at; DROP TABLE review_followups; DROP TABLE reaction_triggers; DROP TABLE reaction_gate; DROP TABLE reviewer_slack; DROP TABLE fixed_notices; DROP TABLE followups; ALTER TABLE threads DROP COLUMN resolve_reason; ALTER TABLE threads DROP COLUMN done_evidence; ALTER TABLE threads DROP COLUMN done_when; DROP TABLE ladder; ALTER TABLE sessions DROP COLUMN launch; ALTER TABLE sessions DROP COLUMN follow_up; ALTER TABLE sessions DROP COLUMN mode; PRAGMA user_version = 69;"))
        .unwrap();
    // Every v69 object comes back as it was (open also adds its own
    // runtime indexes, which a v69 daemon recreates anyway).
    let after = schema_sql(&back);
    let lost: Vec<_> = v69.iter().filter(|sql| !after.contains(sql)).collect();
    assert!(lost.is_empty(), "{lost:#?}");
    assert!(
        after
            .iter()
            .any(|sql| sql.starts_with("sessions:") && v69.contains(sql))
    );
}

#[test]
fn a_mode_hold_reads_as_paused_without_touching_the_pause_flag() {
    let dir = temp_dir();
    let storage = open(&db_path(&dir));
    assert!(!storage.paused().unwrap());
    storage.set_mode_hold(Some("mode \"gone\" is not in fleet.toml"));
    assert!(storage.paused().unwrap());
    assert_eq!(
        storage.mode_hold().as_deref(),
        Some("mode \"gone\" is not in fleet.toml")
    );
    storage.set_mode_hold(None);
    assert!(!storage.paused().unwrap());
    storage.set_paused(true).unwrap();
    storage.set_mode_hold(Some("x"));
    storage.set_mode_hold(None);
    assert!(storage.paused().unwrap());
}

fn schema_sql(db: &Connection) -> Vec<String> {
    let mut statement = db
        .prepare("SELECT name || ':' || sql FROM sqlite_master WHERE sql IS NOT NULL ORDER BY name")
        .unwrap();
    statement
        .query_map([], |row| row.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

// it: a review follow-up opens once per Slack thread and PR, saves sweeps, reopens from scratch and prunes only once closed
#[test]
fn review_followups_open_save_close_and_prune() {
    let dir = temp_dir();
    let storage = open(&db_path(&dir));
    let review = fleet::storage::db::SlackReview {
        thread: "review-1".into(),
        channel: "C2".into(),
        root_ts: "2.0".into(),
        request_ts: "2.1".into(),
        repo: "o/r".into(),
        number: 7,
        head: "a".repeat(40),
        reviewer: "me".into(),
        own: false,
        baseline_review: 0,
        executor: fleet::storage::db::SlackReviewExecutor::Thread,
        receipt: None,
        created_at: "2026-11-02T00:00:00.000Z".into(),
        verify_started_at: None,
        result: None,
        reaction: "pending".into(),
        reacted_at: None,
    };
    storage.open_review_followup(&review, 1_000, 2_000).unwrap();
    let mut followup = storage.open_review_followups().unwrap().pop().unwrap();
    assert_eq!(
        (
            followup.thread.as_str(),
            followup.head.as_str(),
            followup.verified_head.as_str(),
            followup.verified_at,
            followup.replied_at,
            followup.last_event_at,
            followup.runs,
        ),
        (
            "review-1",
            review.head.as_str(),
            review.head.as_str(),
            1_000,
            1_000,
            2_000,
            0
        )
    );
    followup.thread = "review-2".into();
    followup.head = "b".repeat(40);
    followup.runs = 3;
    storage.save_review_followup(&followup).unwrap();
    assert_eq!(
        storage.open_review_followups().unwrap(),
        vec![followup.clone()]
    );

    storage.open_review_followup(&review, 5_000, 6_000).unwrap();
    let reopened = storage.open_review_followups().unwrap();
    assert_eq!(reopened.len(), 1, "one follow-up per Slack thread and PR");
    assert_eq!((reopened[0].id, reopened[0].runs), (followup.id, 0));
    assert_eq!(reopened[0].verified_at, 5_000);

    assert!(
        storage
            .close_review_followup("C2", "2.0", "o/r", 7, "approved")
            .unwrap()
    );
    assert!(
        !storage
            .close_review_followup("C2", "2.0", "o/r", 7, "approved")
            .unwrap()
    );
    storage.save_review_followup(&followup).unwrap();
    assert!(
        storage.open_review_followups().unwrap().is_empty(),
        "a closed follow-up stays closed"
    );

    let other = fleet::storage::db::SlackReview {
        root_ts: "3.0".into(),
        ..review.clone()
    };
    storage.open_review_followup(&other, 1_000, 2_000).unwrap();
    storage.prune("9999-01-01T00:00:00.000Z").unwrap();
    let kept = storage.open_review_followups().unwrap();
    assert_eq!(kept.len(), 1, "prune keeps open follow-ups");
    storage.open_review_followup(&review, 1_000, 2_000).unwrap();
    assert_eq!(
        storage.open_review_followups().unwrap().len(),
        2,
        "the pruned closed row no longer blocks a new one"
    );
}

fn pre_migration_backups(dir: &tempfile::TempDir) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir.path().join("backups"))
        .map(|entries| {
            entries
                .filter_map(|e| Some(e.ok()?.path()))
                .filter(|path| path.file_name().is_some_and(|name| name != ".lock"))
                .collect()
        })
        .unwrap_or_default();
    found.sort();
    found
}

// it: counts one In Progress attempt for a ticket whose move was already tried
#[test]
fn upgrades_a_schema_80_database_and_counts_the_move_already_tried() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let old = seed_at(&path, 80);
    old.execute_batch(
        "INSERT INTO tickets (id, identifier, team, team_id, project, title, url, state, seen_updated_at, move_tried_at, created_at, updated_at)
            VALUES ('t-tried', 'ENG-1', 'ENG', 'team-ENG', 'app', 'One', 'u', 'started', 'x', '2026-11-01T00:00:00.000Z', 'x', 'x');
        INSERT INTO tickets (id, identifier, team, team_id, project, title, url, state, seen_updated_at, created_at, updated_at)
            VALUES ('t-fresh', 'ENG-2', 'ENG', 'team-ENG', 'app', 'Two', 'u', 'started', 'x', 'x', 'x');",
    )
    .expect("seed tickets");
    drop(old);
    let storage = open(&path);
    assert_eq!(
        storage.settings().expect("settings").schema_version,
        SCHEMA_VERSION
    );
    let tried = storage.ticket("t-tried").expect("read").expect("ticket");
    let fresh = storage.ticket("t-fresh").expect("read").expect("ticket");
    assert_eq!(tried.move_attempts, 1);
    assert_eq!(fresh.move_attempts, 0);
}

// it: upgrades a schema 81 database and keeps its queue caps unheld
#[test]
fn upgrades_a_schema_81_database_and_leaves_its_queues_unheld() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let old = seed_at(&path, 81);
    old.execute_batch(
        "INSERT INTO queue_caps (queue, max, set_by, updated_at) VALUES ('boxes', 4, 'owner', 'x');",
    )
    .expect("seed cap");
    drop(old);
    let storage = open(&path);
    assert_eq!(
        storage.settings().expect("settings").schema_version,
        SCHEMA_VERSION
    );
    assert_eq!(storage.queue_cap("boxes").expect("cap"), 4);
    assert!(!storage.queue_hold("boxes").expect("hold"));
    storage
        .set_queue_hold("boxes", true, "owner")
        .expect("hold on");
    assert!(storage.queue_hold("boxes").expect("hold"));
    assert_eq!(storage.queue_cap("boxes").expect("cap"), 4);
}

fn seed_at(path: &Path, version: usize) -> Connection {
    let db = raw(path);
    for migration in &MIGRATIONS[..version] {
        db.execute_batch(migration).expect("migration");
    }
    db.execute_batch(&format!(
        "INSERT INTO daemon_runs (pid, started_at) VALUES (4242, '2026-10-23T00:00:00.000Z');
        PRAGMA user_version = {version};"
    ))
    .expect("seed");
    db
}

// it: backs up an existing database before upgrading it and keeps none for a fresh or current one
#[test]
fn backs_up_before_an_upgrade_and_skips_fresh_and_current_databases() {
    let dir = temp_dir();
    let path = db_path(&dir);
    migrate(&path).close().expect("close");
    open(&path).close().expect("reopen");
    assert!(pre_migration_backups(&dir).is_empty());
    drop(seed_at(&dir.path().join("old.sqlite"), 70));
    Storage::open(dir.path().join("old.sqlite"))
        .expect("upgrade")
        .close()
        .expect("close");
    let backups = pre_migration_backups(&dir);
    assert_eq!(backups.len(), 1);
    assert!(
        backups[0]
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .ends_with("-v70")
    );
    let copy = raw(&backups[0]);
    assert_eq!(user_version(&copy), 70);
}

// it: leaves a restorable backup when a migration fails, and the failed database untouched
#[test]
fn a_failed_migration_leaves_a_restorable_backup() {
    let dir = temp_dir();
    let path = db_path(&dir);
    // Migration 93 adds several desktop_turns columns: fail on its last one after
    // it has already added the others.
    let before: i64 = 92;
    let db = seed_at(&path, before as usize);
    db.execute_batch("ALTER TABLE desktop_turns ADD COLUMN profile_epoch TEXT")
        .expect("conflict");
    drop(db);
    // A restart loop after the failure must not push the first copy out.
    for _ in 0..3 {
        let message = err_text(Storage::open(&path));
        assert!(message.contains("profile_epoch"), "{message}");
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let failed = raw(&path);
    assert_eq!(user_version(&failed), before);
    assert!(
        failed
            .prepare("SELECT profile_id FROM desktop_turns")
            .is_err(),
        "partial migration must roll back"
    );
    drop(failed);
    let backups = pre_migration_backups(&dir);
    assert_eq!(backups.len(), 1, "{backups:?}");
    let backup = raw(&backups[0]);
    let check: String = backup
        .query_row("PRAGMA integrity_check", [], |row| row.get(0))
        .expect("check");
    assert_eq!(check, "ok");
    assert_eq!(user_version(&backup), before);
    let pid: i64 = backup
        .query_row("SELECT pid FROM daemon_runs", [], |row| row.get(0))
        .expect("row");
    assert_eq!(pid, 4242);
    // Restore beside the failed file: it opens as the old database and upgrades
    // once the injected conflict is gone.
    drop(backup);
    let restored = dir.path().join("restored").join("fleet.sqlite");
    std::fs::create_dir_all(restored.parent().unwrap()).expect("dir");
    std::fs::copy(&backups[0], &restored).expect("restore");
    let fixed = raw(&restored);
    fixed
        .execute_batch("ALTER TABLE desktop_turns DROP COLUMN profile_epoch")
        .expect("drop conflict");
    drop(fixed);
    let upgraded = open(&restored);
    assert_eq!(
        upgraded.settings().expect("settings").schema_version,
        SCHEMA_VERSION
    );
}

// it: the backup holds committed rows that only the WAL has, not just the main file
#[test]
fn the_backup_contains_committed_wal_rows() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let db = seed_at(&path, 70);
    db.execute_batch(
        "PRAGMA journal_mode = WAL; PRAGMA wal_autocheckpoint = 0;
        INSERT INTO daemon_runs (pid, started_at) VALUES (777, '2026-10-23T00:00:01.000Z');",
    )
    .expect("wal row");
    open(&path).close().expect("upgrade");
    let backups = pre_migration_backups(&dir);
    assert_eq!(backups.len(), 1);
    let pid: i64 = raw(&backups[0])
        .query_row("SELECT pid FROM daemon_runs WHERE pid = 777", [], |row| {
            row.get(0)
        })
        .expect("wal-only row in backup");
    assert_eq!(pid, 777);
    drop(db);
}

// it: keeps only the newest pre-migration backups, one per source version
#[test]
fn prunes_pre_migration_backups_to_a_bounded_number() {
    let dir = temp_dir();
    let path = db_path(&dir);
    for version in 60..68 {
        drop(seed_at(&path, version));
        open(&path).close().expect("upgrade");
        for file in ["fleet.sqlite", "fleet.sqlite-wal", "fleet.sqlite-shm"] {
            let _ = std::fs::remove_file(dir.path().join(file));
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let names: Vec<String> = pre_migration_backups(&dir)
        .iter()
        .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names.len(), 5, "{names:?}");
    assert!(
        names[0].ends_with("-v63") && names[4].ends_with("-v67"),
        "{names:?}"
    );
}

// it: ignores unrelated and non-ASCII names in the backups directory and keeps the new copy
#[test]
fn backup_retention_ignores_foreign_names_and_never_evicts_the_new_copy() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let backups = dir.path().join("backups");
    std::fs::create_dir_all(&backups).expect("dir");
    for (index, name) in [
        "fleet.sqlite.pre-123456789012集-v77".to_string(),
        "fleet.sqlite.pre-notes".to_string(),
        "manual-copy.sqlite".to_string(),
    ]
    .into_iter()
    .enumerate()
    {
        std::fs::write(backups.join(name), [index as u8]).expect("foreign file");
    }
    // Five newer-stamped copies of other versions, as after a clock set back.
    for version in 50..55 {
        std::fs::write(
            backups.join(format!("fleet.sqlite.pre-9999999999999-v{version}")),
            b"x",
        )
        .expect("future copy");
    }
    drop(seed_at(&path, 70));
    open(&path).close().expect("upgrade");
    let names: Vec<String> = pre_migration_backups(&dir)
        .iter()
        .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert!(names.iter().any(|name| name.ends_with("-v70")), "{names:?}");
    assert!(names.iter().any(|name| name.contains('集')), "{names:?}");
    assert!(
        names.iter().any(|name| name == "manual-copy.sqlite"),
        "{names:?}"
    );
    assert_eq!(
        names.iter().filter(|name| name.contains("-v5")).count(),
        4,
        "{names:?}"
    );
}

#[test]
fn desktop_migration_preserves_existing_data_and_keeps_quiet_opt_in() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let old = seed_at(&path, 82);
    old.execute_batch(
        "INSERT INTO queue_caps (queue,max,set_by,updated_at,hold) VALUES ('q',4,'owner','x',1)",
    )
    .unwrap();
    drop(old);
    let storage = open(&path);
    assert!(storage.queue_hold("q").unwrap());
    assert!(!storage.desktop_quiet().unwrap());
    storage.set_desktop_quiet(true).unwrap();
    storage.close().unwrap();
    assert!(open(&path).desktop_quiet().unwrap());
}

#[test]
fn decisions_keep_v83_questions_watches_and_turn_receipts() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let old = seed_at(&path, 83);
    old.execute_batch("
        INSERT INTO threads (id, project,slug,dir,task,state,created_by,created_at,updated_at)
        VALUES ('t','p','api','/test','work','blocked','owner','x','x');
        INSERT INTO questions(id,from_thread,chain,digest,text,options,status,created_at,escalated_at)
        VALUES ('q','t','t','d','which?','[]','open','x','x');
        INSERT INTO desktop_turns(operation,conversation,previous,message,recipient,sent,state)
        VALUES ('op','global',0,'hello','chief',1,'answered');
        INSERT INTO desktop_watches(conversation,thread,label,checked,success,state)
        VALUES ('global','t','API',1,1,'active');
    ").unwrap();
    drop(old);
    let db = open(&path);
    assert_eq!(db.open_thread_question("t").unwrap().as_deref(), Some("q"));
    db.close().unwrap();
    let c = raw(&path);
    assert_eq!(user_version(&c), SCHEMA_VERSION);
    assert_eq!(c.query_row("SELECT operation FROM desktop_turns JOIN desktop_watches USING(conversation) WHERE thread='t'",[],|r|r.get::<_,String>(0)).unwrap(),"op");
}

#[test]
fn missions_upgrade_preserves_decision_receipts_and_reopens() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let db = raw(&path);
    for migration in &MIGRATIONS[..84] {
        db.execute_batch(migration).unwrap();
    }
    db.execute_batch(
        "INSERT INTO decision_receipts VALUES ('op','digest','q1','[]','now');
        PRAGMA user_version=84;",
    )
    .unwrap();
    drop(db);
    open(&path).close().unwrap();
    let db = raw(&path);
    assert_eq!(user_version(&db), SCHEMA_VERSION);
    db.execute_batch(
        "INSERT INTO desktop_missions VALUES ('uuid','ENG-1','{}','now');
        INSERT INTO mission_operations VALUES ('create','hash','uuid','create','unknown','now');",
    )
    .unwrap();
    drop(db);
    open(&path).close().unwrap();
    let db = raw(&path);
    for sql in [
        "SELECT count(*) FROM decision_receipts WHERE operation='op'",
        "SELECT count(*) FROM mission_operations WHERE operation='create' AND outcome='unknown'",
    ] {
        assert_eq!(db.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap(), 1);
    }
}

#[test]
fn proofs_upgrade_keeps_mission_links_and_pending_publications() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let db = seed_at(&path, 85);
    db.execute_batch(
        "INSERT INTO desktop_missions VALUES ('m','ENG-1','{}','then');
        INSERT INTO mission_prs VALUES ('m','t','https://github.com/a/b/pull/5',5,'open');",
    )
    .unwrap();
    drop(db);
    open(&path).close().unwrap();
    let db = raw(&path);
    assert_eq!(user_version(&db), SCHEMA_VERSION);
    db.execute_batch(
        "INSERT INTO proof_operations VALUES
        ('owner','publish1','digest','m','a/b',5,'sha','publish','now',NULL,'block','unknown');",
    )
    .unwrap();
    drop(db);
    open(&path).close().unwrap();
    let db = raw(&path);
    assert_eq!(
        db.query_row(
            "SELECT p.expected FROM proof_operations p JOIN mission_prs m
        ON p.issue=m.issue AND p.number=m.number WHERE p.outcome='unknown'",
            [],
            |r| r.get::<_, String>(0)
        )
        .unwrap(),
        "block"
    );
    assert!(
        db.execute(
            "INSERT INTO proof_operations SELECT actor,'publish2',digest,issue,
        repo,number,head,action,recorded,subject,expected,outcome FROM proof_operations",
            []
        )
        .is_err()
    );
}

#[test]
fn upgrading_populated_v87_keeps_receipts_without_activating_review_work() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let db = seed_at(&path, 87);
    db.execute_batch(
        "INSERT INTO review_requests(repo,number,operation,preview,proposal,state,confirmed,dispatched,channel,ts,revoked)
         VALUES ('a/b',5,'prior','first','{}','delivered',1,2,'C1','2.000001',NULL),
                ('a/b',6,'stopped','second','{}','delivered',1,2,'C1','2.000002',3),
                ('a/b',7,'lost','third','{}','unknown',1,2,'C1',NULL,NULL);
         INSERT INTO review_writes SELECT operation,preview,operation FROM review_requests;
         INSERT INTO threads (id,project,slug,dir,task,state,created_by,created_at,updated_at)
           VALUES ('live','api','read','/tmp','read','blocked','owner','today','today');
         INSERT INTO questions (id,from_thread,project,chain,digest,text,options,status,created_at)
           VALUES ('hold','live','api','live','choice','Keep exports?','[]','open','today');"
    ).unwrap();
    drop(db);
    for _ in 0..2 {
        open(&path).close().unwrap();
        let db = raw(&path);
        assert_eq!(user_version(&db), SCHEMA_VERSION);
        let count = |sql: &str| db.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap();
        assert_eq!(count("SELECT count(*) FROM review_requests r JOIN review_writes w ON w.request=r.operation
             WHERE (r.operation='prior' AND r.revoked IS NULL AND r.ts='2.000001')
             OR (r.operation='stopped' AND r.revoked=3)
             OR (r.operation='lost' AND r.state='unknown')"),3);
        assert_eq!(
            count(
                "SELECT count(*) FROM questions q JOIN threads t ON q.from_thread=t.id
            WHERE q.id='hold' AND q.status='open' AND t.state='blocked'"
            ),
            1
        );
        for name in ["review_tracking", "review_batches", "review_actions"] {
            assert_eq!(count(&format!("SELECT count(*) FROM {name}")), 0);
        }
    }
    let copies = pre_migration_backups(&dir);
    assert_eq!(copies.len(), 1);
    let restored_dir = temp_dir();
    let restored = db_path(&restored_dir);
    std::fs::copy(&copies[0], &restored).unwrap();
    let copy = raw(&restored);
    assert_eq!(user_version(&copy), 87);
    assert_eq!(
        copy.query_row("PRAGMA integrity_check", [], |r| r.get::<_, String>(0))
            .unwrap(),
        "ok"
    );
    drop(copy);
    let upgraded = open(&restored);
    assert_eq!(
        upgraded.question("hold").unwrap().unwrap().status,
        fleet::storage::db::QuestionStatus::Open
    );
    assert_eq!(
        raw(&restored)
            .query_row(
                "SELECT count(*) FROM review_requests WHERE state='delivered' OR state='unknown'",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
        3
    );
}

#[test]
fn work_results_keep_first_observation_across_rereads_and_restart() {
    use fleet::storage::db::CiChecks;
    let dir = temp_dir();
    let path = db_path(&dir);
    let db = open(&path);
    db.record_thread(&new_thread("t1")).unwrap();
    let head = "a".repeat(40);
    let observe = |status, at, names: &[String]| {
        db.observe_ci_results(
            "t1",
            "one/app#7",
            &head,
            status,
            at,
            &fleet::storage::db::CiResults {
                terminal: false,
                checks: names.iter().map(|n| (n.clone(), None)).collect(),
            },
        )
        .unwrap();
    };
    let tests = ["Tests".to_owned()];
    let first = "2026-10-01T09:00:00Z";
    let later = "2026-10-01T09:02:00Z";
    observe(CiChecks::Passed, first, &[]);
    observe(CiChecks::Running, first, &tests);
    observe(CiChecks::Failed, later, &tests);
    observe(CiChecks::Passed, first, &["Stale".into()]);
    observe(CiChecks::Passed, "2026-10-01T09:03:00Z", &tests);
    db.set_thread_note("t1", Some(("still active", later)))
        .unwrap();
    drop(db);
    let db = open(&path);
    db.observe_ci_results(
        "t1",
        "one/app#7",
        &head,
        CiChecks::Passed,
        "2026-10-01T09:04:00Z",
        &fleet::storage::db::CiResults {
            terminal: false,
            checks: vec![(tests[0].clone(), None)],
        },
    )
    .unwrap();
    let raw = Connection::open(path).unwrap();
    let values: (i64, String, i64) = raw
        .query_row(
            "SELECT count(*),label,observed FROM work_results WHERE thread='t1'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!(
        values,
        (1, "Tests".into(), fleet::time::parse_ms(first).unwrap())
    );
}

#[test]
fn activity_upgrade_preserves_v88_in_flight_work_without_inventing_results() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let old = seed_at(&path, 88);
    old.execute_batch(
        "INSERT INTO desktop_missions VALUES ('m','ENG-1','{}','then');
         INSERT INTO mission_plans VALUES ('m',3,'{}');
         INSERT INTO mission_prs VALUES ('m','t','https://github.com/a/b/pull/5',5,'open');
         INSERT INTO mission_operations VALUES ('create','hash','m','create','unknown','now');
         INSERT INTO decision_receipts VALUES ('answer','digest','q1','[]','now');
         INSERT INTO desktop_turns(operation,conversation,previous,message,recipient,sent,state)
            VALUES ('op','global',0,'hello','chief',1,'answered');",
    )
    .unwrap();
    drop(old);
    for _ in 0..2 {
        open(&path).close().unwrap();
        let db = raw(&path);
        assert_eq!(user_version(&db), SCHEMA_VERSION);
        assert_eq!(
            db.query_row("SELECT count(*) FROM work_results", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            0
        );
        let backups = pre_migration_backups(&dir);
        assert_eq!(backups.len(), 1);
        let backup = raw(&backups[0]);
        assert_eq!(user_version(&backup), 88);
        for conn in [&db, &backup] {
            for sql in [
                "SELECT count(*) FROM desktop_missions JOIN mission_plans USING(issue)
                 JOIN mission_prs USING(issue) JOIN mission_operations USING(issue)
                 WHERE identifier='ENG-1' AND revision=3 AND number=5 AND outcome='unknown'",
                "SELECT count(*) FROM decision_receipts WHERE operation='answer'",
                "SELECT count(*) FROM desktop_turns WHERE operation='op' AND message='hello'",
            ] {
                assert_eq!(conn.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap(), 1);
            }
        }
    }
}

#[test]
fn advice_upgrade_preserves_activity_and_recovers_without_coordination() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let old = seed_at(&path, 89);
    old.execute_batch("INSERT INTO threads (id,project,slug,dir,task,state,created_by,created_at,updated_at) VALUES ('t','api','t','/tmp','read','working','owner','2026','2026');
        INSERT INTO work_results VALUES ('t','check','tests','rev','Tests',1,1);
        INSERT INTO desktop_turns(operation,conversation,previous,message,recipient,sent,state)
        VALUES ('op','global',0,'hello','chief-of-staff',1,'pending');").unwrap();
    drop(old);
    for _ in 0..2 {
        open(&path).close().unwrap();
        let db = raw(&path);
        let count = |table: &str| {
            db.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| {
                r.get::<_, i64>(0)
            })
            .unwrap()
        };
        assert_eq!(count("work_results"), 1);
        assert_eq!(count("desktop_turns"), 1);
        assert_eq!(count("desktop_advice"), 0);
        assert_eq!(count("asks"), 0);
    }
    assert_eq!(user_version(&raw(&pre_migration_backups(&dir)[0])), 89);
}

#[test]
fn private_agent_history_starts_empty_and_preserves_existing_advice() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let old = seed_at(&path, 90);
    old.execute_batch(
        "INSERT INTO desktop_turns(operation,conversation,previous,message,recipient,sent,state)
        VALUES ('op','global',0,'hello','chief-of-staff',1,'answered');
        INSERT INTO desktop_advice(operation,mission,root,evidence) VALUES ('op','m','t','{}');",
    )
    .unwrap();
    drop(old);
    for _ in 0..2 {
        open(&path).close().unwrap();
        let db = raw(&path);
        assert_eq!(
            db.query_row("SELECT count(*) FROM desktop_agent_messages", [], |row| row
                .get::<_, i64>(0))
                .unwrap(),
            0
        );
        assert_eq!(
            db.query_row("SELECT count(*) FROM desktop_advice", [], |row| row
                .get::<_, i64>(0))
                .unwrap(),
            1
        );
    }
    assert_eq!(user_version(&raw(&pre_migration_backups(&dir)[0])), 90);
}

#[test]
fn record_ask_range_predicate_isolates_colon_prefix_and_preserves_full_sync_and_indexes() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let storage = open(&path);
    assert_eq!(storage.settings().expect("settings").synchronous, 2);
    let (run, _) = storage.begin_run(1).expect("run");
    storage
        .begin_session("s1", run.id, "claude", None, Some("alpha"), None, None)
        .expect("session");
    let make = |id: &str, at: &str, deadline: &str| NewAsk {
        id: id.to_string(),
        from: "alpha".to_string(),
        to: "beta".to_string(),
        chain: "c1".to_string(),
        stack: vec!["alpha".to_string()],
        request: "ping".to_string(),
        session_id: "s1".to_string(),
        created_at: at.to_string(),
        deadline_at: deadline.to_string(),
    };
    // Insert unrelated ids near the ':' / ';' ASCII boundary (`0x3A` / `0x3B`).
    let (semi, created) = storage
        .record_ask(&make(
            "ask;1",
            "2026-11-01T00:00:00.000Z",
            "2026-11-01T01:00:00.000Z",
        ))
        .expect("semi");
    assert!(created && semi.id == "ask;1");
    let (base, created) = storage
        .record_ask(&make(
            "ask",
            "2026-11-01T00:00:01.000Z",
            "2026-11-01T00:05:00.000Z",
        ))
        .expect("base");
    assert!(created && base.id == "ask");
    // After base's deadline, recording "ask" again increments to "ask:2" without colliding with "ask;1".
    let (second, created) = storage
        .record_ask(&make(
            "ask",
            "2026-11-01T00:10:00.000Z",
            "2026-11-01T00:20:00.000Z",
        ))
        .expect("second");
    assert!(created && second.id == "ask:2");
    let (third, created) = storage
        .record_ask(&make(
            "ask",
            "2026-11-01T00:25:00.000Z",
            "2026-11-01T00:35:00.000Z",
        ))
        .expect("third");
    assert!(created && third.id == "ask:3");
    storage.close().expect("close");

    let db = raw(&path);
    let mut stmt = db
        .prepare("SELECT name FROM sqlite_master WHERE type='index'")
        .expect("stmt");
    let names: Vec<String> = stmt
        .query_map([], |row| row.get(0))
        .expect("query")
        .map(|row| row.expect("name"))
        .collect();
    for expected in [
        "idx_tickets_thread",
        "idx_sessions_open",
        "idx_threads_parent",
        "idx_asks_session",
        "idx_wakes_session",
        "idx_watchdog_reports_thread",
    ] {
        assert!(
            names.iter().any(|n| n == expected),
            "missing index {expected}"
        );
    }
}

#[test]
fn board_history_and_retention_seek_by_their_read_keys() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let storage = open(&path);
    assert_eq!(storage.settings().unwrap().synchronous, 2);
    let db = raw(&path);
    for (sql, expected) in [
        (
            "SELECT * FROM reviews WHERE (seen_at,id)<('today','key') ORDER BY seen_at DESC,id DESC LIMIT 50",
            "idx_reviews_seen",
        ),
        (
            "SELECT * FROM slack_reviews WHERE own=0 AND (created_at,thread)<('today','key') ORDER BY created_at DESC,thread DESC LIMIT 50",
            "idx_slack_history",
        ),
        (
            "SELECT * FROM work_results WHERE thread='t' AND observed<=123 ORDER BY coalesce(completed,observed) DESC,rowid DESC LIMIT 1",
            "work_latest",
        ),
        (
            "SELECT * FROM questions WHERE status='answered' AND answered_at>'today' AND answered_by IS NOT NULL AND answered_by!='owner'",
            "idx_questions_decided",
        ),
        (
            "SELECT * FROM questions WHERE from_thread='t' AND status='open' AND chain NOT LIKE 'breaker:%' AND chain NOT LIKE 'relay:%' ORDER BY (escalated_at IS NOT NULL) DESC,coordinator DESC,created_at,rowid LIMIT 1",
            "idx_questions_board",
        ),
        (
            "SELECT * FROM owner_events WHERE kind='report' AND subject='x'",
            "idx_owner_events_kind_subject",
        ),
        (
            "SELECT rowid FROM owner_events WHERE (thread='t' OR kind='ended' AND subject='o/r#7') AND json_extract(body,'$.number')=7 ORDER BY created_at DESC,rowid DESC LIMIT 1",
            "idx_owner_events_thread (thread=?) INDEX 2 SEARCH owner_events USING INDEX idx_owner_events_kind_subject (kind=? AND subject=?)",
        ),
        (
            "SELECT * FROM source_events ORDER BY created_at DESC,id DESC LIMIT 50",
            "idx_source_recent",
        ),
        (
            "DELETE FROM health_buckets WHERE hour<=7200000-3600000",
            "hour<?",
        ),
    ] {
        let plan = db
            .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
            .unwrap()
            .query_map([], |r| r.get::<_, String>(3))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
            .join(" ");
        assert!(plan.contains(expected), "{sql} used {plan}");
    }
}

#[test]
fn desktop_escalation_waits_for_a_concurrent_board_writer_before_reading() {
    let (dir, db) = opened_asks();
    let (q, _) = db.record_question(&question("q")).unwrap();
    let board = raw(&db_path(&dir));
    board.execute_batch("BEGIN IMMEDIATE").unwrap();
    let release = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(120));
        board.execute_batch("COMMIT").unwrap();
    });
    let result =
        db.escalate_question_for_decider("q", q.opened, "Ask owner", "2026-10-16T00:01:00Z");
    release.join().unwrap();
    assert!(result.unwrap());
    assert!(
        !db.escalate_question_for_decider("q", q.opened, "Other", "2026-10-16T00:02:00Z")
            .unwrap()
    );
    assert_eq!(
        db.question("q").unwrap().unwrap().escalation.as_deref(),
        Some("Ask owner")
    );
}

#[test]
fn failed_group_waits_for_a_concurrent_board_writer_before_reading() {
    let (dir, db) = opened_asks();
    record(&db, "t1");
    db.set_thread_state("t1", ThreadState::Failed, &no_fields())
        .unwrap();
    let members = vec![("t1".to_owned(), thread_of(&db, "t1").updated_at)];
    let board = raw(&db_path(&dir));
    board.execute_batch("BEGIN IMMEDIATE").unwrap();
    let release = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(120));
        board.execute_batch("COMMIT").unwrap();
    });
    let escalate = || {
        db.escalate_failed_group_atomic(&members, "p:bad", "gen", "2026-10-16T00:01:00Z", |_| {
            (question("q"), "Ask owner".to_owned())
        })
    };
    let result = escalate();
    release.join().unwrap();
    assert_eq!(result.unwrap().unwrap().1, 1);
    assert!(escalate().unwrap().is_none());
    assert_eq!(db.escalated_questions().unwrap().len(), 1);
}

// it: (no TS counterpart) a ticket request settles once, its reply line expires with it, and prune drops settled rows
#[test]
fn slack_tickets_settle_once_and_expire_with_their_send_line() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let storage = open(&path);
    storage
        .insert_slack_ticket("t-1", "C1", "1.0", "2026-12-19T10:00:00.000Z")
        .unwrap();
    storage
        .insert_slack_ticket("t-1", "C2", "2.0", "2026-12-19T11:00:00.000Z")
        .unwrap();
    storage
        .insert_slack_ticket("t-2", "C1", "3.0", "2026-12-19T12:00:00.000Z")
        .unwrap();
    let first = storage.slack_ticket("t-1").unwrap().unwrap();
    assert_eq!(
        (first.channel.as_str(), first.root_ts.as_str()),
        ("C1", "1.0")
    );
    assert_eq!(first.state, "pending");
    assert_eq!(first.attempted_at, None);
    storage
        .attempt_slack_ticket("t-1", "2026-12-19T10:05:00.000Z")
        .unwrap();
    storage
        .attempt_slack_ticket("t-1", "2026-12-19T10:06:00.000Z")
        .unwrap();
    assert_eq!(
        storage
            .slack_ticket("t-1")
            .unwrap()
            .unwrap()
            .attempted_at
            .as_deref(),
        Some("2026-12-19T10:05:00.000Z")
    );
    assert!(
        storage
            .settle_slack_ticket("t-1", "done", "2026-12-19T10:07:00.000Z")
            .unwrap()
    );
    assert!(
        !storage
            .settle_slack_ticket("t-1", "unavailable", "2026-12-19T10:08:00.000Z")
            .unwrap()
    );
    assert_eq!(storage.slack_ticket("t-1").unwrap().unwrap().state, "done");
    storage
        .begin_slack_sending(SlackKind::Notice, "3.0/ticket:t-2", "", "C1", "then")
        .unwrap();
    storage
        .begin_slack_sending(SlackKind::Notice, "3.0/fixed:other", "", "C1", "then")
        .unwrap();
    assert_eq!(
        storage
            .expire_slack_tickets("2026-12-19T12:00:00.000Z", "2026-12-20T13:00:00.000Z")
            .unwrap(),
        0
    );
    assert_eq!(
        storage
            .pending_slack_tickets()
            .unwrap()
            .iter()
            .map(|t| t.thread.as_str())
            .collect::<Vec<_>>(),
        ["t-2"]
    );
    assert_eq!(
        storage
            .expire_slack_tickets("2026-12-19T12:00:00.001Z", "2026-12-20T13:00:00.000Z")
            .unwrap(),
        1
    );
    assert_eq!(
        storage.slack_ticket("t-2").unwrap().unwrap().state,
        "unavailable"
    );
    assert!(
        storage
            .slack_sending(SlackKind::Notice, "3.0/ticket:t-2", "")
            .unwrap()
            .is_none()
    );
    assert!(
        storage
            .slack_sending(SlackKind::Notice, "3.0/fixed:other", "")
            .unwrap()
            .is_some()
    );
    storage.prune("2026-12-20T00:00:00.000Z").unwrap();
    assert!(storage.slack_ticket("t-1").unwrap().is_none());
    assert!(storage.slack_ticket("t-2").unwrap().is_some());
    storage.close().unwrap();
}

// it: (no TS counterpart) a Slack origin is recorded once and pruned only once old and its thread is gone or resolved
#[test]
fn slack_origins_record_once_and_prune_with_their_thread() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let storage = open(&path);
    seed_threads(&path, &["t-live"]);
    storage
        .insert_slack_origin("t-live", "2026-12-19T10:00:00.000Z")
        .unwrap();
    storage
        .insert_slack_origin("t-1", "2026-12-19T10:00:00.000Z")
        .unwrap();
    storage
        .insert_slack_origin("t-1", "2026-12-21T10:00:00.000Z")
        .unwrap();
    storage
        .insert_slack_origin("t-2", "2026-12-21T10:00:00.000Z")
        .unwrap();
    assert!(storage.is_slack_origin("t-1").unwrap());
    assert!(!storage.is_slack_origin("t-3").unwrap());
    storage.prune("2026-12-20T00:00:00.000Z").unwrap();
    assert!(!storage.is_slack_origin("t-1").unwrap());
    assert!(storage.is_slack_origin("t-2").unwrap());
    assert!(storage.is_slack_origin("t-live").unwrap());
    storage.close().unwrap();
}

// it: (no TS counterpart) a Slack-started discussion records its origin in its admission
#[test]
fn a_slack_origin_is_admitted_atomically_with_its_discussion() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let storage = open(&path);
    let mut thread = new_thread("origin-1");
    thread.kind = Some(fleet::storage::db::ThreadKind::Discussion);
    let origin = fleet::storage::db::SlackStart::Origin;
    storage
        .record_thread_with_slack(&thread, Some(&origin))
        .unwrap();
    assert!(storage.is_slack_origin("origin-1").unwrap());
    thread.id = "origin-2".into();
    thread.slug = "origin-2".into();
    storage
        .insert_slack_origin("origin-2", "2026-12-19T10:00:00.000Z")
        .unwrap();
    assert!(
        storage
            .record_thread_with_slack(&thread, Some(&origin))
            .is_err(),
        "an origin that cannot be written rejects the whole admission"
    );
    assert!(storage.thread("origin-2").unwrap().is_none());
    thread.id = "origin-3".into();
    thread.slug = "origin-3".into();
    storage.record_thread_with_slack(&thread, None).unwrap();
    assert!(!storage.is_slack_origin("origin-3").unwrap());
    storage.close().unwrap();
}

// it: (no TS counterpart) a v95 database gains the Slack origin table on upgrade
#[test]
fn upgrade_from_v95_adds_slack_origins() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let db = seed_at(&path, 95);
    db.execute(
        "INSERT INTO slack_tickets (thread, channel, root_ts, created_at) VALUES ('t-ticket', 'C1', '1.0', '2026-12-18T10:00:00.000Z')",
        [],
    )
    .unwrap();
    drop(db);
    let storage = open(&path);
    // A ticket discussion started before the upgrade keeps its questions in the DM.
    assert!(storage.is_slack_origin("t-ticket").unwrap());
    storage
        .insert_slack_origin("t-1", "2026-12-19T10:00:00.000Z")
        .unwrap();
    assert!(storage.is_slack_origin("t-1").unwrap());
    storage.close().unwrap();
    assert_eq!(user_version(&raw(&path)), SCHEMA_VERSION);
}

// it: (no TS counterpart) a v94 database gains the ticket request table on upgrade
#[test]
fn upgrade_from_v94_adds_slack_tickets() {
    let dir = temp_dir();
    let path = db_path(&dir);
    drop(seed_at(&path, 94));
    let storage = open(&path);
    storage
        .insert_slack_ticket("t-1", "C1", "1.0", "2026-12-19T10:00:00.000Z")
        .unwrap();
    assert_eq!(storage.pending_slack_tickets().unwrap().len(), 1);
    storage.close().unwrap();
    assert_eq!(user_version(&raw(&path)), SCHEMA_VERSION);
}

#[test]
fn upgrades_a_schema_96_database_with_fix_grants_that_replace_reopen_and_prune() {
    let dir = temp_dir();
    let path = db_path(&dir);
    drop(seed_at(&path, 96));
    let storage = open(&path);
    assert_eq!(
        storage.settings().expect("settings").schema_version,
        SCHEMA_VERSION
    );
    let grant = |content: &str, at: &str| FixGrant {
        ticket_id: "issue-1".into(),
        identifier: "ENG-12".into(),
        project: "app".into(),
        team: "ENG".into(),
        content: content.into(),
        reopened: false,
        created_at: at.into(),
        grant_id: format!("{content}-{at}"),
    };
    assert_eq!(storage.fix_grant("issue-1").expect("read"), None);
    storage
        .grant_fix(&grant("old", "2026-12-19T08:00:00.000Z"))
        .expect("grant");
    storage
        .grant_fix(&grant("new", "2026-12-19T09:00:00.000Z"))
        .expect("replace");
    storage.mark_fix_reopened("issue-1").expect("reopened");
    let stored = storage.fix_grant("issue-1").expect("read").expect("grant");
    assert_eq!(stored.content, "new");
    assert!(stored.reopened);
    storage.prune("2026-12-19T08:30:00.000Z").expect("prune");
    assert!(storage.fix_grant("issue-1").expect("read").is_some());
    storage.prune("2026-12-19T10:00:00.000Z").expect("prune");
    assert_eq!(storage.fix_grant("issue-1").expect("read"), None);
    storage
        .grant_fix(&grant("again", "2026-12-19T11:00:00.000Z"))
        .expect("grant");
    storage.drop_fix_grant("issue-1").expect("drop");
    assert_eq!(storage.fix_grant("issue-1").expect("read"), None);
    let first = grant("same", "2026-12-19T12:00:00.000Z");
    let second = FixGrant {
        grant_id: "second".into(),
        ..first.clone()
    };
    storage.grant_fix(&first).expect("grant");
    storage.grant_fix(&second).expect("replace");
    storage.withdraw_fix_grant(&first).expect("withdraw");
    assert_eq!(
        storage.fix_grant("issue-1").expect("read"),
        Some(second.clone())
    );
    storage.withdraw_fix_grant(&second).expect("withdraw");
    assert_eq!(storage.fix_grant("issue-1").expect("read"), None);
}

fn ticket_start(fix: Option<(&str, bool)>) -> fleet::storage::db::SlackStart {
    fleet::storage::db::SlackStart::Ticket(fleet::storage::db::SlackTicketStart {
        channel: "C1".into(),
        root_ts: "1.0".into(),
        fix: fix.map(|(since, direct)| fleet::storage::db::SlackFixStart {
            since: since.into(),
            direct,
        }),
    })
}

// it: (no TS counterpart) a ticket request is admitted with its discussion, and a failed write leaves neither
#[test]
fn a_slack_ticket_is_admitted_atomically_with_its_discussion() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let storage = open(&path);
    let mut thread = new_thread("ticket-1");
    thread.kind = Some(fleet::storage::db::ThreadKind::Discussion);
    storage
        .record_thread_with_slack(&thread, Some(&ticket_start(Some(("5.000100", true)))))
        .unwrap();
    assert!(storage.is_slack_origin("ticket-1").unwrap());
    let row = storage.slack_ticket("ticket-1").unwrap().unwrap();
    let fix = row.fix.as_ref().expect("fix");
    assert_eq!((fix.since.as_str(), fix.direct), ("5.000100", true));
    assert_eq!(
        storage
            .pending_slack_ticket_at("C1", "1.0")
            .unwrap()
            .map(|row| row.thread),
        Some("ticket-1".into())
    );
    assert_eq!(storage.pending_slack_ticket_at("C1", "2.0").unwrap(), None);
    thread.id = "ticket-2".into();
    thread.slug = "ticket-2".into();
    storage
        .insert_slack_ticket("ticket-2", "C9", "9.0", "2026-12-19T10:00:00.000Z")
        .unwrap();
    assert!(
        storage
            .record_thread_with_slack(&thread, Some(&ticket_start(None)))
            .is_err(),
        "a ticket row that cannot be written rejects the whole admission"
    );
    assert!(storage.thread("ticket-2").unwrap().is_none());
    assert!(!storage.is_slack_origin("ticket-2").unwrap());
    thread.id = "ticket-3".into();
    storage
        .record_thread_with_slack(&thread, Some(&ticket_start(None)))
        .expect("the same slug starts once the failed start rolled back");
    assert_eq!(storage.slack_ticket("ticket-3").unwrap().unwrap().fix, None);
    storage.close().unwrap();
}

// it: (no TS counterpart) each fix transition writes once, after its previous state, and the reply settles the row
#[test]
fn slack_fix_transitions_write_once_in_order() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let storage = open(&path);
    let mut thread = new_thread("fix-1");
    thread.kind = Some(fleet::storage::db::ThreadKind::Discussion);
    storage
        .record_thread_with_slack(&thread, Some(&ticket_start(Some(("5.000100", true)))))
        .unwrap();
    let fix = |storage: &Storage| storage.slack_ticket("fix-1").unwrap().unwrap().fix.unwrap();
    assert!(
        !storage.begin_fix_take("fix-1", "t").unwrap(),
        "no create yet"
    );
    assert!(
        !storage
            .fix_created(
                "fix-1",
                &fleet::storage::db::FixCreated {
                    key: "ENG-1".into(),
                    url: "u".into(),
                    team: "team-1".into(),
                    title: "T".into(),
                    description: "D".into(),
                }
            )
            .unwrap(),
        "created needs a pending create"
    );
    assert!(storage.begin_fix_create("fix-1", "id-1").unwrap());
    assert!(!storage.begin_fix_create("fix-1", "id-2").unwrap());
    assert_eq!(
        fix(&storage).issue.as_deref(),
        Some("id-1"),
        "the id is durable before the create"
    );
    assert!(
        !storage.fix_replied("fix-1", "no", "t").unwrap(),
        "no reply while a create is in flight"
    );
    assert!(
        storage
            .fix_missed("fix-1", "2026-12-19T10:00:00.000Z")
            .unwrap()
    );
    assert!(
        !storage
            .fix_missed("fix-1", "2026-12-19T10:05:00.000Z")
            .unwrap()
    );
    let created = fleet::storage::db::FixCreated {
        key: "ENG-1".into(),
        url: "https://linear.app/x/issue/ENG-1".into(),
        team: "team-1".into(),
        title: "Title".into(),
        description: "Body".into(),
    };
    assert!(storage.fix_created("fix-1", &created).unwrap());
    assert!(!storage.fix_absent("fix-1", "gone", "t").unwrap());
    assert!(storage.fix_take_only("fix-1").unwrap());
    assert!(
        storage
            .begin_fix_take("fix-1", "2026-12-19T10:06:00.000Z")
            .unwrap()
    );
    assert!(
        !storage
            .begin_fix_take("fix-1", "2026-12-19T10:07:00.000Z")
            .unwrap()
    );
    assert!(
        !storage.fix_take_only("fix-1").unwrap(),
        "already take only"
    );
    assert!(
        storage
            .fix_replied("fix-1", "Took ENG-1.", "2026-12-19T10:08:00.000Z")
            .unwrap()
    );
    assert!(
        !storage
            .fix_replied("fix-1", "again", "2026-12-19T10:09:00.000Z")
            .unwrap()
    );
    let stored = fix(&storage);
    assert_eq!(
        (
            stored.create.as_deref(),
            stored.key.as_deref(),
            stored.team.as_deref(),
            stored.title.as_deref(),
            stored.description.as_deref(),
            stored.direct,
            stored.reply.as_deref(),
            stored.settled_at.as_deref()
        ),
        (
            Some("created"),
            Some("ENG-1"),
            Some("team-1"),
            Some("Title"),
            Some("Body"),
            false,
            Some("Took ENG-1."),
            Some("2026-12-19T10:08:00.000Z")
        )
    );
    storage.close().unwrap();
}

// it: (no TS counterpart) a thread holds a ticket once its link posted, or once a fix wrote one whose link did not post
#[test]
fn a_fix_ticket_whose_link_failed_still_holds_the_thread() {
    let dir = temp_dir();
    let storage = open(&db_path(&dir));
    let mut thread = new_thread("fix-1");
    thread.kind = Some(fleet::storage::db::ThreadKind::Discussion);
    storage
        .record_thread_with_slack(&thread, Some(&ticket_start(Some(("5.000100", true)))))
        .unwrap();
    assert!(storage.begin_fix_create("fix-1", "id-1").unwrap());
    assert!(storage.fix_absent("fix-1", "gone", "t").unwrap());
    storage
        .settle_slack_ticket("fix-1", "unavailable", "t")
        .unwrap();
    assert!(
        !storage.posted_slack_ticket_at("C1", "1.0").unwrap(),
        "an absent create wrote nothing"
    );

    let mut thread = new_thread("fix-2");
    thread.kind = Some(fleet::storage::db::ThreadKind::Discussion);
    storage
        .record_thread_with_slack(&thread, Some(&ticket_start(Some(("5.000200", true)))))
        .unwrap();
    assert!(storage.begin_fix_create("fix-2", "id-2").unwrap());
    let created = fleet::storage::db::FixCreated {
        key: "ENG-1".into(),
        url: "https://linear.app/x/issue/ENG-1".into(),
        team: "team-1".into(),
        title: "Title".into(),
        description: "Body".into(),
    };
    assert!(storage.fix_created("fix-2", &created).unwrap());
    storage
        .settle_slack_ticket("fix-2", "unavailable", "t")
        .unwrap();
    assert!(storage.posted_slack_ticket_at("C1", "1.0").unwrap());
    storage.close().unwrap();
}

// it: (no TS counterpart) a plain ticket request whose link post failed still holds its thread by the key it reported
#[test]
fn a_plain_ticket_whose_link_failed_still_holds_the_thread() {
    let dir = temp_dir();
    let storage = open(&db_path(&dir));
    let thread = new_thread("plain-1");
    storage
        .record_thread_with_slack(&thread, Some(&ticket_start(None)))
        .unwrap();
    storage
        .settle_slack_ticket("plain-1", "unavailable", "t")
        .unwrap();
    assert!(
        !storage.posted_slack_ticket_at("C1", "1.0").unwrap(),
        "a request that reported no ticket wrote nothing"
    );

    let thread = new_thread("plain-2");
    storage
        .record_thread_with_slack(&thread, Some(&ticket_start(None)))
        .unwrap();
    storage
        .settle_slack_ticket("plain-2", "unavailable", "t")
        .unwrap();
    storage.hold_slack_ticket_key("plain-2", "ENG-1").unwrap();
    assert!(
        storage.posted_slack_ticket_at("C1", "1.0").unwrap(),
        "a key Linear reported after the row expired still holds the thread"
    );
    storage.close().unwrap();
}

// it: (no TS counterpart) a fix row with an open outcome never expires; a settled one expires a day after its reply
#[test]
fn slack_fix_rows_expire_a_day_after_their_reply_only() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let storage = open(&path);
    let mut thread = new_thread("fix-open");
    thread.kind = Some(fleet::storage::db::ThreadKind::Discussion);
    let mut start = |id: &str| {
        thread.id = id.into();
        thread.slug = id.into();
        storage
            .record_thread_with_slack(&thread, Some(&ticket_start(Some(("5.000100", false)))))
            .unwrap();
    };
    start("fix-open");
    start("fix-found");
    start("fix-absent");
    storage.begin_fix_create("fix-open", "id-open").unwrap();
    storage.begin_fix_create("fix-found", "id-found").unwrap();
    storage
        .fix_found(
            "fix-found",
            "ENG-2",
            "u",
            "lost",
            "2026-12-19T10:00:00.000Z",
        )
        .unwrap();
    storage.begin_fix_create("fix-absent", "id-absent").unwrap();
    storage
        .fix_absent("fix-absent", "refused", "2026-12-20T10:00:00.000Z")
        .unwrap();
    let later = "2099-01-01T00:00:00.000Z";
    let open_rows = |storage: &Storage, before: &str| -> Vec<(String, bool)> {
        ["fix-open", "fix-found", "fix-absent"]
            .iter()
            .map(|id| {
                let row = storage.slack_ticket(id).unwrap().unwrap();
                (id.to_string(), row.open_since(before))
            })
            .collect()
    };
    assert_eq!(
        open_rows(&storage, "2026-12-19T12:00:00.000Z"),
        vec![
            ("fix-open".into(), true),
            ("fix-found".into(), false),
            ("fix-absent".into(), true)
        ]
    );
    assert_eq!(
        storage
            .expire_slack_tickets("2026-12-19T12:00:00.000Z", later)
            .unwrap(),
        1
    );
    assert_eq!(
        storage.slack_ticket("fix-found").unwrap().unwrap().state,
        "unavailable"
    );
    assert_eq!(
        storage
            .expire_slack_tickets("2099-01-01T00:00:00.000Z", later)
            .unwrap(),
        1,
        "the open row stays"
    );
    assert_eq!(
        storage.slack_ticket("fix-open").unwrap().unwrap().state,
        "pending"
    );
    assert_eq!(
        storage.slack_ticket("fix-absent").unwrap().unwrap().state,
        "unavailable"
    );
    storage.close().unwrap();
}

// it: (no TS counterpart) a v97 database gains the fix columns, and its pending rows stay plain
#[test]
fn upgrade_from_v97_keeps_pending_ticket_rows_plain() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let db = seed_at(&path, 97);
    db.execute(
        "INSERT INTO slack_tickets (thread, channel, root_ts, created_at) VALUES ('t-old', 'C1', '1.0', '2026-12-18T10:00:00.000Z')",
        [],
    )
    .unwrap();
    drop(db);
    let storage = open(&path);
    let row = storage.slack_ticket("t-old").unwrap().unwrap();
    assert_eq!((row.state.as_str(), row.fix.is_none()), ("pending", true));
    assert!(row.open_since("2026-12-18T09:00:00.000Z"));
    assert!(!row.open_since("2026-12-18T11:00:00.000Z"));
    storage.close().unwrap();
    assert_eq!(user_version(&raw(&path)), SCHEMA_VERSION);
}

fn plan_of(db: &Connection, sql: &str) -> String {
    let mut statement = db.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
    let mut rows = statement.raw_query();
    let mut steps = Vec::new();
    while let Some(row) = rows.next().unwrap() {
        steps.push(row.get::<_, String>(3).unwrap());
    }
    steps.join(" / ")
}

#[test]
fn a_read_per_thread_or_per_pr_starts_from_that_key_and_not_from_a_kind() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let storage = open(&path);
    let db = raw(&path);
    for (sql, key, broad) in [
        (
            THREADS_OVER_BUDGET,
            "SEARCH s USING INDEX sessions_thread (thread=?)",
            "SEARCH s USING INDEX sessions_one_shot",
        ),
        (
            PR_FOLLOWUPS,
            "SEARCH e USING INDEX idx_owner_events_subject_nocase (subject=?",
            "SEARCH e USING INDEX idx_owner_events_kind_subject",
        ),
    ] {
        let plan = plan_of(&db, sql);
        assert!(plan.contains(key) && !plan.contains(broad), "{plan}");
    }
    storage.close().unwrap();
}

#[test]
fn threads_over_budget_count_only_their_own_pane_time_since_their_budget_start() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let storage = open(&path);
    let (run, _) = storage.begin_run(1).unwrap();
    let db = raw(&path);
    let thread = |id: &str, state: &str, kind: &str, budget_from: Option<&str>| {
        storage.record_thread(&new_thread(id)).unwrap();
        db.execute(
            "UPDATE threads SET state = ?2, kind = ?3, budget_from = ?4, created_at = '2026-12-30T00:00:00.000Z' WHERE id = ?1",
            (id, state, kind, budget_from),
        )
        .unwrap();
    };
    let session = |thread: &str, kind: &str, from: &str, to: Option<&str>| {
        db.execute(
            "INSERT INTO sessions (id, run_id, kind, harness, thread, started_at, ended_at) VALUES (?1, ?2, ?3, 'claude', ?4, ?5, ?6)",
            (
                format!("{thread}-{kind}-{from}"),
                run.id,
                kind,
                thread,
                format!("2026-12-30T{from}:00.000Z"),
                to.map(|to| format!("2026-12-30T{to}:00.000Z")),
            ),
        )
        .unwrap();
    };
    thread("no-session", "working", "thread", None);
    thread("open", "working", "thread", None);
    session("open", "pane", "08:00", None);
    thread("open-short", "working", "thread", None);
    session("open-short", "pane", "08:01", None);
    thread("two-ended", "sleeping", "thread", None);
    session("two-ended", "pane", "01:00", Some("03:00"));
    session("two-ended", "pane", "05:00", Some("07:00"));
    thread("one-shots", "working", "thread", None);
    session("one-shots", "one-shot", "01:00", Some("11:00"));
    session("one-shots", "pane", "01:00", Some("02:00"));
    let extended = Some("2026-12-30T08:00:00.000Z");
    thread("extended", "working", "thread", extended);
    session("extended", "pane", "01:00", Some("11:59"));
    thread("extended-again", "working", "thread", extended);
    session("extended-again", "pane", "01:00", None);
    thread("ended-before-budget", "working", "thread", extended);
    session("ended-before-budget", "pane", "01:00", Some("07:00"));
    for (id, state, kind) in [
        ("resolved", "resolved", "thread"),
        ("failed", "failed", "thread"),
        ("discussion", "working", "discussion"),
    ] {
        thread(id, state, kind, None);
        session(id, "pane", "01:00", None);
    }
    let over = storage
        .threads_over_budget("2026-12-30T12:00:00.000Z", 4 * 3_600_000)
        .unwrap();
    assert_eq!(thread_ids(&over), ["open", "two-ended", "extended-again"]);
    storage.close().unwrap();
}
