//! Port of `test/breaker.test.ts`. The `Proxy` that makes `recordQuestion` throw has
//! no Rust counterpart (`Storage` is a concrete type); a trigger on the
//! `questions` table aborts the insert instead.

mod common;
#[path = "common/fixtures.rs"]
mod fixtures;
#[path = "common/platform.rs"]
mod platform;
#[path = "common/sessions.rs"]
mod sessions;

use common::database::open_storage;
use common::support::{call, run};
use common::{Fleet, FleetFixture, agent_file, files, project_file, temp_dir, write_fleet};
use fixtures::{MINUTE, ago, spec_of, subset};
use fleet::daemon::daemon::{DaemonOneShotResult, start_daemon};
use fleet::daemon::ticks::{Ticks, TicksOptions, create_ticks};
use fleet::harness::run::{OneShotOutcome, OneShotResult};
use fleet::storage::db::{
    NewTick, QuestionAnswer, RunEnd, RunRecord, SessionEnd, SessionOutcome, Storage, TickOutcome,
};
use fleet::time::now_ms;
use platform::{install_fake_harness, wait_for};
use regex::Regex;
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;
use tempfile::TempDir;

const WAIT: u64 = 20_000;

fn iso_now() -> String {
    fleet::time::iso_string(now_ms())
}

struct Config {
    fleet: Fleet,
    _dirs: (TempDir, TempDir),
}

