//! Port of `test/ticks.test.ts`.

mod common;
#[path = "common/fixtures.rs"]
mod fixtures;
#[path = "common/platform.rs"]
mod platform;

use common::database::open_storage;
use common::support::{call, panic_on_fatal, run, spawn_daemon};
use common::{FleetFixture, files, project_file, temp_dir, write_fleet};
use fixtures::{MINUTE, ago, raw_rows, rows, spec_of, storage_error, subset};
use fleet::config::cron::parse_cron;
use fleet::config::schema::CatchUp;
use fleet::daemon::daemon::{Daemon, DaemonOneShotResult, DaemonOptions, start_daemon};
use fleet::daemon::socket::CallError;
use fleet::daemon::ticks::{
    MAX_CATCH_UP_MS, TicksOptions, create_ticks, firing_slot, tick_key, wall_clock_as_utc,
};
use fleet::harness::run::{OneShotOutcome, OneShotResult};
use fleet::storage::db::{
    NewProposal, NewTick, ProposalDecision, ProposalStatus, RejectReason, RunEnd, Storage,
};
use fleet::time::{iso_string, now_ms, parse_ms};
use platform::{install_fake_harness, is_alive, read_fake_log, wait_for};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::fs;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;
use tempfile::TempDir;

const PARIS: &str = "Europe/Paris";
const WAIT: u64 = 20_000;

fn ms(iso: &str) -> i64 {
    parse_ms(iso).expect("iso")
}

fn cron(expression: &str) -> fleet::config::cron::Cron {
    parse_cron(expression).unwrap_or_else(|| panic!("invalid cron {expression}"))
}

fn slot(expression: &str, catch_up: CatchUp, cursor: &str, now: &str) -> Option<String> {
    firing_slot(&cron(expression), catch_up, PARIS, ms(cursor), ms(now))
}

fn slot_at(instant_ms: i64) -> String {
    iso_string(wall_clock_as_utc(instant_ms, PARIS))[..16].to_string()
}

// it: reads the local wall-clock minute without offset
#[test]
fn reads_the_local_wall_clock_minute_without_offset() {
    assert_eq!(slot_at(ms("2026-07-01T06:30:00Z")), "2026-07-01T08:30");
    assert_eq!(slot_at(ms("2026-12-01T07:30:59Z")), "2026-12-01T08:30");
    assert_eq!(slot_at(ms("2026-07-01T18:30:00Z")), "2026-07-01T20:30");
    assert_eq!(slot_at(ms("2026-12-31T22:59:00Z")), "2026-12-31T23:59");
    assert_eq!(
        tick_key("alpha", "brief", "2026-10-15T08:30"),
        "tick:alpha:brief:2026-10-15T08:30"
    );
}

// it: collapses a repeated local hour into one slot
#[test]
fn collapses_a_repeated_local_hour_into_one_slot() {
    let first = slot(
        "30 2 * * *",
        CatchUp::Latest,
        "2026-10-25T00:29:00Z",
        "2026-10-25T00:30:10Z",
    );
    let second = slot(
        "30 2 * * *",
        CatchUp::Latest,
        "2026-10-25T01:29:00Z",
        "2026-10-25T01:30:10Z",
    );
    assert_eq!(first.as_deref(), Some("2026-10-25T02:30"));
    assert_eq!(second, first);
    assert_eq!(
        slot(
            "30 2 * * *",
            CatchUp::Latest,
            "2026-10-25T00:59:30Z",
            "2026-10-25T01:00:10Z"
        ),
        None
    );
}

// it: fires a skipped hour once, at the first minute after the gap
#[test]
fn fires_a_skipped_hour_once_at_the_first_minute_after_the_gap() {
    assert_eq!(
        slot(
            "30 2 * * *",
            CatchUp::Latest,
            "2026-03-29T00:58:30Z",
            "2026-03-29T00:59:10Z"
        ),
        None
    );
    for expression in ["30 2 * * *", "*/15 2 * * *", "0 3 * * *"] {
        assert_eq!(
            slot(
                expression,
                CatchUp::Latest,
                "2026-03-29T00:59:30Z",
                "2026-03-29T01:00:10Z"
            )
            .as_deref(),
            Some("2026-03-29T03:00")
        );
    }
    assert_eq!(
        slot(
            "30 2 * * *",
            CatchUp::Latest,
            "2026-03-29T01:00:30Z",
            "2026-03-29T01:01:10Z"
        ),
        None
    );
}

// it: admits only the latest slot among several missed ones
#[test]
fn admits_only_the_latest_slot_among_several_missed_ones() {
    assert_eq!(
        slot(
            "0 * * * *",
            CatchUp::Latest,
            "2026-10-16T03:10:00Z",
            "2026-10-16T08:30:00Z"
        )
        .as_deref(),
        Some("2026-10-16T10:00")
    );
    assert_eq!(
        slot(
            "30 8 * * *",
            CatchUp::Latest,
            "2026-10-12T00:00:00Z",
            "2026-10-16T05:00:00Z"
        )
        .as_deref(),
        Some("2026-10-15T08:30")
    );
}

