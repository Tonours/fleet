//! Replays scripted days on a stopped clock, once with a sweep every minute and nothing else
//! (the reference) and once with `start`, then compares what the owner was shown.

mod common;
#[path = "common/fake_runtime.rs"]
mod fake_runtime;

use common::database::open_storage;
use common::support::run;
use common::temp_dir;
use fake_runtime::FakeRuntime;
use fleet::daemon::interruptions::{Interruptions, InterruptionsOptions, create_interruptions};
use fleet::daemon::panes::PaneStatus;
use fleet::runtime::AgentStatus;
use fleet::storage::db::{
    EventChanges, EventKind, NewEvent, NewQuestion, NewThread, PaneFields, QuestionFrom, Storage,
};
use fleet::time::{iso_string, parse_ms};
use serde_json::json;
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;
use tempfile::TempDir;
use tokio::time::{Instant, sleep, sleep_until};

const MINUTE: u64 = 60;
/// The longest a PR event may wait while the notifier works; the clock rounds up.
const PROMPT_MS: i64 = 2_100;
/// Twelve places of the minute timer against the script, in seconds.
fn phases() -> impl Iterator<Item = u64> {
    (0..MINUTE).step_by(5)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    MinuteTimer,
    Started,
}

#[derive(Clone)]
enum Step {
    /// One commit of the PR watch: kind, PR number and thread of each event.
    Prs(Vec<(EventKind, i64, Option<&'static str>)>),
    /// Closes every open event of a PR.
    Close(i64),
    Escalate(&'static str, &'static str),
    Withdraw(&'static str),
    Pane(AgentStatus),
    Quiet(bool),
    /// Seconds one notification takes, and the error it ends with.
    Notifier(u64, Option<&'static str>),
}

struct Day {
    storage: Rc<Storage>,
    runtime: Rc<FakeRuntime>,
    pane: Rc<Cell<AgentStatus>>,
    lines: Rc<RefCell<Vec<String>>>,
    interruptions: Rc<Interruptions>,
    epoch: Instant,
    path: PathBuf,
    _dir: TempDir,
}

fn base() -> i64 {
    parse_ms("2026-10-17T08:00:00.000Z").expect("time")
}

fn clock(epoch: Instant) -> i64 {
    base() + i64::try_from(epoch.elapsed().as_millis()).expect("elapsed")
}

fn day() -> Day {
    let dir = temp_dir();
    let path = dir.path().join("fleet.sqlite");
    let storage = Rc::new(open_storage(&path).expect("open"));
    let (run, _) = storage.begin_run(1).expect("run");
    for id in ["api", "web"] {
        storage
            .record_thread(&NewThread {
                id: id.to_string(),
                project: "p1".to_string(),
                slug: id.to_string(),
                repo: Some("/r".to_string()),
                dir: format!("/d/{id}"),
                task: "t".to_string(),
                created_by: "owner".to_string(),
                kind: None,
                parent: None,
                model: None,
                effort: None,
                harness: None,
                profile: None,
                done_when: None,
            })
            .expect("thread");
    }
    storage
        .begin_session(
            "pane",
            run.id,
            "claude",
            Some(&PaneFields {
                agent_name: "pane".to_string(),
                cwd: "/tmp".to_string(),
                thread: None,
            }),
            Some("chief"),
            None,
            None,
        )
        .expect("session");
    let runtime = Rc::new(FakeRuntime::new());
    let pane = Rc::new(Cell::new(AgentStatus::Working));
    let lines = Rc::new(RefCell::new(Vec::new()));
    let epoch = Instant::now();
    let interruptions = watch(&storage, &runtime, &pane, &lines, epoch);
    Day {
        storage,
        runtime,
        pane,
        lines,
        interruptions,
        epoch,
        path,
        _dir: dir,
    }
}

fn watch(
    storage: &Rc<Storage>,
    runtime: &Rc<FakeRuntime>,
    pane: &Rc<Cell<AgentStatus>>,
    lines: &Rc<RefCell<Vec<String>>>,
    epoch: Instant,
) -> Rc<Interruptions> {
    let (pane, lines) = (Rc::clone(pane), Rc::clone(lines));
    create_interruptions(InterruptionsOptions {
        storage: Rc::clone(storage),
        herdr: runtime.clone(),
        pane_state: Rc::new(move |_: &str| {
            let status = pane.get();
            Box::pin(async move { Ok(PaneStatus::Agent(status)) })
        }),
        log: Rc::new(move |line| lines.borrow_mut().push(line.to_string())),
        on_fatal: Rc::new(|error| panic!("fatal: {}", error.message())),
        sweep_ms: None,
        now: Some(Rc::new(move || clock(epoch))),
        spend: None,
        has_interlocutor: false,
    })
}

impl Day {
    fn begin(&self, mode: Mode) {
        match mode {
            Mode::Started => self.interruptions.start(),
            Mode::MinuteTimer => {
                let interruptions = Rc::clone(&self.interruptions);
                tokio::task::spawn_local(async move {
                    loop {
                        interruptions.sweep().await;
                        sleep(Duration::from_secs(MINUTE)).await;
                    }
                });
            }
        }
    }

    fn play(&self, step: &Step) {
        let at = iso_string(clock(self.epoch));
        match step {
            Step::Prs(prs) => {
                let events = prs
                    .iter()
                    .map(|(kind, number, thread)| NewEvent {
                        kind: *kind,
                        subject: format!("o/r#{number}"),
                        body: json!({
                            "repo": "o/r",
                            "number": number,
                            "title": format!("Change {number}"),
                            "url": format!("https://github.com/o/r/pull/{number}"),
                            "reviewer": "ana",
                            "head": "abc",
                            "checks": ["test"],
                            "merged": true,
                            "items": [{"who": "ana", "text": "rename this"}],
                        }),
                        thread: thread.map(str::to_string),
                    })
                    .collect();
                self.storage
                    .apply_events(
                        &EventChanges {
                            events,
                            ..EventChanges::default()
                        },
                        &at,
                    )
                    .expect("events");
            }
            Step::Close(number) => {
                for event in self.storage.open_events().expect("open events") {
                    if event.subject == format!("o/r#{number}") {
                        self.storage
                            .close_event(&event.id, "Dismissed", &at)
                            .expect("close");
                    }
                }
            }
            Step::Escalate(id, thread) => {
                self.storage
                    .record_question(&NewQuestion {
                        id: (*id).to_string(),
                        from: QuestionFrom::Thread((*thread).to_string()),
                        project: None,
                        chain: (*id).to_string(),
                        digest: (*id).to_string(),
                        session_id: None,
                        text: format!("may I {id}?"),
                        options: Vec::new(),
                        created_at: at.clone(),
                    })
                    .expect("question");
                assert!(
                    self.storage
                        .escalate_question(id, &format!("may I {id}?"), None, &at)
                        .expect("escalate")
                );
            }
            Step::Withdraw(id) => {
                rusqlite::Connection::open(&self.path)
                    .expect("open")
                    .execute(
                        "UPDATE questions SET status = 'withdrawn' WHERE id = ?",
                        [id],
                    )
                    .expect("withdraw");
            }
            Step::Pane(status) => self.pane.set(*status),
            Step::Quiet(quiet) => self.storage.set_desktop_quiet(*quiet).expect("quiet"),
            Step::Notifier(seconds, error) => self
                .runtime
                .set_notifier(Duration::from_secs(*seconds), *error),
        }
    }

    fn shown(&self) -> Vec<(String, String)> {
        let mut shown = self.runtime.notifications();
        shown.sort();
        shown
    }

    fn shown_at(&self, key: &str) -> String {
        rusqlite::Connection::open(&self.path)
            .expect("open")
            .query_row("SELECT at FROM interruptions WHERE key = ?", [key], |row| {
                row.get(0)
            })
            .expect("shown")
    }

    /// Milliseconds from each stored PR event to its recorded notification.
    fn waits(&self) -> Vec<i64> {
        let db = rusqlite::Connection::open(&self.path).expect("open");
        let mut rows = db
            .prepare(
                "SELECT e.created_at, i.at FROM owner_events e JOIN interruptions i ON i.key = 'event:' || e.id
                 WHERE e.kind IN ('approved', 'ready', 'feedback', 'red', 'conflict', 'ended')",
            )
            .expect("prepare");
        rows.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .expect("waits")
            .map(|row: rusqlite::Result<(String, String)>| {
                let (created, shown) = row.expect("row");
                parse_ms(&shown).expect("shown") - parse_ms(&created).expect("created")
            })
            .collect()
    }
}

/// Plays `script` (seconds from the first sweep) with the first sweep `phase` seconds before
/// the first minute mark, then lets three more minutes pass.
async fn replay(mode: Mode, phase: u64, script: &[(u64, Step)]) -> Day {
    let day = day();
    day.begin(mode);
    let mut last = 0;
    for (second, step) in script {
        last = *second;
        sleep_until(day.epoch + Duration::from_secs(phase + second)).await;
        day.play(step);
    }
    sleep_until(day.epoch + Duration::from_secs(phase + last + 3 * MINUTE)).await;
    day.interruptions.stop().await;
    day
}

async fn both(phase: u64, script: &[(u64, Step)]) -> (Day, Day) {
    let timer = replay(Mode::MinuteTimer, phase, script).await;
    (timer, replay(Mode::Started, phase, script).await)
}

fn frozen(future: impl Future<Output = ()>) {
    run(async {
        tokio::time::pause();
        future.await;
    });
}

fn pr(kind: EventKind, number: i64) -> (EventKind, i64, Option<&'static str>) {
    (kind, number, None)
}

fn ordinary_day() -> Vec<(u64, Step)> {
    use EventKind::{Approved, Conflict, Ended, Feedback, Ready, Red};
    let on = |kind, number| (kind, number, Some("api"));
    vec![
        (70, Step::Prs(vec![pr(Ready, 1)])),
        (
            192,
            Step::Prs(vec![pr(Red, 2), pr(Feedback, 2), pr(Conflict, 2)]),
        ),
        (200, Step::Pane(AgentStatus::Blocked)),
        (
            314,
            Step::Prs(vec![pr(Red, 3), pr(Ready, 4), pr(Feedback, 5)]),
        ),
        (400, Step::Escalate("merge", "web")),
        (410, Step::Escalate("deploy", "web")),
        (431, Step::Withdraw("deploy")),
        (436, Step::Prs(vec![on(Red, 6), on(Feedback, 7)])),
        (520, Step::Pane(AgentStatus::Working)),
        (558, Step::Prs(vec![pr(Ended, 1), pr(Approved, 4)])),
        (600, Step::Quiet(true)),
        (680, Step::Prs(vec![pr(Ready, 8)])),
        (790, Step::Quiet(false)),
        (802, Step::Prs(vec![pr(Ended, 2), pr(Ended, 3)])),
        (924, Step::Prs((100..200).map(|n| pr(Ready, n)).collect())),
        (1046, Step::Prs(vec![pr(Feedback, 1), pr(Conflict, 100)])),
        (1050, Step::Escalate("release", "web")),
    ]
}

#[test]
fn a_day_shows_the_same_notifications_as_the_minute_timer_and_pr_events_within_seconds() {
    frozen(async {
        let script = ordinary_day();
        let (mut before, mut after) = (Vec::new(), Vec::new());
        for phase in phases() {
            let (timer, started) = both(phase, &script).await;
            assert_eq!(started.shown(), timer.shown(), "phase {phase}");
            let mut distinct = started.shown();
            distinct.dedup();
            assert_eq!(distinct, started.shown(), "phase {phase}: shown twice");
            println!(
                "phase {phase}: {} before, {} after",
                timer.shown().len(),
                started.shown().len()
            );
            before.extend(timer.waits());
            after.extend(started.waits());
        }
        for (name, waits) in [("before", &mut before), ("after", &mut after)] {
            waits.sort_unstable();
            println!(
                "{name}: n {} p50 {} ms p95 {} ms",
                waits.len(),
                waits[waits.len() / 2],
                waits[waits.len() * 95 / 100]
            );
        }
        let held = after.iter().filter(|wait| **wait > PROMPT_MS).count();
        assert_eq!(
            held,
            phases().count(),
            "only the event stored under silence waits"
        );
    });
}

#[test]
fn an_event_closed_before_the_wake_is_shown_only_when_the_timer_shows_it() {
    frozen(async {
        let script = [
            (70, Step::Prs(vec![pr(EventKind::Red, 1)])),
            (71, Step::Close(1)),
        ];
        let mut shown = 0;
        for phase in phases() {
            let (timer, started) = both(phase, &script).await;
            assert_eq!(started.shown(), timer.shown(), "phase {phase}");
            shown += started.shown().len();
        }
        println!(
            "closed after 1 s: shown {shown} times in {} days",
            phases().count()
        );
    });
}

/// What the minute hid or merged by chance, the wake shows: at most what the owner already gets
/// when the timer falls between the two moments.
#[test]
fn the_two_costs_of_the_wake_stay_within_the_worst_minute_of_the_timer() {
    frozen(async {
        let event = |step| {
            [
                (70, Step::Prs(vec![(EventKind::Red, 1, Some("api"))])),
                step,
            ]
        };
        for (name, script) in [
            ("closed after 20 s", event((90, Step::Close(1)))),
            (
                "question of its thread after 20 s",
                event((90, Step::Escalate("merge", "api"))),
            ),
        ] {
            let (mut before, mut after) = (Vec::new(), Vec::new());
            for phase in phases() {
                let (timer, started) = both(phase, &script).await;
                before.push(timer.shown().len());
                after.push(started.shown().len());
            }
            println!(
                "{name}: {} before, {} after, in {} days",
                before.iter().sum::<usize>(),
                after.iter().sum::<usize>(),
                phases().count()
            );
            assert!(after.iter().max() <= before.iter().max());
        }
    });
}

#[test]
fn a_failing_notifier_is_tried_once_more_then_only_by_the_timer() {
    frozen(async {
        let mut script = vec![(65, Step::Notifier(0, Some("down")))];
        for poll in 0..5_u64 {
            let number = i64::try_from(poll).expect("number") + 1;
            script.push((
                70 + 122 * poll,
                Step::Prs(vec![pr(EventKind::Ready, number)]),
            ));
        }
        script.push((700, Step::Notifier(0, None)));
        for phase in [0, 20, 40] {
            let (timer, started) = both(phase, &script).await;
            assert_eq!(started.shown(), timer.shown());
            assert_eq!(started.shown().len(), 5);
            assert_eq!(
                started.runtime.notify_attempts(),
                timer.runtime.notify_attempts() + 1
            );
            let lines = started.lines.borrow().len();
            assert_eq!(lines, timer.lines.borrow().len() + 1);
        }
    });
}

#[test]
fn a_slow_notifier_never_overlaps_and_shows_each_event_once() {
    frozen(async {
        let script = [
            (60, Step::Notifier(3, None)),
            (
                70,
                Step::Prs((1..=20).map(|n| pr(EventKind::Ready, n)).collect()),
            ),
            (75, Step::Prs(vec![pr(EventKind::Red, 50)])),
        ];
        let (timer, started) = both(30, &script).await;
        assert_eq!(started.shown(), timer.shown());
        assert_eq!(started.runtime.notify_attempts(), 21);
    });
}

#[test]
fn a_constant_flow_of_pr_events_never_delays_the_timer() {
    frozen(async {
        let mut script: Vec<(u64, Step)> = (1..=200)
            .map(|second| {
                let number = i64::try_from(second).expect("number");
                (second, Step::Prs(vec![pr(EventKind::Ready, number)]))
            })
            .collect();
        script.insert(65, (65, Step::Escalate("merge", "web")));
        let (timer, started) = both(0, &script).await;
        assert_eq!(started.shown(), timer.shown());
        assert_eq!(
            started.shown_at("question:merge"),
            timer.shown_at("question:merge")
        );
    });
}

#[test]
fn a_restart_between_the_event_and_its_notification_shows_it_once() {
    frozen(async {
        let day = day();
        day.begin(Mode::Started);
        sleep(Duration::from_secs(70)).await;
        day.play(&Step::Prs(vec![pr(EventKind::Ready, 1)]));
        sleep(Duration::from_secs(1)).await;
        day.interruptions.stop().await;
        assert_eq!(day.shown().len(), 0);
        let reopened = Rc::new(open_storage(&day.path).expect("reopen"));
        let next = watch(&reopened, &day.runtime, &day.pane, &day.lines, day.epoch);
        next.start();
        sleep(Duration::from_secs(150)).await;
        next.stop().await;
        assert_eq!(day.shown().len(), 1);
    });
}

#[test]
fn a_wake_leaves_pane_tracking_and_questions_to_the_timer() {
    frozen(async {
        let day = day();
        day.begin(Mode::Started);
        sleep(Duration::from_secs(5)).await;
        day.play(&Step::Pane(AgentStatus::Blocked));
        day.play(&Step::Escalate("merge", "web"));
        day.play(&Step::Prs(vec![pr(EventKind::Ready, 1)]));
        sleep(Duration::from_secs(10)).await;
        assert_eq!(day.shown().len(), 1);
        assert_eq!(day.interruptions.blocked_since("pane"), None);
        sleep(Duration::from_secs(50)).await;
        assert_eq!(day.shown().len(), 2);
        assert!(day.interruptions.blocked_since("pane").is_some());
        day.interruptions.stop().await;
    });
}