fn config_dir(triggers: &[&str]) -> Config {
    let harness_dir = temp_dir();
    let fake = install_fake_harness(harness_dir.path());
    let project = temp_dir();
    let triggers_text: Vec<String> = triggers
        .iter()
        .map(|id| format!("  - id: {id}\n    kind: schedule\n    cron: \"* * * * *\""))
        .collect();
    let fleet = write_fleet(FleetFixture {
        toml: Some(format!(
            "timezone = \"UTC\"\n[binaries]\nnode = \"{}\"\nherdr = \"{}\"\nclaude = \"{}\"\n",
            platform::node_path().display(),
            fake.display(),
            fake.display()
        )),
        agents: files(&[(
            "alpha.md",
            &agent_file(
                &format!(
                    "harness:\n  kind: claude\nproject: p1\ntriggers:\n{}",
                    triggers_text.join("\n")
                ),
                "reply done",
            ),
        )]),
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
    Config {
        fleet,
        _dirs: (harness_dir, project),
    }
}

#[derive(Clone, Copy)]
enum Ending {
    Open,
    Ended {
        outcome: TickOutcome,
        exit_code: Option<i64>,
    },
}

fn failure(exit_code: Option<i64>) -> Ending {
    Ending::Ended {
        outcome: TickOutcome::Error,
        exit_code,
    }
}

fn fail1() -> Ending {
    failure(Some(1))
}

fn ended(outcome: TickOutcome, exit_code: Option<i64>) -> Ending {
    Ending::Ended { outcome, exit_code }
}

thread_local! {
    static SEEDED: Cell<i64> = const { Cell::new(0) };
}

fn seed_tick(
    storage: &Storage,
    run: &RunRecord,
    trigger: &str,
    ending: Ending,
    admitted_at: &str,
) -> String {
    let seeded = SEEDED.with(|cell| {
        cell.set(cell.get() + 1);
        cell.get()
    });
    let id = format!("tick:alpha:{trigger}:seed-{seeded}");
    storage
        .advance_schedule(
            "alpha",
            trigger,
            admitted_at,
            Some(&NewTick {
                id: id.clone(),
                agent: "alpha".into(),
                trigger: trigger.into(),
                slot: format!("seed-{seeded}"),
                admitted_at: admitted_at.into(),
            }),
        )
        .expect("advance");
    let Ending::Ended { outcome, exit_code } = ending else {
        return id;
    };
    let mut session_id = None;
    if exit_code.is_some() {
        let session = format!("session-{seeded}");
        storage
            .begin_session(&session, run.id, "claude", None, Some("alpha"), None, None)
            .expect("session");
        storage
            .end_session(
                &session,
                &SessionEnd {
                    outcome: SessionOutcome::parse(outcome.as_str()).expect("outcome"),
                    exit_code,
                    tokens: None,
                },
            )
            .expect("end session");
        session_id = Some(session);
    }
    storage
        .end_tick(&id, outcome, session_id.as_deref(), admitted_at)
        .expect("end tick");
    id
}

struct Harness {
    storage: Rc<Storage>,
    run: RunRecord,
    lines: Rc<RefCell<Vec<String>>>,
    fatal: Rc<RefCell<Vec<String>>>,
    ticks: Rc<Ticks>,
    dir: TempDir,
    _config: Config,
}

struct HarnessOptions {
    triggers: Vec<&'static str>,
    result: Rc<dyn Fn() -> Ending>,
}

impl Default for HarnessOptions {
    fn default() -> Self {
        Self {
            triggers: vec!["brief"],
            result: Rc::new(fail1),
        }
    }
}

fn harness(endings: &[Ending], options: HarnessOptions) -> Harness {
    let dir = temp_dir();
    let storage = Rc::new(open_storage(dir.path().join("fleet.sqlite")).expect("open"));
    let (run, _) = storage.begin_run(1).expect("run");
    let lines = Rc::new(RefCell::new(Vec::new()));
    let fatal = Rc::new(RefCell::new(Vec::new()));
    let config = config_dir(&options.triggers);
    let calls = Rc::new(Cell::new(0_i64));
    let answer = Rc::clone(&options.result);
    let shot_storage = Rc::clone(&storage);
    let run_id = run.id;
    let log_sink = Rc::clone(&lines);
    let fatal_sink = Rc::clone(&fatal);
    let ticks = create_ticks(TicksOptions {
        run_in_exchange: None,
        storage: Rc::clone(&storage),
        fleet: spec_of(&config.fleet.config_dir()),
        data_dir: temp_dir().keep(),
        log: Rc::new(move |line| log_sink.borrow_mut().push(line.to_string())),
        on_fatal: Rc::new(move |error| fatal_sink.borrow_mut().push(error.message().to_string())),
        run_one_shot: Rc::new(move |_| {
            let ending = answer();
            let shot_storage = Rc::clone(&shot_storage);
            let calls = Rc::clone(&calls);
            Box::pin(async move {
                let Ending::Ended { outcome, exit_code } = ending else {
                    return Ok(DaemonOneShotResult::Paused);
                };
                calls.set(calls.get() + 1);
                let session_id = format!("run-{}-{}", calls.get(), now_ms());
                shot_storage
                    .begin_session(
                        &session_id,
                        run_id,
                        "claude",
                        None,
                        Some("alpha"),
                        None,
                        None,
                    )
                    .expect("session");
                shot_storage
                    .end_session(
                        &session_id,
                        &SessionEnd {
                            outcome: SessionOutcome::parse(outcome.as_str()).expect("outcome"),
                            exit_code,
                            tokens: None,
                        },
                    )
                    .expect("end session");
                let one_shot = match outcome {
                    TickOutcome::Ok => OneShotOutcome::Ok,
                    TickOutcome::Error => OneShotOutcome::Error,
                    TickOutcome::Timeout => OneShotOutcome::Timeout,
                    TickOutcome::SpawnFailed => OneShotOutcome::SpawnFailed,
                    TickOutcome::OutputTooLarge => OneShotOutcome::OutputTooLarge,
                };
                Ok(DaemonOneShotResult::Done {
                    result: OneShotResult {
                        outcome: one_shot,
                        exit_code: exit_code.map(|code| code as i32),
                        text: (outcome == TickOutcome::Ok).then(|| "done".to_string()),
                        usage: None,
                        error: None,
                    },
                    session_id: Some(session_id),
                })
            })
        }),
        timeout_ms: None,
        now: None,
        intake: None,
    });
    let built = Harness {
        storage,
        run,
        lines,
        fatal,
        ticks,
        dir,
        _config: config,
    };
    built.history("brief", endings, 60);
    for trigger in &options.triggers {
        built
            .storage
            .advance_schedule("alpha", trigger, &iso_now(), None)
            .expect("advance");
    }
    built
}

impl Harness {
    fn history(&self, trigger: &str, list: &[Ending], from: i64) -> Vec<String> {
        list.iter()
            .enumerate()
            .map(|(index, ending)| {
                seed_tick(
                    &self.storage,
                    &self.run,
                    trigger,
                    *ending,
                    &ago(from - index as i64),
                )
            })
            .collect()
    }

    fn rewind(&self, trigger: &str) {
        self.storage
            .advance_schedule("alpha", trigger, &ago(2), None)
            .expect("rewind");
    }

    fn breaker_questions(&self) -> Vec<Value> {
        self.storage
            .questions_from("alpha", 100)
            .expect("questions")
            .into_iter()
            .filter(|question| question.text.contains(" attempts on "))
            .map(|question| serde_json::to_value(question).expect("json"))
            .collect()
    }

    fn evaluate(&self) {
        self.ticks.evaluate().expect("evaluate");
    }

    fn lines(&self) -> Vec<String> {
        self.lines.borrow().clone()
    }

    fn has_line(&self, line: &str) -> bool {
        self.lines
            .borrow()
            .iter()
            .any(|candidate| candidate == line)
    }

    fn count_matching(&self, pattern: &Regex) -> usize {
        self.lines
            .borrow()
            .iter()
            .filter(|line| pattern.is_match(line))
            .count()
    }
}

fn tripped(lines: &[String]) -> Vec<String> {
    lines
        .iter()
        .filter(|line| line.starts_with("breaker alpha brief tripped"))
        .cloned()
        .collect()
}

/// `beforeEach`: do not start a test within five seconds of a minute change.
async fn settle_minute() {
    let into = now_ms() % MINUTE;
    if into > MINUTE - 5_000 {
        tokio::time::sleep(Duration::from_millis((MINUTE - into + 100) as u64)).await;
    }
}

fn pattern(text: &str) -> Regex {
    Regex::new(text).expect("pattern")
}

// it: trips after five ticks of one trigger ending in the same failure, and asks the owner once
#[test]
fn trips_after_five_ticks_of_one_trigger_ending_in_the_same_failure_and_asks_the_owner_once() {
    run(async {
        settle_minute().await;
        let h = harness(
            &[fail1(), fail1(), fail1(), fail1(), Ending::Open],
            HarnessOptions::default(),
        );
        h.ticks.start();
        wait_for(|| tripped(&h.lines()).len() == 1, WAIT).await;
        let questions = h.breaker_questions();
        assert_eq!(questions.len(), 1);
        let question = &questions[0];
        subset(
            question,
            &json!({
                "from": {"agent": "alpha"},
                "project": "p1",
                "text": "5 attempts on alpha brief without progress (last: error (exit 1)), continue?",
                "options": [
                    {"key": "continue", "label": "Continue"},
                    {"key": "stop", "label": "Stop"},
                ],
                "status": "open",
                "answer": null,
            }),
        );
        assert_eq!(
            tripped(&h.lines()),
            [format!(
                "breaker alpha brief tripped after 5 ticks ending error (exit 1): question {}",
                question["id"].as_str().expect("id")
            )]
        );
        h.rewind("brief");
        h.evaluate();
        h.evaluate();
        assert_eq!(h.breaker_questions().len(), 1);
        assert_eq!(tripped(&h.lines()).len(), 1);
        h.ticks.stop().await;
        assert!(h.fatal.borrow().is_empty());
    });
}

// it: counts progress: an ok, a different failure, an exit code change or an open tick keeps it closed
#[test]
fn counts_progress_an_ok_a_different_failure_an_exit_code_change_or_an_open_tick_keeps_it_closed() {
    run(async {
        settle_minute().await;
        let four = [fail1(), fail1(), fail1(), fail1()];
        let cases: Vec<Vec<Ending>> = vec![
            [&four[..], &[ended(TickOutcome::Ok, Some(0))]].concat(),
            [&four[..], &[ended(TickOutcome::Timeout, None)]].concat(),
            [&four[..], &[failure(Some(2))]].concat(),
            [&four[..], &[failure(None)]].concat(),
            vec![
                fail1(),
                fail1(),
                ended(TickOutcome::Ok, Some(0)),
                four[2],
                four[3],
            ],
            [&four[..], &[Ending::Open]].concat(),
        ];
        for endings in cases {
            let h = harness(
                &endings,
                HarnessOptions {
                    result: Rc::new(|| Ending::Open),
                    ..HarnessOptions::default()
                },
            );
            h.ticks.start();
            h.ticks.stop().await;
            assert!(h.breaker_questions().is_empty());
            assert!(h.lines().iter().all(|line| !line.starts_with("breaker ")));
        }
        let five = harness(
            &[&four[..], &[fail1()]].concat(),
            HarnessOptions {
                result: Rc::new(|| Ending::Open),
                ..HarnessOptions::default()
            },
        );
        five.ticks.start();
        five.ticks.stop().await;
        assert_eq!(five.breaker_questions().len(), 1);
        let timeouts = harness(
            &[ended(TickOutcome::Timeout, None); 5],
            HarnessOptions {
                result: Rc::new(|| Ending::Open),
                ..HarnessOptions::default()
            },
        );
        timeouts.ticks.start();
        timeouts.ticks.stop().await;
        let texts: Vec<String> = timeouts
            .breaker_questions()
            .iter()
            .map(|question| question["text"].as_str().expect("text").to_string())
            .collect();
        assert_eq!(
            texts,
            ["5 attempts on alpha brief without progress (last: timeout), continue?"]
        );
    });
}

// it: skips the stopped trigger's slots, admits its other triggers, and still runs a tick admitted before the trip without a second question
#[test]
fn skips_the_stopped_triggers_slots_admits_its_other_triggers_and_still_runs_a_tick_admitted_before_the_trip_without_a_second_question()
 {
    run(async {
        settle_minute().await;
        let h = harness(
            &[],
            HarnessOptions {
                triggers: vec!["brief", "other"],
                result: Rc::new(fail1),
            },
        );
        let before = h.history("brief", &[Ending::Open], 90).remove(0);
        h.history("brief", &[fail1(), fail1(), fail1(), fail1(), fail1()], 60);
        h.rewind("brief");
        h.rewind("other");
        let started = iso_now();
        h.ticks.start();
        wait_for(|| h.has_line(&format!("tick {before} error")), WAIT).await;
        let other_error = pattern(r"^tick tick:alpha:other:\S+ error$");
        wait_for(|| h.count_matching(&other_error) > 0, WAIT).await;
        h.ticks.stop().await;
        assert_eq!(tripped(&h.lines()).len(), 1);
        assert_eq!(h.breaker_questions().len(), 1);
        let skipped: Vec<String> = h
            .lines()
            .into_iter()
            .filter(|line| line.ends_with("skipped: breaker open"))
            .collect();
        assert_eq!(skipped.len(), 1);
        assert!(
            pattern(r"^tick tick:alpha:brief:\S+ skipped: breaker open$").is_match(&skipped[0])
        );
        assert_eq!(
            h.count_matching(&pattern(r"^tick tick:alpha:brief:\S+ admitted$")),
            0
        );
        assert_eq!(
            h.count_matching(&pattern(r"^tick tick:alpha:other:\S+ admitted$")),
            1
        );
        let cursor = h
            .storage
            .schedule_cursor("alpha", "brief")
            .expect("cursor")
            .unwrap_or_default();
        assert!(cursor >= started);
        assert!(h.storage.open_ticks().expect("open").is_empty());
    });
}

fn question_id(question: &Value) -> String {
    question["id"].as_str().expect("id").to_string()
}

// it: resets on continue: only later ticks count, the next slot is admitted, five more failures ask again, and stop keeps it stopped
#[test]
fn resets_on_continue_only_later_ticks_count_the_next_slot_is_admitted_five_more_failures_ask_again_and_stop_keeps_it_stopped()
 {
    run(async {
        settle_minute().await;
        let h = harness(
            &[fail1(), fail1(), fail1(), fail1(), fail1()],
            HarnessOptions::default(),
        );
        h.ticks.start();
        wait_for(|| tripped(&h.lines()).len() == 1, WAIT).await;
        let first = h.breaker_questions().remove(0);
        h.storage
            .answer_question(
                &question_id(&first),
                &QuestionAnswer {
                    key: Some("continue".into()),
                    text: None,
                    at: ago(10),
                },
            )
            .expect("answer");
        h.history("brief", &[fail1(), fail1(), fail1()], 9);
        h.rewind("brief");
        h.evaluate();
        let brief_error = pattern(r"^tick tick:alpha:brief:\S+ error$");
        wait_for(|| h.count_matching(&brief_error) > 0, WAIT).await;
        assert_eq!(tripped(&h.lines()).len(), 1);
        let admitted = pattern(r"^tick tick:alpha:brief:\S+ admitted$");
        assert_eq!(h.count_matching(&admitted), 1);
        h.history("brief", &[fail1()], 6);
        h.storage
            .advance_schedule("alpha", "brief", &ago(3), None)
            .expect("advance");
        h.evaluate();
        wait_for(|| tripped(&h.lines()).len() == 2, WAIT).await;
        let questions = h.breaker_questions();
        assert_eq!(questions.len(), 2);
        let second = &questions[0];
        assert_ne!(question_id(second), question_id(&first));
        h.storage
            .answer_question(
                &question_id(second),
                &QuestionAnswer {
                    key: Some("stop".into()),
                    text: None,
                    at: iso_now(),
                },
            )
            .expect("answer");
        h.rewind("brief");
        h.evaluate();
        assert!(
            h.lines()
                .last()
                .expect("line")
                .ends_with(" skipped: breaker open")
        );
        h.ticks.stop().await;
        assert_eq!(h.breaker_questions().len(), 2);
        assert!(h.fatal.borrow().is_empty());
    });
}

// it: sends a storage error of the check after a recorded outcome to the fatal path once
#[test]
fn sends_a_storage_error_of_the_check_after_a_recorded_outcome_to_the_fatal_path_once() {
    run(async {
        settle_minute().await;
        let h = harness(
            &[fail1(), fail1(), fail1(), fail1()],
            HarnessOptions::default(),
        );
        let raw = rusqlite::Connection::open(h.dir.path().join("fleet.sqlite")).expect("open");
        raw.execute_batch(
            "CREATE TRIGGER questions_full BEFORE INSERT ON questions BEGIN SELECT RAISE(ABORT, 'disk is full'); END",
        )
        .expect("trigger");
        h.rewind("brief");
        h.ticks.start();
        wait_for(|| h.fatal.borrow().len() == 1, WAIT).await;
        h.ticks.stop().await;
        assert!(h.fatal.borrow()[0].starts_with("storage: "));
        assert_eq!(
            h.count_matching(&pattern(r"^tick tick:alpha:brief:\S+ error$")),
            1
        );
        assert!(h.breaker_questions().is_empty());
    });
}

// it: keeps it stopped on an answer with only a text
#[test]
fn keeps_it_stopped_on_an_answer_with_only_a_text() {
    run(async {
        settle_minute().await;
        let h = harness(
            &[fail1(), fail1(), fail1(), fail1(), fail1()],
            HarnessOptions::default(),
        );
        h.ticks.start();
        wait_for(|| tripped(&h.lines()).len() == 1, WAIT).await;
        let question = h.breaker_questions().remove(0);
        h.storage
            .answer_question(
                &question_id(&question),
                &QuestionAnswer {
                    key: None,
                    text: Some("look at it later".into()),
                    at: iso_now(),
                },
            )
            .expect("answer");
        h.rewind("brief");
        h.evaluate();
        h.ticks.stop().await;
        assert!(
            pattern(r"^tick tick:alpha:brief:\S+ skipped: breaker open$")
                .is_match(h.lines().last().expect("line"))
        );
        assert_eq!(
            h.count_matching(&pattern(r"^tick tick:alpha:brief:\S+ admitted$")),
            0
        );
        assert_eq!(h.breaker_questions().len(), 1);
    });
}

// it: shows the breaker question in fleet context and to the agent's sessions, and takes continue through answer-question
#[test]
fn shows_the_breaker_question_in_fleet_context_and_to_the_agents_sessions_and_takes_continue_through_answer_question()
 {
    run(async {
        let config = config_dir(&["brief"]);
        let data = temp_dir();
        let data_dir = data.path().join("data");
        {
            use std::os::unix::fs::DirBuilderExt;
            std::fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(&data_dir)
                .expect("mkdir");
        }
        let storage = open_storage(data_dir.join("fleet.sqlite")).expect("open");
        let (seed_run, _) = storage.begin_run(1).expect("run");
        for index in 0..5 {
            seed_tick(&storage, &seed_run, "brief", fail1(), &ago(60 - index));
        }
        storage
            .advance_schedule("alpha", "brief", &iso_now(), None)
            .expect("advance");
        storage
            .end_run(seed_run.id, RunEnd::Clean)
            .expect("end run");
        storage.close().expect("close");
        let lines = Rc::new(RefCell::new(Vec::<String>::new()));
        let sink = Rc::clone(&lines);
        let mut options = fleet::daemon::daemon::DaemonOptions::new(
            config.fleet.config_dir(),
            data_dir,
            common::support::panic_on_fatal(),
        );
        options.cli = Some(env!("CARGO_BIN_EXE_fleet").into());
        options.log = Some(Rc::new(move |line| {
            sink.borrow_mut().push(line.to_string())
        }));
        let daemon = start_daemon(options).await.expect("start");
        assert_eq!(tripped(&lines.borrow()).len(), 1);
        let context = call(&daemon.socket_path, json!({"method": "context"})).await;
        let listed = context["result"]["questions"]
            .as_array()
            .expect("questions");
        let texts: Vec<&str> = listed
            .iter()
            .map(|question| question["text"].as_str().expect("text"))
            .collect();
        assert_eq!(
            texts,
            ["5 attempts on alpha brief without progress (last: error (exit 1)), continue?"]
        );
        let id = listed[0]["id"].as_str().expect("id").to_string();
        let (ran, _) = sessions::session(
            &daemon,
            Some("alpha"),
            &[sessions::argv(&["fleet", "context"])],
        )
        .await;
        let seen: Vec<Value> = ran[0].json()["self"]["questions"]
            .as_array()
            .expect("questions")
            .iter()
            .map(|question| question["id"].clone())
            .collect();
        assert_eq!(seen, [json!(id)]);
        let answered = call(
            &daemon.socket_path,
            json!({"method": "answer-question", "params": {"id": id, "key": "continue"}}),
        )
        .await;
        subset(
            &answered,
            &json!({"ok": true, "result": {"status": "answered", "answer": {"key": "continue"}}}),
        );
        daemon.stop().await.expect("stop");
    });
}