// it: keeps the window open after the cursor and closed at it
#[test]
fn keeps_the_window_open_after_the_cursor_and_closed_at_it() {
    assert_eq!(
        slot(
            "30 8 * * *",
            CatchUp::Latest,
            "2026-10-16T06:30:00Z",
            "2026-10-16T06:40:00Z"
        ),
        None
    );
    assert_eq!(
        slot(
            "30 8 * * *",
            CatchUp::Latest,
            "2026-10-16T06:29:59.999Z",
            "2026-10-16T06:30:00Z"
        )
        .as_deref(),
        Some("2026-10-16T08:30")
    );
    assert_eq!(
        slot(
            "30 8 * * *",
            CatchUp::Latest,
            "2026-10-16T06:40:00Z",
            "2026-10-16T06:30:00Z"
        ),
        None
    );
}

// it: admits a skip slot only within its own minute
#[test]
fn admits_a_skip_slot_only_within_its_own_minute() {
    let cursor = "2026-10-16T06:00:00Z";
    assert_eq!(
        slot("30 8 * * *", CatchUp::Skip, cursor, "2026-10-16T06:30:30Z").as_deref(),
        Some("2026-10-16T08:30")
    );
    assert_eq!(
        slot("30 8 * * *", CatchUp::Skip, cursor, "2026-10-16T06:31:00Z"),
        None
    );
    assert_eq!(
        slot(
            "30 8 * * *",
            CatchUp::Latest,
            cursor,
            "2026-10-16T06:31:00Z"
        )
        .as_deref(),
        Some("2026-10-16T08:30")
    );
}

// it: scans back at most 366 days
#[test]
fn scans_back_at_most_366_days() {
    let now = ms("2026-10-16T08:00:00Z");
    assert_eq!(MAX_CATCH_UP_MS, 366 * 24 * 60 * MINUTE);
    assert_eq!(
        firing_slot(&cron("0 0 1 1 *"), CatchUp::Latest, PARIS, 0, now).as_deref(),
        Some("2026-01-01T00:00")
    );
    assert_eq!(
        firing_slot(&cron("0 0 29 2 *"), CatchUp::Latest, PARIS, 0, now),
        None
    );
    assert_eq!(
        firing_slot(&cron("0 0 31 2 *"), CatchUp::Latest, PARIS, 0, now),
        None
    );
}

struct Fixture {
    config_dir: PathBuf,
    data_dir: PathBuf,
    project_dir: PathBuf,
    _keep: (common::Fleet, TempDir, TempDir, TempDir),
}

fn fleet(agents: &[(&str, String)]) -> Fixture {
    let harness_dir = temp_dir();
    let fake = install_fake_harness(harness_dir.path());
    let project = temp_dir();
    let fleet = write_fleet(FleetFixture {
        toml: Some(format!(
            "timezone = \"{PARIS}\"\n[binaries]\nnode = \"{}\"\nherdr = \"{}\"\nclaude = \"{}\"\n",
            platform::node_path().display(),
            fake.display(),
            fake.display()
        )),
        agents: files(
            &agents
                .iter()
                .map(|(file, content)| (*file, content.as_str()))
                .collect::<Vec<_>>(),
        ),
        projects: files(&[(
            "p1.md",
            &project_file(
                &format!(
                    "goal: First\ndir: {}\nthreadHarness:\n  kind: claude",
                    project.path().display()
                ),
                "Be careful.",
            ),
        )]),
    });
    let data = temp_dir();
    Fixture {
        config_dir: fleet.config_dir(),
        data_dir: data.path().join("data"),
        project_dir: project.path().to_path_buf(),
        _keep: (fleet, harness_dir, project, data),
    }
}

struct Scheduled {
    project: bool,
    catch_up: Option<&'static str>,
}

fn scheduled(role: &str, cron_text: &str, options: Scheduled) -> String {
    common::agent_file(
        &format!(
            "harness:\n  kind: claude{}\ntriggers:\n  - id: every\n    kind: schedule\n    cron: \"{cron_text}\"{}",
            if options.project { "\nproject: p1" } else { "" },
            options.catch_up.map_or(String::new(), |catch_up| format!(
                "\n    catchUp: {catch_up}"
            ))
        ),
        role,
    )
}

const PLAIN: Scheduled = Scheduled {
    project: false,
    catch_up: None,
};
const PROJECT: Scheduled = Scheduled {
    project: true,
    catch_up: None,
};

fn seed(data_dir: &Path, body: impl FnOnce(&Storage)) {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(data_dir)
        .expect("mkdir");
    let storage = open_storage(data_dir.join("fleet.sqlite")).expect("open");
    body(&storage);
    storage.close().expect("close");
}

fn open_tick(agent: &str) -> NewTick {
    NewTick {
        id: format!("tick:{agent}:every:2026-01-01T00:00"),
        agent: agent.into(),
        trigger: "every".into(),
        slot: "2026-01-01T00:00".into(),
        admitted_at: ago(0),
    }
}

type Lines = Rc<RefCell<Vec<String>>>;

fn has(lines: &Lines, line: &str) -> bool {
    lines.borrow().iter().any(|candidate| candidate == line)
}

async fn start(fixture: &Fixture, tick_timeout_ms: Option<i64>) -> (Daemon, Lines) {
    let lines: Lines = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&lines);
    let mut options = DaemonOptions::new(
        fixture.config_dir.clone(),
        fixture.data_dir.clone(),
        panic_on_fatal(),
    );
    options.cli = Some(env!("CARGO_BIN_EXE_fleet").into());
    options.tick_timeout_ms = tick_timeout_ms;
    options.log = Some(Rc::new(move |line| {
        sink.borrow_mut().push(line.to_string())
    }));
    (start_daemon(options).await.expect("start"), lines)
}

fn raw(data_dir: &Path, sql: &str, params: &[&dyn rusqlite::ToSql]) -> Vec<Value> {
    rows(raw_rows(data_dir, sql, params))
}

fn ticks_of(data_dir: &Path, agent: &str) -> Vec<Value> {
    raw(data_dir, "SELECT * FROM ticks WHERE agent = ?", &[&agent])
}

fn sessions_of(data_dir: &Path, chain: &str) -> Vec<Value> {
    raw(
        data_dir,
        "SELECT * FROM sessions WHERE chain = ? ORDER BY started_at",
        &[&chain],
    )
}

fn fake_log(dir: &Path) -> Vec<Value> {
    read_fake_log(&dir.join("fake-harness.log"))
}

fn log_of(dir: &Path) -> Vec<Value> {
    fake_log(dir)
        .into_iter()
        .filter(|entry| entry.get("stdin").is_some())
        .collect()
}

/// `pastMinute(minutesAgo)`: the UTC minute number and instant.
fn past_minute(minutes_ago: i64) -> (i64, i64) {
    let at = now_ms() - minutes_ago * MINUTE;
    ((at.div_euclid(MINUTE)).rem_euclid(60), at)
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default()
}

// it: admits at start the latest missed slot, nothing for skip or a new trigger, and runs the ticks
#[test]
fn admits_at_start_the_latest_missed_slot_nothing_for_skip_or_a_new_trigger_and_runs_the_ticks() {
    run(async {
        let (minute, at) = past_minute(5);
        let cron_text = format!("{minute} * * * *");
        let fixture = fleet(&[
            ("alpha.md", scheduled("reply done", &cron_text, PROJECT)),
            (
                "sigma.md",
                scheduled(
                    "reply done",
                    &cron_text,
                    Scheduled {
                        project: false,
                        catch_up: Some("skip"),
                    },
                ),
            ),
            ("gamma.md", scheduled("reply done", &cron_text, PLAIN)),
            ("delta.md", scheduled("reply done", &cron_text, PLAIN)),
            (
                "omega.md",
                common::agent_file(
                    "harness:\n  kind: claude\ntriggers:\n  - id: every\n    kind: poll\n    source: github\n    everyMs: 1000",
                    "reply done",
                ),
            ),
        ]);
        seed(&fixture.data_dir, |storage| {
            for agent in ["alpha", "sigma", "gamma", "omega"] {
                storage
                    .advance_schedule(agent, "every", &ago(10), None)
                    .expect("advance");
            }
        });
        let (daemon, lines) = start(&fixture, None).await;
        let alpha = tick_key("alpha", "every", &slot_at(at - at.rem_euclid(MINUTE)));
        wait_for(|| has(&lines, &format!("tick {alpha} ok")), WAIT).await;
        let gamma_ok = regex::Regex::new(r"^tick tick:gamma:every:\S+ ok$").expect("pattern");
        wait_for(
            || lines.borrow().iter().any(|line| gamma_ok.is_match(line)),
            WAIT,
        )
        .await;
        let alpha_ticks = ticks_of(&fixture.data_dir, "alpha");
        subset(
            &Value::Array(alpha_ticks.clone()),
            &json!([{"id": alpha, "outcome": "ok"}]),
        );
        assert_eq!(alpha_ticks.len(), 1);
        for agent in ["sigma", "delta", "omega"] {
            assert_eq!(ticks_of(&fixture.data_dir, agent), Vec::<Value>::new());
        }
        let cursors = raw(
            &fixture.data_dir,
            "SELECT agent, checked_at FROM schedule_cursors ORDER BY agent",
            &[],
        );
        let agents: Vec<&str> = cursors.iter().map(|row| text(row, "agent")).collect();
        assert_eq!(agents, ["alpha", "delta", "gamma", "omega", "sigma"]);
        let omega = cursors
            .iter()
            .find(|row| text(row, "agent") == "omega")
            .expect("omega");
        assert!(ms(text(omega, "checked_at")) < now_ms() - 9 * MINUTE);
        let sessions = sessions_of(&fixture.data_dir, &alpha);
        subset(&sessions[0], &json!({"agent": "alpha", "outcome": "ok"}));
        assert_eq!(alpha_ticks[0]["session_id"], sessions[0]["id"]);
        let runs = log_of(&fixture.project_dir);
        let first = &runs[0];
        assert_eq!(
            text(first, "cwd"),
            fs::canonicalize(&fixture.project_dir)
                .expect("canonical")
                .to_string_lossy()
        );
        let admitted_at = text(&alpha_ticks[0], "admitted_at").to_string();
        assert_eq!(
            text(first, "stdin"),
            [
                "reply done".to_string(),
                String::new(),
                format!("You are the fleet agent alpha, running tick {alpha}."),
                format!(
                    "Trigger every, slot {}, admitted at {admitted_at}.",
                    &alpha[alpha.len() - 16..]
                ),
                "Read your memory documents and the fleet state with `fleet context`. A tick may end in silence.".to_string(),
                "Outcomes of your proposals decided since your previous tick, as JSON: []".to_string(),
            ]
            .join("\n")
        );
        let gamma_dir = fixture.data_dir.join("agents").join("gamma");
        assert_eq!(
            fs::metadata(&gamma_dir).expect("stat").permissions().mode() & 0o777,
            0o700
        );
        assert_eq!(log_of(&gamma_dir).len(), 1);
        let context = call(&daemon.socket_path, json!({"method": "context"})).await;
        let agents = context["result"]["agents"].as_array().expect("agents");
        let last_tick = |name: &str| {
            agents
                .iter()
                .find(|agent| agent["name"] == json!(name))
                .map(|agent| agent["lastTick"].clone())
        };
        let alpha_last = last_tick("alpha").expect("alpha");
        assert!(alpha_last["endedAt"].is_string());
        assert_eq!(
            alpha_last,
            json!({
                "id": alpha,
                "trigger": "every",
                "slot": &alpha[alpha.len() - 16..],
                "admittedAt": alpha_ticks[0]["admitted_at"],
                "outcome": "ok",
                "endedAt": alpha_last["endedAt"],
            })
        );
        assert_eq!(last_tick("delta"), Some(Value::Null));
        daemon.stop().await.expect("stop");
    });
}

// it: lists in each tick's prompt the proposal outcomes decided since the previous tick
#[test]
fn lists_in_each_ticks_prompt_the_proposal_outcomes_decided_since_the_previous_tick() {
    run(async {
        let fixture = fleet(&[("alpha.md", scheduled("reply done", "0 0 1 1 *", PROJECT))]);
        let tick = |id: &str, admitted_at: &str| NewTick {
            id: id.into(),
            agent: "alpha".into(),
            trigger: "every".into(),
            slot: id.into(),
            admitted_at: admitted_at.into(),
        };
        seed(&fixture.data_dir, |storage| {
            let (run, _) = storage.begin_run(1).expect("run");
            storage
                .begin_session("s1", run.id, "claude", None, Some("alpha"), None, None)
                .expect("session");
            let decide = |id: &str, at: &str, status: ProposalStatus| {
                storage
                    .record_proposal(&NewProposal {
                        id: id.into(),
                        agent: "alpha".into(),
                        project: None,
                        chain: "s1".into(),
                        digest: id.into(),
                        session_id: "s1".into(),
                        tool: "gh.comment".into(),
                        args: json!({"body": id}),
                        summary: format!("summary {id}"),
                        preconditions: Vec::new(),
                        status: ProposalStatus::Pending,
                        created_at: "2026-01-01T00:00:00.000Z".into(),
                        expires_at: "2099-01-01T00:00:00.000Z".into(),
                        decision: None,
                    })
                    .expect("proposal");
                let rejected = status == ProposalStatus::Rejected;
                storage
                    .decide_proposal(
                        id,
                        status,
                        &ProposalDecision {
                            at: at.into(),
                            via: "cli".into(),
                            reason: rejected.then_some(RejectReason::Style),
                            note: rejected.then(|| "shorter".to_string()),
                        },
                    )
                    .expect("decide");
            };
            for index in 0..101 {
                decide(
                    &format!("early-{index:03}"),
                    &format!("2026-10-01T00:{:02}:{:02}.000Z", index / 60, index % 60),
                    ProposalStatus::Approved,
                );
            }
            decide(
                "between",
                "2026-10-02T12:00:00.000Z",
                ProposalStatus::Rejected,
            );
            storage.end_run(run.id, RunEnd::Clean).expect("end run");
            storage
                .advance_schedule(
                    "alpha",
                    "every",
                    &ago(0),
                    Some(&tick("tick:alpha:every:first", "2026-10-02T00:00:00.000Z")),
                )
                .expect("advance");
            storage
                .advance_schedule(
                    "alpha",
                    "every",
                    &ago(0),
                    Some(&tick("tick:alpha:every:second", "2026-10-03T00:00:00.000Z")),
                )
                .expect("advance");
        });
        let (daemon, lines) = start(&fixture, None).await;
        wait_for(
            || {
                has(&lines, "tick tick:alpha:every:first ok")
                    && has(&lines, "tick tick:alpha:every:second ok")
            },
            WAIT,
        )
        .await;
        daemon.stop().await.expect("stop");
        let outcomes = |tick: &str| -> Vec<Value> {
            let runs = log_of(&fixture.project_dir);
            let entry = runs
                .iter()
                .find(|run| text(run, "stdin").contains(&format!("running tick {tick}.")))
                .expect("tick run");
            let stdin = text(entry, "stdin");
            let line = stdin.split('\n').next_back().unwrap_or_default();
            let json_at = line.find("JSON: ").expect("JSON marker") + 6;
            serde_json::from_str(&line[json_at..]).expect("outcomes json")
        };
        let first = outcomes("tick:alpha:every:first");
        assert_eq!(first.len(), 100);
        assert_eq!(
            first[0],
            json!({
                "id": "early-100",
                "tool": "gh.comment",
                "summary": "summary early-100",
                "status": "approved",
                "at": "2026-10-01T00:01:40.000Z",
            })
        );
        assert_eq!(first.last().expect("last")["id"], json!("early-001"));
        assert_eq!(
            outcomes("tick:alpha:every:second"),
            vec![json!({
                "id": "between",
                "tool": "gh.comment",
                "summary": "summary between",
                "status": "rejected",
                "at": "2026-10-02T12:00:00.000Z",
                "reason": "style",
                "note": "shorter",
            })]
        );
    });
}

// it: leaves a tick open on pause and stop, runs it once again on resume, and keeps the run clean
#[test]
fn leaves_a_tick_open_on_pause_and_stop_runs_it_once_again_on_resume_and_keeps_the_run_clean() {
    run(async {
        let fixture = fleet(&[("alpha.md", scheduled("hang now", "0 0 1 1 *", PROJECT))]);
        let id = open_tick("alpha").id;
        seed(&fixture.data_dir, |storage| {
            storage
                .advance_schedule("alpha", "every", &ago(0), Some(&open_tick("alpha")))
                .expect("advance");
        });
        let (daemon, lines) = start(&fixture, None).await;
        wait_for(|| log_of(&fixture.project_dir).len() == 1, WAIT).await;
        let pause = call(&daemon.socket_path, json!({"method": "pause"})).await;
        assert_eq!(pause, json!({"ok": true, "result": {"paused": true}}));
        wait_for(
            || has(&lines, &format!("tick {id} left open: interrupted")),
            WAIT,
        )
        .await;
        subset(
            &Value::Array(ticks_of(&fixture.data_dir, "alpha")),
            &json!([{"id": id, "outcome": null}]),
        );
        tokio::join!(
            call(&daemon.socket_path, json!({"method": "resume"})),
            call(&daemon.socket_path, json!({"method": "resume"}))
        );
        wait_for(|| log_of(&fixture.project_dir).len() == 2, WAIT).await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(sessions_of(&fixture.data_dir, &id).len(), 2);
        daemon.stop().await.expect("stop");
        let ticks = ticks_of(&fixture.data_dir, "alpha");
        assert_eq!(ticks.len(), 1);
        subset(&ticks[0], &json!({"id": id, "outcome": null}));
        let outcomes: Vec<Value> = sessions_of(&fixture.data_dir, &id)
            .iter()
            .map(|row| row["outcome"].clone())
            .collect();
        assert_eq!(outcomes, [json!("interrupted"), json!("daemon-stopped")]);
        assert_eq!(
            raw(
                &fixture.data_dir,
                "SELECT clean FROM daemon_runs ORDER BY id DESC LIMIT 1",
                &[]
            ),
            vec![json!({"clean": 1})]
        );
    });
}

// it: starts no session for an open tick while paused, and runs it on resume
#[test]
fn starts_no_session_for_an_open_tick_while_paused_and_runs_it_on_resume() {
    run(async {
        let fixture = fleet(&[("alpha.md", scheduled("reply done", "0 0 1 1 *", PROJECT))]);
        let id = open_tick("alpha").id;
        seed(&fixture.data_dir, |storage| {
            storage
                .advance_schedule("alpha", "every", &ago(0), Some(&open_tick("alpha")))
                .expect("advance");
            storage.set_paused(true).expect("pause");
        });
        let (daemon, lines) = start(&fixture, None).await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(log_of(&fixture.project_dir), Vec::<Value>::new());
        assert_eq!(sessions_of(&fixture.data_dir, &id), Vec::<Value>::new());
        call(&daemon.socket_path, json!({"method": "resume"})).await;
        wait_for(|| has(&lines, &format!("tick {id} ok")), WAIT).await;
        daemon.stop().await.expect("stop");
        assert_eq!(sessions_of(&fixture.data_dir, &id).len(), 1);
    });
}

// it: moves no cursor while paused, and admits the missed slot on resume
#[test]
fn moves_no_cursor_while_paused_and_admits_the_missed_slot_on_resume() {
    run(async {
        let (minute, at) = past_minute(5);
        let fixture = fleet(&[(
            "alpha.md",
            scheduled("reply done", &format!("{minute} * * * *"), PROJECT),
        )]);
        let cursor = ago(10);
        seed(&fixture.data_dir, |storage| {
            storage
                .advance_schedule("alpha", "every", &cursor, None)
                .expect("advance");
            storage.set_paused(true).expect("pause");
        });
        let cursor_of = || {
            raw(
                &fixture.data_dir,
                "SELECT checked_at FROM schedule_cursors WHERE agent = 'alpha'",
                &[],
            )
            .first()
            .map(|row| text(row, "checked_at").to_string())
        };
        let (daemon, lines) = start(&fixture, None).await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(cursor_of().as_deref(), Some(cursor.as_str()));
        assert_eq!(ticks_of(&fixture.data_dir, "alpha"), Vec::<Value>::new());
        call(&daemon.socket_path, json!({"method": "resume"})).await;
        let id = tick_key("alpha", "every", &slot_at(at - at.rem_euclid(MINUTE)));
        assert!(has(&lines, &format!("tick {id} admitted")));
        assert_ne!(cursor_of().as_deref(), Some(cursor.as_str()));
        wait_for(|| has(&lines, &format!("tick {id} ok")), WAIT).await;
        daemon.stop().await.expect("stop");
    });
}

// it: records timeout for a tick whose session outlives tickTimeoutMs
#[test]
fn records_timeout_for_a_tick_whose_session_outlives_tick_timeout_ms() {
    run(async {
        let fixture = fleet(&[("alpha.md", scheduled("hang now", "0 0 1 1 *", PROJECT))]);
        let id = open_tick("alpha").id;
        seed(&fixture.data_dir, |storage| {
            storage
                .advance_schedule("alpha", "every", &ago(0), Some(&open_tick("alpha")))
                .expect("advance");
        });
        let (daemon, lines) = start(&fixture, Some(300)).await;
        wait_for(|| has(&lines, &format!("tick {id} timeout")), WAIT).await;
        daemon.stop().await.expect("stop");
        let sessions = sessions_of(&fixture.data_dir, &id);
        subset(&sessions[0], &json!({"outcome": "timeout"}));
        let ticks = ticks_of(&fixture.data_dir, "alpha");
        assert_eq!(ticks.len(), 1);
        subset(
            &ticks[0],
            &json!({"id": id, "outcome": "timeout", "session_id": sessions[0]["id"]}),
        );
    });
}

// it: records error for a dispatch that throws, and sends storage errors to onFatal
#[test]
fn records_error_for_a_dispatch_that_throws_and_sends_storage_errors_to_on_fatal() {
    run(async {
        let node = platform::node_path();
        let fleet_dir = write_fleet(FleetFixture {
            toml: Some(format!(
                "timezone = \"{PARIS}\"\n[binaries]\nnode = \"{0}\"\nherdr = \"{0}\"\nclaude = \"{0}\"\n",
                node.display()
            )),
            agents: files(&[
                ("alpha.md", &scheduled("reply done", "0 0 1 1 *", PLAIN)),
                ("beta.md", &scheduled("reply done", "0 0 1 1 *", PLAIN)),
            ]),
            ..FleetFixture::default()
        });
        let spec = spec_of(&fleet_dir.config_dir());
        let data = temp_dir();
        let storage = Rc::new(open_storage(data.path().join("fleet.sqlite")).expect("open"));
        storage
            .advance_schedule("alpha", "every", &ago(0), Some(&open_tick("alpha")))
            .expect("advance");
        storage
            .advance_schedule("beta", "every", &ago(0), Some(&open_tick("beta")))
            .expect("advance");
        let lines: Lines = Rc::new(RefCell::new(Vec::new()));
        let fatal: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
        let log_sink = Rc::clone(&lines);
        let fatal_sink = Rc::clone(&fatal);
        let ticks = create_ticks(TicksOptions {
            run_in_exchange: None,
            storage: Rc::clone(&storage),
            fleet: spec.clone(),
            data_dir: data.path().to_path_buf(),
            log: Rc::new(move |line| log_sink.borrow_mut().push(line.to_string())),
            on_fatal: Rc::new(move |error| {
                fatal_sink.borrow_mut().push(error.message().to_string())
            }),
            run_one_shot: Rc::new(|request| {
                let alpha = request.agent.as_deref() == Some("alpha");
                Box::pin(async move {
                    if alpha {
                        Err(CallError::other("no harness"))
                    } else {
                        Err(storage_error())
                    }
                })
            }),
            timeout_ms: None,
            now: None,
            intake: None,
        });
        ticks.start();
        wait_for(|| fatal.borrow().len() == 1, WAIT).await;
        ticks.stop().await;
        assert!(has(
            &lines,
            &format!("tick {} error: no harness", open_tick("alpha").id)
        ));
        let open: Vec<String> = storage
            .open_ticks()
            .expect("open ticks")
            .into_iter()
            .map(|tick| tick.tick.id)
            .collect();
        assert_eq!(open, [open_tick("beta").id]);
        storage.close().expect("close");
        let closed_fatal = Rc::clone(&fatal);
        let closed = create_ticks(TicksOptions {
            run_in_exchange: None,
            storage: Rc::clone(&storage),
            fleet: spec,
            data_dir: data.path().to_path_buf(),
            log: Rc::new(|_| {}),
            on_fatal: Rc::new(move |error| {
                closed_fatal.borrow_mut().push(error.message().to_string());
            }),
            run_one_shot: Rc::new(|_| Box::pin(async { Ok(DaemonOneShotResult::Paused) })),
            timeout_ms: None,
            now: None,
            intake: None,
        });
        closed.start();
        closed.stop().await;
        assert_eq!(fatal.borrow().len(), 2);
    });
}

// it: records error for a tick that cannot start, and leaves the tick of a removed agent open
#[test]
fn records_error_for_a_tick_that_cannot_start_and_leaves_the_tick_of_a_removed_agent_open() {
    run(async {
        let fixture = fleet(&[(
            "alpha.md",
            scheduled(
                &format!("reply {}", "x".repeat(1024 * 1024)),
                "0 0 1 1 *",
                PROJECT,
            ),
        )]);
        seed(&fixture.data_dir, |storage| {
            storage
                .advance_schedule("alpha", "every", &ago(0), Some(&open_tick("alpha")))
                .expect("advance");
            storage
                .advance_schedule("ghost", "every", &ago(0), Some(&open_tick("ghost")))
                .expect("advance");
        });
        let (daemon, lines) = start(&fixture, None).await;
        wait_for(
            || {
                has(
                    &lines,
                    &format!(
                        "tick {} error: prompt is larger than 1048576 bytes",
                        open_tick("alpha").id
                    ),
                )
            },
            WAIT,
        )
        .await;
        call(&daemon.socket_path, json!({"method": "resume"})).await;
        let ghost = open_tick("ghost").id;
        let ghost_lines: Vec<String> = lines
            .borrow()
            .iter()
            .filter(|line| line.contains(&ghost))
            .cloned()
            .collect();
        assert_eq!(
            ghost_lines,
            [format!(
                "tick {ghost} left open: agent ghost is not configured"
            )]
        );
        daemon.stop().await.expect("stop");
        let alpha = ticks_of(&fixture.data_dir, "alpha");
        subset(&alpha[0], &json!({"outcome": "error", "session_id": null}));
        let ghost_ticks = ticks_of(&fixture.data_dir, "ghost");
        subset(&ghost_ticks[0], &json!({"outcome": null}));
    });
}

// it: runs a tick again after kill -9 during its session, and records one outcome
#[test]
fn runs_a_tick_again_after_kill_9_during_its_session_and_records_one_outcome() {
    run(async {
        let fixture = fleet(&[("alpha.md", scheduled("hang now", "0 0 1 1 *", PROJECT))]);
        let id = open_tick("alpha").id;
        seed(&fixture.data_dir, |storage| {
            storage
                .advance_schedule("alpha", "every", &ago(0), Some(&open_tick("alpha")))
                .expect("advance");
        });
        let mut first = spawn_daemon(&fixture.config_dir, &fixture.data_dir, &[]);
        first.ready().await.expect("ready");
        wait_for(|| log_of(&fixture.project_dir).len() == 1, WAIT).await;
        wait_for(|| fake_log(&fixture.project_dir).len() == 2, WAIT).await;
        let hung: Vec<i64> = fake_log(&fixture.project_dir)
            .iter()
            .filter_map(|entry| entry.get("grandchild").or_else(|| entry.get("pid")))
            .filter_map(Value::as_i64)
            .collect();
        first.signal(libc::SIGKILL);
        first.exit().await;
        fs::write(
            fixture.config_dir.join("agents").join("alpha.md"),
            scheduled("reply done", "0 0 1 1 *", PROJECT),
        )
        .expect("rewrite agent");
        let mut second = spawn_daemon(&fixture.config_dir, &fixture.data_dir, &[]);
        second.ready().await.expect("ready");
        wait_for(|| second.stderr().contains(&format!("tick {id} ok")), WAIT).await;
        second.signal(libc::SIGTERM);
        assert_eq!(second.exit().await, Some(0));
        for pid in hung {
            assert!(!is_alive(pid), "{pid} is still alive");
        }
        let ticks = ticks_of(&fixture.data_dir, "alpha");
        assert_eq!(ticks.len(), 1);
        subset(&ticks[0], &json!({"id": id, "outcome": "ok"}));
        let outcomes: Vec<Value> = sessions_of(&fixture.data_dir, &id)
            .iter()
            .map(|row| row["outcome"].clone())
            .collect();
        assert_eq!(outcomes, [json!("crashed"), json!("ok")]);
        let again = log_of(&fixture.project_dir)
            .iter()
            .filter(|run| text(run, "stdin").contains(&format!("running tick {id}.")))
            .count();
        assert_eq!(again, 2);
        assert_eq!(
            format!("{}{}", first.stderr(), second.stderr())
                .split(&format!("tick {id} ok"))
                .count(),
            2
        );
        assert!(
            fs::read_to_string(fixture.project_dir.join("fake-harness.log"))
                .expect("log")
                .contains("reply done")
        );
    });
}

// it: creates one report event per ok tick of a slack agent with text, and none otherwise
#[test]
fn creates_one_report_event_per_ok_tick_of_a_slack_agent_with_text() {
    run(async {
        let fleet_dir = write_fleet(FleetFixture {
            toml: Some(format!(
                "timezone = \"{PARIS}\"\n[binaries]\nnode = \"{0}\"\nherdr = \"{0}\"\nclaude = \"{0}\"\n",
                platform::node_path().display()
            )),
            agents: files(&[
                (
                    "alpha.md",
                    &common::agent_file(
                        "harness:\n  kind: claude\nslack: true\ntriggers:\n  - id: every\n    kind: schedule\n    cron: \"0 0 1 1 *\"",
                        "reply done",
                    ),
                ),
                ("beta.md", &scheduled("reply done", "0 0 1 1 *", PLAIN)),
            ]),
            ..FleetFixture::default()
        });
        let spec = spec_of(&fleet_dir.config_dir());
        assert!(
            spec.agents
                .iter()
                .any(|agent| agent.name == "alpha" && agent.slack)
        );
        let data = temp_dir();
        let storage = Rc::new(open_storage(data.path().join("fleet.sqlite")).expect("open"));
        let ticks_of = |text: Option<String>, outcome: OneShotOutcome| {
            let storage = Rc::clone(&storage);
            let spec = spec.clone();
            let data_dir = data.path().to_path_buf();
            async move {
                let done = Rc::new(RefCell::new(0));
                let seen = Rc::clone(&done);
                let ticks = create_ticks(TicksOptions {
                    run_in_exchange: None,
                    storage,
                    fleet: spec,
                    data_dir,
                    log: Rc::new(|_| {}),
                    on_fatal: Rc::new(|_| {}),
                    run_one_shot: Rc::new(move |_| {
                        *seen.borrow_mut() += 1;
                        let text = text.clone();
                        Box::pin(async move {
                            Ok(DaemonOneShotResult::Done {
                                result: OneShotResult {
                                    outcome,
                                    exit_code: Some(0),
                                    text,
                                    usage: None,
                                    error: None,
                                },
                                session_id: None,
                            })
                        })
                    }),
                    timeout_ms: None,
                    now: None,
                    intake: None,
                });
                ticks.start();
                wait_for(|| *done.borrow() > 0, WAIT).await;
                ticks.stop().await;
            }
        };
        let reports = || {
            raw(
                data.path(),
                "SELECT subject, body, closed_at, thread FROM owner_events WHERE kind = 'report'",
                &[],
            )
        };
        let admit = |agent: &str| {
            storage
                .advance_schedule(agent, "every", &ago(0), Some(&open_tick(agent)))
                .expect("advance");
        };
        admit("beta");
        ticks_of(Some("beta says hi".into()), OneShotOutcome::Ok).await;
        assert!(reports().is_empty());
        admit("alpha");
        ticks_of(None, OneShotOutcome::Ok).await;
        assert!(reports().is_empty());
        storage
            .advance_schedule(
                "alpha",
                "every",
                &ago(0),
                Some(&NewTick {
                    id: "tick:alpha:every:2".into(),
                    slot: "2".into(),
                    ..open_tick("alpha")
                }),
            )
            .expect("advance");
        ticks_of(Some("failed".into()), OneShotOutcome::Error).await;
        assert!(reports().is_empty());
        storage
            .advance_schedule(
                "alpha",
                "every",
                &ago(0),
                Some(&NewTick {
                    id: "tick:alpha:every:3".into(),
                    slot: "3".into(),
                    ..open_tick("alpha")
                }),
            )
            .expect("advance");
        ticks_of(Some("x".repeat(3500)), OneShotOutcome::Ok).await;
        let found = reports();
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0]["subject"], "tick:alpha:every:3");
        assert!(found[0]["closed_at"].is_string());
        assert!(found[0]["thread"].is_null());
        let body: Value =
            serde_json::from_str(found[0]["body"].as_str().expect("body")).expect("json");
        assert_eq!(body["agent"], "alpha");
        assert_eq!(body["trigger"], "every");
        assert_eq!(body["text"].as_str().expect("text").len(), 3000);
        let again = json!({"agent": "alpha", "trigger": "every", "text": "again"});
        assert!(
            !storage
                .record_report("r2", "tick:alpha:every:3", &again, &ago(0))
                .expect("again")
        );
        assert_eq!(reports().len(), 1);
        storage
            .advance_schedule(
                "alpha",
                "every",
                &ago(0),
                Some(&NewTick {
                    id: "tick:alpha:every:4".into(),
                    slot: "4".into(),
                    ..open_tick("alpha")
                }),
            )
            .expect("advance");
        let pat = format!("ghp_{}", "a".repeat(30));
        ticks_of(
            Some(format!("{} {pat} tail", "y".repeat(2980))),
            OneShotOutcome::Ok,
        )
        .await;
        let found = reports();
        let cut = found
            .iter()
            .find(|row| row["subject"] == "tick:alpha:every:4")
            .expect("second report");
        let body: Value = serde_json::from_str(cut["body"].as_str().expect("body")).expect("json");
        let text = body["text"].as_str().expect("text");
        assert!(!text.contains("ghp_"), "{text}");
        assert!(text.contains("[redacted]"), "{text}");
        storage.close().expect("close");
    });
}

// it: wakes a specialist on a red PR of its repo through the daemon's one-shot path
#[test]
fn wakes_a_specialist_on_a_red_pr_of_its_repo_through_the_daemon() {
    run(async {
        let fixture = fleet(&[(
            "acmeco.md",
            common::agent_file(
                "harness:\n  kind: claude\nallow: [\"Bash(fleet status:*)\"]\nspecialist:\n  repos: [acme/server]\n  routing: Backend",
                "reply done",
            ),
        )]);
        seed(&fixture.data_dir, |storage| {
            storage
                .apply_events(
                    &fleet::storage::db::EventChanges {
                        events: vec![fleet::storage::db::NewEvent {
                            kind: fleet::storage::db::EventKind::Red,
                            subject: "acme/server#7".into(),
                            body: json!({ "repo": "acme/server", "number": 7, "checks": ["build"] }),
                            thread: None,
                        }],
                        ..Default::default()
                    },
                    &ago(1),
                )
                .expect("event");
        });
        let (daemon, lines) = start(&fixture, None).await;
        let ok = regex::Regex::new(r"^tick tick:acmeco:events:\S+ ok$").expect("pattern");
        wait_for(|| lines.borrow().iter().any(|line| ok.is_match(line)), WAIT).await;
        daemon.stop().await.expect("stop");
        let runs = log_of(&fixture.data_dir.join("agents").join("acmeco"));
        assert_eq!(runs.len(), 1);
        let prompt = text(&runs[0], "stdin");
        assert!(prompt.contains("\"subject\":\"acme/server#7\""), "{prompt}");
        assert!(prompt.contains("\"checks\":[\"build\"]"), "{prompt}");
    });
}
