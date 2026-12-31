//! `fleet control`: the cockpit picture, its controller and its CLI entry.

#[path = "common/board_io.rs"]
mod board_io;
mod common;
#[path = "common/platform.rs"]
mod platform;

use board_io::{FakeInput, FakeOutput, call_with, fake_input, fake_output, fetch_with};
use common::support::run;
use common::temp_dir;
use fleet::board::model::Snapshot;
use fleet::board::run::{
    BoardEvent, CallFn, EventListener, FetchError, FetchFn, GatedCallFn, NOT_STARTED,
    call_daemon_gated, gated,
};
use fleet::board::style::{Part, Tone};
use fleet::cli::run::{Output, run as fleet_run};
use fleet::control::picture::{Look, Picture, Problem, Tab, View, control_picture, control_screen};
use fleet::control::run::{
    ControlOptions, RunningControl, on_local_runtime, once_text, start_control,
};
use fleet::control::series::{
    Activity, Series, SeriesError, SeriesFn, Unit, fetch_series, peak_text, spark,
};
use fleet::time::{iso_string, parse_ms};
use platform::wait_for;
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::oneshot;

const MINUTE: i64 = 60_000;
const LEAVE: &str = "\u{1b}[?2026l\u{1b}[?2004l\u{1b}[?7h\u{1b}[?25h\u{1b}[?1049l";

fn now() -> i64 {
    parse_ms("2026-10-17T10:00:00.000Z").expect("valid date")
}

fn iso(ms: i64) -> String {
    iso_string(ms)
}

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
        "daemon": {
            "pid": 1,
            "rssBytes": 48 * 1024 * 1024,
            "startedAt": iso(now() - (3 * 24 * 60 + 4 * 60 + 5) * MINUTE),
        },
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

fn needs_with(over: Value) -> Value {
    json!({ "needsYou": with(&empty()["needsYou"], over) })
}

fn question(id: &str, thread: &str, text: &str) -> Value {
    json!({
        "id": id,
        "from": { "thread": thread },
        "project": null,
        "text": text,
        "options": [],
        "status": "open",
        "createdAt": iso(now() - 4 * MINUTE),
        "answer": null,
    })
}

fn thread(id: &str, slug: &str, over: Value) -> Value {
    with(
        &json!({
            "id": id,
            "project": "p1",
            "slug": slug,
            "kind": "thread",
            "state": "working",
            "dir": format!("/p/threads/{id}"),
            "branch": null,
            "base": null,
            "error": null,
            "session": null,
            "pr": null,
            "resolution": null,
            "kept": null,
            "parent": null,
            "createdAt": iso(now() - 30 * MINUTE),
        }),
        over,
    )
}

fn incident(pr: &str, at: i64) -> Value {
    json!({ "pr": pr, "failedHead": "abcdef1234", "failedAt": iso(at), "steps": [] })
}

/// Two needs, a thread whose checks run with a wake, one whose checks failed
/// with two recovery incidents newest first, and one whose checks are unknown.
fn busy() -> Value {
    let mut snapshot = with(
        &empty(),
        needs_with(json!({
            "questions": { "items": [question("Q1", "t1", "Which base?")], "more": 0 },
            "blocked": {
                "items": [{ "session": "s9", "name": "deploy", "agent": null, "since": iso(now() - 2 * MINUTE) }],
                "more": 0,
            },
        })),
    );
    snapshot["threads"] = json!({
        "items": [
            thread("t1", "login", json!({
                "pr": { "number": 12, "state": "OPEN", "waiting": "checks running" },
                "checks": "running",
                "wake": "ci in 4m",
            })),
            thread("t2", "billing", json!({
                "pr": { "number": 14, "state": "OPEN", "waiting": "checks failed" },
                "checks": "failed",
                "ciHistory": [
                    incident("#14", now() - 60 * MINUTE),
                    incident("#13", now() - 26 * 60 * MINUTE),
                ],
            })),
            thread("t3", "search", json!({ "checks": null })),
        ],
        "more": 0,
    });
    snapshot
}

fn snap(value: &Value) -> Snapshot {
    Snapshot::from_value(value.clone()).expect("snapshot shape")
}

fn picture(snapshot: &Value, width: usize, rows: Option<usize>) -> Vec<String> {
    let snapshot = snap(snapshot);
    control_picture(&Look {
        snapshot: Some(&snapshot),
        fresh_at: now(),
        now: now(),
        problem: None,
        width,
        rows,
        activity: None,
    })
    .iter()
    .map(|row| {
        row.iter()
            .map(|part| part.text())
            .collect::<String>()
            .trim_end()
            .to_string()
    })
    .collect()
}

fn golden(name: &str, text: &str) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/control")
        .join(name);
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        std::fs::create_dir_all(path.parent().expect("parent")).expect("golden dir");
        std::fs::write(&path, text).expect("write golden");
    }
    let want = std::fs::read_to_string(&path).expect("golden file; UPDATE_GOLDEN=1 writes it");
    assert_eq!(text, want, "{name}");
}

fn once(snapshot: Value, columns: usize) -> (String, i32) {
    let local = tokio::task::LocalSet::new();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime");
    local.block_on(
        &runtime,
        once_text(
            PathBuf::from("/s"),
            Some(fetch_with(move || Ok(snapshot.clone()))),
            columns,
        ),
    )
}

#[test]
fn once_renders_the_busy_cockpit_at_80_120_and_200_columns() {
    for columns in [80, 120, 200] {
        let (text, code) = once(busy(), columns);
        assert_eq!(code, 0);
        golden(&format!("busy-{columns}.txt"), &text);
        assert!(
            text.lines().all(|line| line.chars().count() <= columns),
            "{text}"
        );
    }
    let (text, _) = once(busy(), 80);
    let header = text.lines().next().unwrap_or("");
    assert_eq!(header, "fleet control · up 3d 4h · 12:00:00 · live · you 2");
    let loops = text.split("─ Loops").nth(1).unwrap_or("");
    assert!(
        !loops.contains("search"),
        "a null checks shows nothing: {text}"
    );
}

#[test]
fn loops_show_a_null_checks_as_nothing_an_old_incident_and_one_wake() {
    let mut snapshot = busy();
    snapshot["threads"]["items"][0]["wake"] = json!("rotation in 9m");
    let rows = picture(&snapshot, 80, None);
    let loops: Vec<&String> = rows
        .iter()
        .skip_while(|row| !row.starts_with("─ Loops"))
        .collect();
    assert_eq!(
        loops.iter().map(|row| row.as_str()).collect::<Vec<_>>(),
        vec![
            format!("─ Loops {}", "─".repeat(72)).as_str(),
            "  ci       billing failed",
            "           login   running",
            "  wake     login   rotation in 9m",
            "  incident billing #14 failed 11:00",
        ]
    );
}

#[test]
fn you_lists_the_longest_waiting_first_and_threads_leave_it_out() {
    let mut snapshot = busy();
    snapshot["needsYou"]["blocked"]["items"][0]["since"] = json!(iso(now() - 90 * MINUTE));
    let rows = picture(&snapshot, 80, None);
    let you: Vec<&str> = rows
        .iter()
        .skip(2)
        .take_while(|row| !row.starts_with('─'))
        .map(String::as_str)
        .collect();
    assert_eq!(
        you,
        vec!["  deploy · Pane blocked 1h", "  login · Answer question 4m"]
    );
    let threads: Vec<&String> = rows
        .iter()
        .skip_while(|row| !row.starts_with("─ Threads"))
        .take_while(|row| !row.starts_with("─ Loops"))
        .collect();
    assert!(threads[0].starts_with("─ Threads 2 "), "{rows:?}");
    assert!(threads.iter().all(|row| !row.contains("login")), "{rows:?}");
}

#[test]
fn loops_also_show_the_recent_and_kept_threads_once() {
    let mut snapshot = busy();
    let gone = thread(
        "t9",
        "archive",
        json!({
            "state": "resolved",
            "resolution": "done",
            "ciHistory": [incident("#20", now() - 30 * MINUTE)],
        }),
    );
    let again = snapshot["threads"]["items"][1].clone();
    let kept = thread(
        "t8",
        "vault",
        json!({
            "state": "resolved",
            "resolution": "done",
            "kept": "inspect",
            "ciHistory": [incident("#21", now() - 15 * MINUTE)],
        }),
    );
    let twice = snapshot["threads"]["items"][0].clone();
    snapshot["recent"] = json!({ "items": [gone.clone(), again], "more": 0 });
    snapshot["needsYou"]["kept"] = json!({ "items": [kept, gone, twice], "more": 0 });
    let rows = picture(&snapshot, 80, None);
    let loops: Vec<&str> = rows
        .iter()
        .skip_while(|row| !row.starts_with("─ Loops"))
        .skip(1)
        .map(String::as_str)
        .collect();
    assert_eq!(
        loops,
        vec![
            "  ci       billing failed",
            "           login   running",
            "  wake     login   ci in 4m",
            "  incident billing #14 failed 11:00",
            "           archive #20 failed 11:30",
            "           vault   #21 failed 11:45",
        ]
    );
}

#[test]
fn a_narrow_header_drops_the_uptime_then_the_title_and_keeps_the_state() {
    let mut snapshot = busy();
    snapshot["daemon"]["startedAt"] = json!(iso(now() - (100 * 24 + 12) * 60 * MINUTE));
    assert_eq!(
        picture(&snapshot, 120, Some(24))[0],
        "fleet control · up 100d 12h · 12:00:00 · live · you 2"
    );
    assert_eq!(
        picture(&snapshot, 40, Some(24))[0],
        "fleet control · 12:00:00 · live · you 2"
    );
    snapshot["paused"] = json!(true);
    assert_eq!(
        picture(&snapshot, 40, Some(24))[0],
        "12:00:00 · live · paused · you 2"
    );
    let rows = control_picture(&Look {
        snapshot: Some(&snap(&snapshot)),
        fresh_at: now() - 20_000,
        now: now(),
        problem: None,
        width: 40,
        rows: Some(24),
        activity: None,
    });
    let header: String = rows[0].iter().map(|part| part.text()).collect();
    assert_eq!(header.trim_end(), "12:00:00 · stale · paused · you 2");
}

fn loaded() -> Value {
    let questions: Vec<Value> = (0..5)
        .map(|index| question(&format!("Q{index}"), &format!("t{index}"), "Ship it?"))
        .collect();
    let blocked: Vec<Value> = (0..3)
        .map(|index| json!({ "session": format!("s{index}"), "name": format!("pane{index}"), "agent": null, "since": null }))
        .collect();
    let threads: Vec<Value> = (0..30)
        .map(|index| {
            thread(
                &format!("t{index}"),
                &format!("work-{index:02}"),
                json!({ "checks": if index % 3 == 0 { json!("running") } else { Value::Null } }),
            )
        })
        .collect();
    let mut snapshot = with(
        &empty(),
        needs_with(json!({
            "questions": { "items": questions, "more": 0 },
            "blocked": { "items": blocked, "more": 0 },
        })),
    );
    snapshot["threads"] = json!({ "items": threads, "more": 0 });
    snapshot
}

#[test]
fn a_loaded_cockpit_fits_80_by_24_with_header_and_footer() {
    let rows = picture(&loaded(), 80, Some(24));
    golden("loaded-80x24.txt", &format!("{}\n", rows.join("\n")));
    assert_eq!(rows.len(), 24);
    assert!(rows[0].starts_with("fleet control · "), "{rows:?}");
    assert!(rows[0].ends_with("you 8"), "{rows:?}");
    assert_eq!(
        rows[23],
        "1-6 or tab views · enter decide · q quit · r refresh"
    );
    assert!(
        rows.iter().any(|row| row.trim_start().starts_with('+')),
        "{rows:?}"
    );
}

#[test]
fn a_cut_snapshot_counts_its_own_more_in_the_panels_and_the_header() {
    let mut snapshot = loaded();
    let threads: Vec<Value> = (0..100)
        .map(|index| thread(&format!("t{index}"), &format!("work-{index:03}"), json!({})))
        .collect();
    snapshot["threads"] = json!({ "items": threads, "more": 40 });
    snapshot["needsYou"]["questions"]["more"] = json!(3);
    let rows = picture(&snapshot, 80, Some(24));
    golden("cut-80x24.txt", &format!("{}\n", rows.join("\n")));
    assert!(rows[0].ends_with("you 11"), "{rows:?}");
    let more = |title: &str| -> usize {
        let start = rows
            .iter()
            .position(|row| row.starts_with(&format!("─ {title} ")))
            .expect("panel");
        let line = rows[start + 1..]
            .iter()
            .take_while(|row| !row.starts_with('─'))
            .find(|row| row.trim_start().starts_with('+'))
            .expect("a +N more line");
        let shown = rows[start + 1..]
            .iter()
            .take_while(|row| !row.starts_with('─') && !row.trim_start().starts_with('+'))
            .count();
        let count: usize = line
            .trim()
            .trim_start_matches('+')
            .trim_end_matches(" more")
            .parse()
            .expect("count");
        count + shown
    };
    // The five threads with a question sit in You only.
    assert_eq!(more("Threads"), 135);
    assert!(
        rows.iter().any(|row| row.starts_with("─ Threads 135 ")),
        "{rows:?}"
    );
    assert_eq!(more("You"), 11);
}

#[test]
fn stacks_under_100_columns_and_sits_side_by_side_from_100() {
    let narrow = picture(&busy(), 99, None);
    assert_eq!(narrow.iter().filter(|row| row.starts_with('─')).count(), 3);
    let wide = picture(&busy(), 100, None);
    assert!(
        wide[1].starts_with("─ You ") && wide[1].contains("─ Threads "),
        "{wide:?}"
    );
}

#[test]
fn a_too_small_screen_says_so() {
    for (width, rows) in [(39, 24), (80, 9)] {
        let shown = picture(&busy(), width, Some(rows));
        assert_eq!(shown.len(), 1);
        assert!(shown[0].starts_with("too small: "), "{shown:?}");
    }
    assert_eq!(picture(&busy(), 40, Some(10)).len(), 10);
}

#[test]
fn the_header_says_down_stale_and_loading() {
    let snapshot = snap(&busy());
    let header = |snapshot: Option<&Snapshot>, fresh_at: i64, problem: Option<&Problem>| {
        let rows = control_picture(&Look {
            snapshot,
            fresh_at,
            now: now(),
            problem,
            width: 120,
            rows: Some(24),
            activity: None,
        });
        rows[0].iter().map(|part| part.text()).collect::<String>()
    };
    assert!(header(Some(&snapshot), now() - 10_000, None).contains(" · live"));
    assert!(header(Some(&snapshot), now() - 10_001, None).contains(" · stale"));
    assert!(header(None, now(), None).contains(" · loading"));
    assert!(header(None, now() - 11_000, None).contains(" · stale"));
    let down = Problem::Down("/s".into());
    assert!(header(Some(&snapshot), now(), Some(&down)).contains(" · down"));
}

#[test]
fn only_the_live_cockpit_says_it_retries() {
    let down = Problem::Down("/s".into());
    let trouble = |rows: Option<usize>| {
        control_picture(&Look {
            snapshot: None,
            fresh_at: now(),
            now: now(),
            problem: Some(&down),
            width: 80,
            rows,
            activity: None,
        })
        .iter()
        .map(|row| row.iter().map(|part| part.text()).collect::<String>())
        .find(|row| row.starts_with("fleet daemon down"))
        .map(|row| row.trim_end().to_string())
    };
    assert_eq!(trouble(None).as_deref(), Some("fleet daemon down: /s"));
    assert_eq!(
        trouble(Some(24)).as_deref(),
        Some("fleet daemon down: /s, retrying")
    );
}

struct Session {
    keys: Rc<FakeInput>,
    out: Rc<FakeOutput>,
    signals: Rc<RefCell<Vec<(BoardEvent, EventListener)>>>,
    clock: Rc<Cell<i64>>,
    running: RunningControl,
    /// The URLs `o` handed the browser.
    opened: Rc<RefCell<Vec<String>>>,
}

fn session(columns: usize, rows: usize, fetch: FetchFn) -> Session {
    session_at(Rc::new(Cell::new(now())), columns, rows, fetch, 40)
}

fn session_at(
    clock: Rc<Cell<i64>>,
    columns: usize,
    rows: usize,
    fetch: FetchFn,
    fetch_every_ms: u64,
) -> Session {
    session_with(clock, columns, rows, fetch, fetch_every_ms, None)
}

fn session_with(
    clock: Rc<Cell<i64>>,
    columns: usize,
    rows: usize,
    fetch: FetchFn,
    fetch_every_ms: u64,
    call: Option<CallFn>,
) -> Session {
    session_timed(
        clock,
        columns,
        rows,
        fetch,
        fetch_every_ms,
        call.map(gated),
        20,
    )
}

fn session_series(
    clock: Rc<Cell<i64>>,
    columns: usize,
    rows: usize,
    fetched: (FetchFn, u64),
    series: (SeriesFn, u64),
) -> Session {
    let s = session_full(clock, columns, rows, fetched, series, None, 20, &|_| {});
    // The series draw on the Activity tab.
    s.keys.emit("5");
    s
}

fn session_timed(
    clock: Rc<Cell<i64>>,
    columns: usize,
    rows: usize,
    fetch: FetchFn,
    fetch_every_ms: u64,
    call: Option<GatedCallFn>,
    repaint_ms: u64,
) -> Session {
    session_full(
        clock,
        columns,
        rows,
        (fetch, fetch_every_ms),
        (series_with(|| Ok(fixed_series())), 60_000),
        call,
        repaint_ms,
        &|_| {},
    )
}

#[allow(clippy::too_many_arguments)]
fn session_full(
    clock: Rc<Cell<i64>>,
    columns: usize,
    rows: usize,
    (fetch, fetch_every_ms): (FetchFn, u64),
    (series, series_every_ms): (SeriesFn, u64),
    call: Option<GatedCallFn>,
    repaint_ms: u64,
    tweak: &dyn Fn(&mut ControlOptions),
) -> Session {
    let keys = fake_input();
    let opened: Rc<RefCell<Vec<String>>> = Rc::default();
    let recorded = Rc::clone(&opened);
    let out = fake_output(Some(columns), Some(rows));
    let signals: Rc<RefCell<Vec<(BoardEvent, EventListener)>>> = Rc::default();
    let registered = Rc::clone(&signals);
    let ticking = Rc::clone(&clock);
    let mut options = ControlOptions {
        socket: PathBuf::from("/s"),
        fetch: Some(fetch),
        call,
        input: keys.clone(),
        output: out.clone(),
        on: Rc::new(move |event, listener| registered.borrow_mut().push((event, listener))),
        now: Some(Rc::new(move || ticking.get())),
        repaint_ms: Some(repaint_ms),
        fetch_every_ms: Some(fetch_every_ms),
        timeline: None,
        timeline_every_ms: None,
        log_path: None,
        series: Some(series),
        series_every_ms: Some(series_every_ms),
        open: Some(Rc::new(move |url: &str| {
            recorded.borrow_mut().push(url.to_string());
            Box::pin(async { Ok(()) })
        })),
        color: false,
        truecolor: false,
    };
    tweak(&mut options);
    let running = start_control(options);
    Session {
        keys,
        out,
        signals,
        clock,
        running,
        opened,
    }
}

fn header_of(out: &FakeOutput) -> String {
    out.screen().first().cloned().unwrap_or_default()
}

async fn assert_restored(session: &Session, code: i32) {
    assert_eq!(session.running.done().await, code);
    assert!(session.out.text().ends_with(LEAVE), "LEAVE written last");
    assert_eq!(session.keys.raw(), vec![true, false]);
    assert!(session.keys.paused.get());
    assert!(!session.keys.listening() && !session.out.listening());
}

fn counted(
    requests: &Rc<Cell<usize>>,
    answer: impl Fn(usize) -> Result<Value, FetchError> + 'static,
) -> FetchFn {
    let requests = Rc::clone(requests);
    Rc::new(move |_socket, _timeout| {
        requests.set(requests.get() + 1);
        let reply = answer(requests.get());
        Box::pin(async move { reply })
    })
}

#[test]
fn draws_on_start_on_r_on_its_timer_and_on_resize() {
    run(async {
        let requests = Rc::new(Cell::new(0));
        let s = session(120, 24, counted(&requests, |_| Ok(busy())));
        assert!(
            s.out
                .text()
                .starts_with("\u{1b}[?1049h\u{1b}[?25l\u{1b}[?7l\u{1b}[?2004h")
        );
        wait_for(|| header_of(&s.out).contains(" · live"), 2000).await;
        let fetched = requests.get();
        s.keys.emit("r");
        wait_for(|| requests.get() > fetched, 2000).await;
        s.clock.set(now() + 3_000);
        wait_for(|| header_of(&s.out).contains("12:00:03"), 2000).await;
        wait_for(|| requests.get() >= fetched + 3, 2000).await;
        s.out.columns.set(Some(60));
        let before = s.out.text().len();
        s.out.resize();
        assert!(s.out.text()[before..].starts_with("\u{1b}[?2026h\u{1b}[2J"));
        assert!(s.out.screen().iter().all(|row| row.chars().count() <= 60));
        s.keys.emit("q");
        assert_restored(&s, 0).await;
        let after = requests.get();
        tokio::time::sleep(Duration::from_millis(120)).await;
        assert_eq!(requests.get(), after, "no fetch after the end");
    });
}

#[test]
fn r_fetches_at_once_between_two_timer_fetches() {
    run(async {
        let requests = Rc::new(Cell::new(0));
        let s = session_at(
            Rc::new(Cell::new(now())),
            120,
            24,
            counted(&requests, |_| Ok(busy())),
            60_000,
        );
        wait_for(|| header_of(&s.out).contains(" · live"), 2000).await;
        assert_eq!(requests.get(), 1);
        s.keys.emit("x");
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(requests.get(), 1, "another key fetches nothing");
        s.keys.emit("r");
        wait_for(|| requests.get() == 2, 2000).await;
        s.keys.emit("q");
        assert_restored(&s, 0).await;
    });
}

#[test]
fn shows_a_daemon_down_then_up() {
    run(async {
        let requests = Rc::new(Cell::new(0));
        let s = session(
            120,
            24,
            counted(&requests, |count| {
                if count <= 2 {
                    Err(FetchError::Unreachable("connect ENOENT /s".into()))
                } else {
                    Ok(busy())
                }
            }),
        );
        wait_for(|| header_of(&s.out).contains(" · down"), 2000).await;
        assert!(
            s.out
                .screen()
                .iter()
                .any(|row| row.starts_with("fleet daemon down: /s")),
            "{:?}",
            s.out.screen()
        );
        wait_for(|| header_of(&s.out).contains(" · live"), 2000).await;
        assert!(!s.out.screen().iter().any(|row| row.contains("daemon down")));
        s.running.stop(0);
        assert_restored(&s, 0).await;
    });
}

#[test]
fn turns_stale_through_timeouts_then_recovers() {
    run(async {
        let requests = Rc::new(Cell::new(0));
        let clock = Rc::new(Cell::new(now()));
        let release: Rc<RefCell<Option<oneshot::Sender<()>>>> = Rc::default();
        let fetch: FetchFn = {
            let requests = Rc::clone(&requests);
            let ticking = Rc::clone(&clock);
            let release = Rc::clone(&release);
            Rc::new(move |_socket, _timeout| {
                requests.set(requests.get() + 1);
                let count = requests.get();
                ticking.set(now() + (count as i64 - 1) * 3_000);
                let held = (count == 7).then(|| {
                    let (sender, receiver) = oneshot::channel();
                    *release.borrow_mut() = Some(sender);
                    receiver
                });
                Box::pin(async move {
                    if let Some(receiver) = held {
                        let _ = receiver.await;
                    }
                    if (2..=6).contains(&count) {
                        Err(FetchError::Timeout("no board within 5000 ms".into()))
                    } else {
                        Ok(busy())
                    }
                })
            })
        };
        let s = session_at(clock, 120, 24, fetch, 40);
        wait_for(|| requests.get() == 7, 3000).await;
        wait_for(|| header_of(&s.out).contains(" · stale"), 3000).await;
        assert!(
            s.out
                .screen()
                .iter()
                .any(|row| row.contains("no board within 5000 ms, retrying")),
            "{:?}",
            s.out.screen()
        );
        if let Some(sender) = release.borrow_mut().take() {
            let _ = sender.send(());
        }
        wait_for(|| header_of(&s.out).contains(" · live"), 3000).await;
        assert!(!s.out.screen().iter().any(|row| row.contains("retrying")));
        s.keys.emit("\u{3}");
        assert_restored(&s, 0).await;
    });
}

#[test]
fn a_suspended_fetch_keeps_the_clock_moving_and_sends_no_second_request() {
    run(async {
        let requests = Rc::new(Cell::new(0));
        let release: Rc<RefCell<Option<oneshot::Sender<()>>>> = Rc::default();
        let fetch: FetchFn = {
            let requests = Rc::clone(&requests);
            let release = Rc::clone(&release);
            Rc::new(move |_socket, _timeout| {
                requests.set(requests.get() + 1);
                let (sender, receiver) = oneshot::channel();
                *release.borrow_mut() = Some(sender);
                Box::pin(async move {
                    let _ = receiver.await;
                    Ok(busy())
                })
            })
        };
        let s = session(120, 24, fetch);
        wait_for(|| header_of(&s.out).contains(" · loading"), 2000).await;
        s.clock.set(now() + 11_000);
        wait_for(|| header_of(&s.out).contains(" · stale"), 2000).await;
        assert!(
            header_of(&s.out).contains("10:00:11"),
            "UTC before the first snapshot"
        );
        tokio::time::sleep(Duration::from_millis(150)).await;
        assert_eq!(requests.get(), 1, "no second request while one is pending");
        if let Some(sender) = release.borrow_mut().take() {
            let _ = sender.send(());
        }
        wait_for(|| header_of(&s.out).contains(" · live"), 2000).await;
        assert!(s.out.screen().iter().any(|row| row.contains("login")));
        s.running.stop(0);
        assert_restored(&s, 0).await;
    });
}

#[test]
fn too_small_then_resized_back() {
    run(async {
        let s = session(120, 24, fetch_with(|| Ok(busy())));
        wait_for(|| header_of(&s.out).contains(" · live"), 2000).await;
        s.out.columns.set(Some(30));
        s.out.resize();
        assert!(header_of(&s.out).starts_with("too small: 30x24"));
        s.out.columns.set(Some(120));
        s.out.resize();
        assert!(header_of(&s.out).contains(" · live"), "the session is kept");
        s.running.stop(0);
        assert_restored(&s, 0).await;
    });
}

#[test]
fn each_exit_restores_the_terminal() {
    for exit in [
        "q", "ctrl-c", "sigint", "sigterm", "sighup", "panic", "output",
    ] {
        run(async move {
            let s = session(120, 24, fetch_with(|| Ok(busy())));
            wait_for(|| header_of(&s.out).contains(" · live"), 2000).await;
            let signal = |kind: BoardEvent| {
                let listener = s
                    .signals
                    .borrow()
                    .iter()
                    .find(|(event, _)| *event == kind)
                    .map(|(_, listener)| Rc::clone(listener))
                    .expect("a signal listener");
                listener(None);
            };
            match exit {
                "q" => s.keys.emit("q"),
                "ctrl-c" => s.keys.emit("\u{3}"),
                "sigint" => signal(BoardEvent::Sigint),
                "sigterm" => signal(BoardEvent::Sigterm),
                "sighup" => signal(BoardEvent::Sighup),
                "panic" => signal(BoardEvent::UncaughtException),
                _ => s.out.fail(),
            }
            let code = if matches!(exit, "output" | "panic") {
                1
            } else {
                0
            };
            assert_restored(&s, code).await;
        });
    }
}

#[derive(Default)]
struct Sink {
    stdout: String,
    stderr: String,
}

impl Output for Sink {
    fn stdout(&mut self, text: &str) {
        self.stdout.push_str(text);
    }

    fn stderr(&mut self, text: &str) {
        self.stderr.push_str(text);
    }

    fn is_tty(&self) -> bool {
        false
    }
}

fn fleet(args: &[&str], env: &[(&str, &str)]) -> (i32, String, String) {
    let argv: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
    let env: HashMap<String, String> = env
        .iter()
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect();
    let mut sink = Sink::default();
    let status = fleet_run(&argv, &|name| env.get(name).cloned(), &mut sink);
    (status, sink.stdout, sink.stderr)
}

/// A socket that answers every request with `result` and records each line.
fn board_server(result: Value) -> (tempfile::TempDir, PathBuf, Arc<Mutex<Vec<Value>>>) {
    let dir = temp_dir();
    let path = dir.path().join("control.sock");
    let listener = UnixListener::bind(&path).expect("bind");
    let requests = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&requests);
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut line = String::new();
            if BufReader::new(&stream).read_line(&mut line).is_err() {
                continue;
            }
            let Ok(parsed) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            seen.lock().expect("lock").push(parsed.clone());
            let mut stream = &stream;
            let _ = writeln!(
                stream,
                "{}",
                json!({"id": parsed["id"], "ok": true, "result": result})
            );
        }
    });
    (dir, path, requests)
}

#[test]
fn the_cli_prints_once_and_sends_only_the_board_method() {
    let (_dir, socket, requests) = board_server(busy());
    let socket = socket.to_str().expect("utf8").to_string();
    let (status, stdout, stderr) = fleet(
        &["control", "--once"],
        &[
            ("FLEET_SOCKET", &socket),
            ("FLEET_SESSION_ID", "s1"),
            ("COLUMNS", "80"),
        ],
    );
    assert_eq!((status, stderr.as_str()), (0, ""));
    assert_eq!(stdout, once(busy(), 80).0);
    let sent = requests.lock().expect("lock").clone();
    assert_eq!(sent.len(), 1);
    let mut request = sent[0].clone();
    if let Some(object) = request.as_object_mut() {
        object.remove("id");
    }
    assert_eq!(request, json!({ "method": "board" }));
}

#[test]
fn the_cli_refuses_bad_arguments_and_a_missing_terminal() {
    let (status, stdout, _) = fleet(&["control", "--help"], &[]);
    assert_eq!(status, 0);
    assert!(stdout.contains("  control [--once]\n"), "{stdout}");
    for args in [vec!["control", "extra"], vec!["control", "--bogus"]] {
        let (status, _, stderr) = fleet(&args, &[]);
        assert_eq!(status, 2, "{args:?}: {stderr}");
    }
    let (status, stdout, stderr) = fleet(&["control"], &[("FLEET_SOCKET", "/nowhere.sock")]);
    assert_eq!(
        (status, stdout.as_str(), stderr.as_str()),
        (1, "", "fleet control needs a terminal; use --once\n")
    );
}

#[test]
fn the_cli_once_reports_a_down_daemon_with_exit_1() {
    let dir = temp_dir();
    let socket = dir.path().join("absent.sock");
    let (status, stdout, _) = fleet(
        &["control", "--once"],
        &[("FLEET_SOCKET", socket.to_str().expect("utf8"))],
    );
    assert_eq!(status, 1);
    assert!(
        stdout.lines().next().unwrap_or("").contains(" · down"),
        "{stdout}"
    );
    assert!(stdout.contains("fleet daemon down: "), "{stdout}");
}

#[test]
fn the_cli_once_caps_a_huge_columns() {
    let (_dir, socket, _) = board_server(busy());
    let socket = socket.to_str().expect("utf8").to_string();
    let (status, stdout, stderr) = fleet(
        &["control", "--once"],
        &[("FLEET_SOCKET", &socket), ("COLUMNS", "1e30")],
    );
    assert_eq!((status, stderr.as_str()), (0, ""));
    assert_eq!(stdout, once(busy(), 1_000).0);
}

#[test]
fn once_escapes_control_characters_from_the_snapshot() {
    let mut snapshot = busy();
    snapshot["threads"]["items"][0]["wake"] = json!("by x\n\u{1b}]0;t\u{7}");
    snapshot["threads"]["items"][1]["ciHistory"][0]["pr"] = json!("#14\u{1b}[2J");
    let (text, _) = once(snapshot, 120);
    assert!(
        !text.contains('\u{1b}') && !text.contains('\u{7}'),
        "{text:?}"
    );
    assert_eq!(
        text.lines().count(),
        once(busy(), 120).0.lines().count(),
        "no extra row: {text}"
    );
}

#[test]
fn threads_count_every_work_list_the_snapshot_cut() {
    let mut snapshot = busy();
    snapshot["threads"]["more"] = json!(1);
    snapshot["recent"] = json!({ "items": [], "more": 2 });
    snapshot["tickets"] = json!({ "items": [], "more": 4 });
    snapshot["needsYou"]["kept"]["more"] = json!(8);
    let rows = picture(&snapshot, 80, None);
    assert!(rows.contains(&"  +15 more".to_string()), "{rows:?}");
}

#[test]
fn the_second_column_stays_aligned_when_a_name_is_escaped() {
    let mut snapshot = busy();
    snapshot["threads"]["items"][0]["slug"] = json!("\u{301}login");
    let rows = picture(&snapshot, 120, None);
    let at = |row: &str| -> String { row.chars().skip(60).collect() };
    assert!(at(&rows[1]).starts_with("─ Threads"), "{rows:?}");
    for row in &rows[2..4] {
        assert!(at(row).starts_with("  "), "{rows:?}");
        assert!(row.chars().count() <= 120, "{row}");
    }
    assert!(rows.iter().any(|row| row.contains("\\u{301}")), "{rows:?}");
}

#[test]
fn once_escapes_the_reason_of_a_failed_fetch() {
    let local = tokio::task::LocalSet::new();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime");
    let fetch = fetch_with(|| Err(FetchError::Failed("bad\u{1b}[?25l reply".into())));
    let (text, code) = local.block_on(&runtime, once_text(PathBuf::from("/s"), Some(fetch), 80));
    assert_eq!(code, 1);
    assert!(!text.contains('\u{1b}'), "{text:?}");
    assert!(text.contains("fleet control: bad"), "{text}");
}

#[test]
fn a_stop_right_after_start_sends_no_request_and_drops_a_pending_one() {
    run(async {
        let requests = Rc::new(Cell::new(0));
        let s = session(120, 24, counted(&requests, |_| Ok(busy())));
        s.running.stop(0);
        assert_restored(&s, 0).await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(requests.get(), 0);

        let pending: Rc<RefCell<Option<oneshot::Sender<()>>>> = Rc::default();
        let fetch: FetchFn = {
            let pending = Rc::clone(&pending);
            Rc::new(move |_socket, _timeout| {
                let (sender, receiver) = oneshot::channel::<()>();
                *pending.borrow_mut() = Some(sender);
                Box::pin(async move {
                    let _ = receiver.await;
                    Ok(busy())
                })
            })
        };
        let s = session(120, 24, fetch);
        wait_for(|| pending.borrow().is_some(), 2000).await;
        s.keys.emit("q");
        assert_restored(&s, 0).await;
        tokio::task::yield_now().await;
        let closed = pending
            .borrow()
            .as_ref()
            .is_some_and(|sender| sender.is_closed());
        assert!(closed, "the pending fetch is dropped on stop");
    });
}

#[test]
fn a_panic_while_drawing_still_ends_the_session() {
    run(async {
        let requests = Rc::new(Cell::new(0));
        let keys = fake_input();
        let out = fake_output(Some(120), Some(24));
        let hook: Rc<RefCell<Option<EventListener>>> = Rc::default();
        let calls = Rc::new(Cell::new(0));
        let now_fn = {
            let hook = Rc::clone(&hook);
            let calls = Rc::clone(&calls);
            Rc::new(move || {
                calls.set(calls.get() + 1);
                if calls.get() == 4 {
                    let listener = hook.borrow().clone();
                    if let Some(listener) = listener {
                        listener(None);
                    }
                }
                now()
            })
        };
        let captured = Rc::clone(&hook);
        let running = start_control(ControlOptions {
            socket: PathBuf::from("/s"),
            fetch: Some(counted(&requests, |_| Ok(busy()))),
            call: None,
            input: keys.clone(),
            output: out.clone(),
            on: Rc::new(move |event, listener| {
                if event == BoardEvent::UncaughtException {
                    *captured.borrow_mut() = Some(listener);
                }
            }),
            now: Some(now_fn),
            repaint_ms: Some(20),
            fetch_every_ms: Some(40),
            timeline: None,
            timeline_every_ms: None,
            log_path: None,
            series: None,
            series_every_ms: None,
            open: None,
            color: false,
            truecolor: false,
        });
        assert_eq!(running.done().await, 1);
        assert!(out.text().ends_with(LEAVE));
        let (written, fetched) = (out.text().len(), requests.get());
        tokio::time::sleep(Duration::from_millis(150)).await;
        assert!(out.text().ends_with(LEAVE), "nothing drawn after the end");
        assert_eq!((out.text().len(), requests.get()), (written, fetched));
    });
}

#[test]
fn a_key_after_q_in_the_same_chunk_does_nothing() {
    run(async {
        let requests = Rc::new(Cell::new(0));
        let s = session(120, 24, counted(&requests, |_| Ok(busy())));
        wait_for(|| requests.get() == 1, 2000).await;
        s.keys.emit("qr");
        assert_restored(&s, 0).await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(requests.get(), 1);
    });
}

#[test]
fn q_returns_at_once_while_the_real_fetch_waits_on_a_silent_daemon() {
    let dir = temp_dir();
    let path = dir.path().join("silent.sock");
    let listener = UnixListener::bind(&path).expect("bind");
    let (accepted, held) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        if let Ok((stream, _)) = listener.accept() {
            let _ = accepted.send(());
            std::thread::sleep(Duration::from_secs(10));
            drop(stream);
        }
    });
    let started = std::time::Instant::now();
    let code = on_local_runtime(async move {
        let keys = fake_input();
        let running = start_control(ControlOptions {
            socket: path,
            fetch: None,
            call: None,
            input: keys.clone(),
            output: fake_output(Some(120), Some(24)),
            on: Rc::new(|_, _| {}),
            now: Some(Rc::new(now)),
            repaint_ms: Some(20),
            fetch_every_ms: Some(40),
            timeline: None,
            timeline_every_ms: None,
            log_path: None,
            series: None,
            series_every_ms: None,
            open: None,
            color: false,
            truecolor: false,
        });
        wait_for(|| held.try_recv().is_ok(), 2000).await;
        keys.emit("q");
        running.done().await
    })
    .expect("runtime");
    assert_eq!(code, 0);
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "returned after {:?}",
        started.elapsed()
    );
}

/// An open question the daemon would send whole, with its `seen` token.
fn question_item(options: Value) -> Value {
    json!({
        "kind": "question",
        "question": {
            "id": "Q1",
            "from": { "thread": "t1" },
            "project": null,
            "text": "Which base?",
            "options": options,
            "status": "open",
            "createdAt": iso(now() - 4 * MINUTE),
            "seen": "S1",
            "answer": null,
        },
    })
}

type Sent = Rc<RefCell<Vec<(String, Value)>>>;

fn recorded(item: Value) -> (CallFn, Sent) {
    let sent: Sent = Rc::default();
    let log = Rc::clone(&sent);
    let call = call_with(move |method, params| {
        log.borrow_mut().push((method.to_string(), params.clone()));
        match method {
            "item" => Ok(item.clone()),
            _ => Ok(json!({})),
        }
    });
    (call, sent)
}

fn written(sent: &Sent) -> Vec<(String, Value)> {
    sent.borrow()
        .iter()
        .filter(|(method, _)| method != "item")
        .cloned()
        .collect()
}

fn decide_session(clock: Rc<Cell<i64>>, item: Value) -> (Session, Sent) {
    let (call, sent) = recorded(item);
    let requests = Rc::new(Cell::new(0));
    let s = session_with(
        clock,
        80,
        24,
        counted(&requests, |_| Ok(busy())),
        60_000,
        Some(call),
    );
    (s, sent)
}

async fn reach_question(s: &Session) {
    wait_for(|| header_of(&s.out).contains(" · live"), 2000).await;
    s.keys.emit("\r");
    wait_for(
        || s.out.screen().iter().any(|row| row.contains("Which base?")),
        2000,
    )
    .await;
    s.keys.emit("\r");
    wait_for(
        || {
            s.out
                .screen()
                .iter()
                .any(|row| row.contains("question Q1 · from"))
        },
        2000,
    )
    .await;
}

#[test]
fn answers_a_question_with_its_seen_token_after_one_confirm() {
    run(async {
        let item = question_item(json!([{ "key": "1a", "label": "main" }]));
        let (s, sent) = decide_session(Rc::new(Cell::new(now())), item);
        reach_question(&s).await;
        s.keys.emit("1a");
        s.keys.emit("\r");
        wait_for(
            || s.out.screen().iter().any(|row| row.contains("y confirms")),
            2000,
        )
        .await;
        assert!(written(&sent).is_empty(), "nothing sent before y");
        s.keys.emit("y");
        wait_for(|| !written(&sent).is_empty(), 2000).await;
        assert_eq!(
            written(&sent),
            vec![(
                "answer-question".to_string(),
                json!({ "id": "Q1", "key": "1a", "seen": "S1" })
            )]
        );
        s.keys.emit("\x03");
        assert_restored(&s, 0).await;
    });
}

#[test]
fn decides_what_a_thread_on_another_machine_asks_as_one_of_here() {
    run(async {
        let asked = question_item(json!([{ "key": "1a", "label": "main" }]))["question"].clone();
        let mut there = thread("t1", "away", json!({ "questions": [asked.clone()] }));
        there["open"] = json!(true);
        let waiting = pending_proposal()["needsYou"]["proposals"]["items"].clone();
        let elsewhere = |asked: bool| {
            let mut there = there.clone();
            if !asked {
                there["questions"] = json!([]);
            }
            let view = json!({ "is": "shown", "at": iso(now()), "stale": false, "thread": there });
            with(
                &empty(),
                json!({
                    "elsewhere": [{
                        "thread": "t1", "project": "p1", "slug": "away", "machine": "mini",
                        "state": "working", "error": null, "readAt": iso(now()), "stale": false,
                        "view": view,
                    }],
                    "proposalsElsewhere": { "items": waiting, "count": 1, "stale": 0, "unread": false },
                }),
            )
        };
        for (asks, item, opened, keys, confirms, call) in [
            (
                true,
                json!({ "kind": "question", "question": asked }),
                "question Q1 · from",
                &["1a", "\r"][..],
                "y confirms",
                (
                    "answer-question",
                    json!({ "id": "Q1", "key": "1a", "seen": "S1" }),
                ),
            ),
            (
                false,
                proposal_item("pending", "short"),
                "a approve",
                &["a"],
                "y confirms",
                ("approve", json!({ "id": "P1", "via": "board" })),
            ),
        ] {
            let (calls, sent) = recorded(item);
            let snapshot = elsewhere(asks);
            let s = session_with(
                Rc::new(Cell::new(now())),
                80,
                24,
                fetch_with(move || Ok(snapshot.clone())),
                60_000,
                Some(calls),
            );
            wait_for(|| header_of(&s.out).contains(" · live"), 2000).await;
            assert!(!s.out.screen().iter().any(|row| row.contains("mini")));
            s.keys.emit("\r");
            wait_for(|| shown(&s.out, "enter decide"), 2000).await;
            s.keys.emit("\r");
            wait_for(|| shown(&s.out, opened), 2000).await;
            for key in keys {
                s.keys.emit(key);
            }
            wait_for(|| shown(&s.out, confirms), 2000).await;
            s.keys.emit("y");
            wait_for(|| !written(&sent).is_empty(), 2000).await;
            assert_eq!(written(&sent), vec![(call.0.to_string(), call.1)]);
            s.keys.emit("\x03");
            assert_restored(&s, 0).await;
        }
    });
}

#[test]
fn sends_a_long_text_answer_whole_with_no_shows() {
    run(async {
        let (s, sent) = decide_session(Rc::new(Cell::new(now())), question_item(json!([])));
        reach_question(&s).await;
        let text = "\"$\\`".repeat(1024);
        assert_eq!(text.chars().count(), 4096);
        s.keys.emit(&format!("\x1b[200~{text}\x1b[201~"));
        s.keys.emit("\r");
        wait_for(
            || s.out.screen().iter().any(|row| row.contains("y confirms")),
            2000,
        )
        .await;
        s.keys.emit("y");
        wait_for(|| !written(&sent).is_empty(), 2000).await;
        let writes = written(&sent);
        assert_eq!(writes.len(), 1);
        assert_eq!(writes[0].1["text"], json!(text));
        assert_eq!(writes[0].1["seen"], json!("S1"));
        assert!(writes[0].1.get("shows").is_none());
        s.keys.emit("\x03");
        assert_restored(&s, 0).await;
    });
}

#[test]
fn refuses_a_write_from_a_snapshot_older_than_ten_seconds() {
    run(async {
        let clock = Rc::new(Cell::new(now()));
        let item = question_item(json!([{ "key": "1a", "label": "main" }]));
        let (s, sent) = decide_session(Rc::clone(&clock), item);
        reach_question(&s).await;
        s.keys.emit("1a");
        s.keys.emit("\r");
        wait_for(
            || s.out.screen().iter().any(|row| row.contains("y confirms")),
            2000,
        )
        .await;
        clock.set(now() + 10_100);
        s.keys.emit("y");
        wait_for(
            || s.out.screen().iter().any(|row| row.contains("not sent")),
            2000,
        )
        .await;
        assert!(written(&sent).is_empty());
        s.keys.emit("\x03");
        assert_restored(&s, 0).await;
    });
}

async fn confirm_main(s: &Session) {
    reach_question(s).await;
    s.keys.emit("1a");
    s.keys.emit("\r");
    wait_for(
        || s.out.screen().iter().any(|row| row.contains("y confirms")),
        2000,
    )
    .await;
}

#[test]
fn a_y_that_reaches_the_transport_after_ten_seconds_sends_nothing() {
    run(async {
        let clock = Rc::new(Cell::new(now()));
        let item = question_item(json!([{ "key": "1a", "label": "main" }]));
        let (s, sent) = decide_session(Rc::clone(&clock), item);
        confirm_main(&s).await;
        s.keys.emit("y");
        clock.set(now() + 60_000);
        wait_for(|| shown(&s.out, "refreshing, confirm again"), 2000).await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(written(&sent).is_empty(), "the transport never started");
        assert!(!shown(&s.out, "y confirms"));
        s.keys.emit("\x03");
        assert_restored(&s, 0).await;
    });
}

/// A transport whose request waits `delay_ms` for its own thread before it
/// would connect, as `spawn_blocking` may under load; `sent` holds what left.
fn slow_thread(delay_ms: u64, item: Value) -> (GatedCallFn, Arc<Mutex<Vec<String>>>) {
    let sent: Arc<Mutex<Vec<String>>> = Arc::default();
    let log = Arc::clone(&sent);
    let call: GatedCallFn = Rc::new(move |_socket, method, _params, gate| {
        if method == "item" {
            let item = item.clone();
            return Box::pin(async move { Ok(item) });
        }
        let log = Arc::clone(&log);
        let method = method.to_string();
        Box::pin(async move {
            tokio::task::spawn_blocking(move || {
                std::thread::sleep(Duration::from_millis(delay_ms));
                if !gate() {
                    return Err(NOT_STARTED.to_string());
                }
                log.lock().expect("sent").push(method);
                Ok(json!({}))
            })
            .await
            .unwrap_or_else(|error| Err(error.to_string()))
        })
    });
    (call, sent)
}

fn slow_session(clock: Rc<Cell<i64>>, call: GatedCallFn) -> Session {
    let requests = Rc::new(Cell::new(0));
    session_timed(
        clock,
        80,
        24,
        counted(&requests, |_| Ok(busy())),
        60_000,
        Some(call),
        20,
    )
}

#[test]
fn a_y_whose_request_waits_for_its_thread_past_ten_seconds_sends_nothing() {
    for (delay_ms, leaves) in [(0, true), (300, false)] {
        run(async move {
            let clock = Rc::new(Cell::new(now()));
            let item = question_item(json!([{ "key": "1a", "label": "main" }]));
            let (call, sent) = slow_thread(delay_ms, item);
            let s = slow_session(Rc::clone(&clock), call);
            confirm_main(&s).await;
            clock.set(now() + 9_900);
            s.keys.emit("y");
            tokio::time::sleep(Duration::from_millis(600)).await;
            assert_eq!(!sent.lock().expect("sent").is_empty(), leaves, "{delay_ms}");
            if !leaves {
                assert!(shown(&s.out, "refreshing, confirm again"));
            }
            s.keys.emit("\x03");
            assert_restored(&s, 0).await;
        });
    }
}

#[test]
fn a_stop_while_the_request_waits_for_its_thread_sends_nothing() {
    for stop in [false, true] {
        run(async move {
            let item = question_item(json!([{ "key": "1a", "label": "main" }]));
            let (call, sent) = slow_thread(300, item);
            let s = slow_session(Rc::new(Cell::new(now())), call);
            confirm_main(&s).await;
            s.keys.emit("y");
            tokio::time::sleep(Duration::from_millis(50)).await;
            if stop {
                s.keys.emit("\x03");
                assert_restored(&s, 0).await;
            }
            tokio::time::sleep(Duration::from_millis(600)).await;
            assert_eq!(!sent.lock().expect("sent").is_empty(), !stop, "{stop}");
            if !stop {
                s.keys.emit("\x03");
                assert_restored(&s, 0).await;
            }
        });
    }
}

#[test]
fn a_closed_gate_never_reaches_the_socket() {
    run(async {
        let socket = Path::new("/nonexistent/fleet.sock");
        let closed = call_daemon_gated(socket, "answer", &json!({}), Arc::new(|| false)).await;
        assert_eq!(closed, Err(NOT_STARTED.to_string()));
        let open = call_daemon_gated(socket, "answer", &json!({}), Arc::new(|| true)).await;
        assert!(
            open.is_err() && open != Err(NOT_STARTED.to_string()),
            "{open:?}"
        );
    });
}

#[test]
fn a_y_after_ctrl_c_in_the_same_chunk_sends_nothing() {
    run(async {
        let item = question_item(json!([{ "key": "1a", "label": "main" }]));
        let (s, sent) = decide_session(Rc::new(Cell::new(now())), item);
        confirm_main(&s).await;
        s.keys.emit("\x03y");
        assert_restored(&s, 0).await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(written(&sent).is_empty());
    });
}

#[test]
fn a_lone_escape_cancels_a_confirm_after_its_wait() {
    run(async {
        let item = question_item(json!([{ "key": "1a", "label": "main" }]));
        let (s, sent) = decide_session(Rc::new(Cell::new(now())), item);
        confirm_main(&s).await;
        s.keys.emit("\x1b");
        wait_for(|| !shown(&s.out, "y confirms"), 2000).await;
        s.keys.emit("y");
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(written(&sent).is_empty());
        s.keys.emit("\x03");
        assert_restored(&s, 0).await;
    });
}

#[test]
fn a_confirm_of_wide_escaped_characters_stays_on_one_row() {
    run(async {
        let text = "\u{3164}".repeat(200);
        let (s, sent) = decide_session(Rc::new(Cell::new(now())), question_item(json!([])));
        reach_question(&s).await;
        s.keys.emit(&text);
        s.keys.emit("\r");
        wait_for(|| shown(&s.out, "y confirms"), 2000).await;
        for columns in [80, 40, 20] {
            s.out.columns.set(Some(columns));
            s.out.resize();
            let screen = s.out.screen();
            let line = last_row(&s.out);
            assert!(line.chars().count() <= columns, "{columns}: {line}");
            assert!(
                screen[screen.len() - 2].starts_with("answer: "),
                "{columns}: one confirm row: {screen:?}"
            );
        }
        s.keys.emit("y");
        wait_for(|| !written(&sent).is_empty(), 2000).await;
        assert_eq!(written(&sent)[0].1["text"], json!(text));
        s.keys.emit("\x03");
        assert_restored(&s, 0).await;
    });
}

/// Each width keeps the Confirm on its one row under the position line.
fn assert_one_confirm_row(s: &Session, lead: &str) {
    for columns in [80, 40, 20] {
        s.out.columns.set(Some(columns));
        s.out.resize();
        let screen = s.out.screen();
        let line = last_row(&s.out);
        assert!(line.chars().count() <= columns, "{columns}: {line}");
        assert!(line.starts_with(lead), "{columns}: {line}");
        assert!(
            screen[screen.len() - 2].starts_with("lines "),
            "{columns}: one confirm row: {screen:?}"
        );
        if columns >= 40 {
            assert!(
                line.contains("P1") && line.contains("y confirms"),
                "{columns}: {line}"
            );
        }
    }
}

#[test]
fn proposal_confirms_stay_on_one_row_at_every_width() {
    run(async {
        let mut item = proposal_item("pending", "short");
        item["proposal"]["tool"] = json!("github.create_issue");
        let (call, sent) = recorded(item);
        let snapshot = pending_proposal();
        let s = session_with(
            Rc::new(Cell::new(now())),
            80,
            24,
            fetch_with(move || Ok(snapshot.clone())),
            60_000,
            Some(call),
        );
        reach_proposal(&s, "a approve").await;
        s.keys.emit("a");
        wait_for(|| shown(&s.out, "y confirms"), 2000).await;
        assert_one_confirm_row(&s, "approve ");
        s.keys.emit("n");
        s.out.columns.set(Some(80));
        s.out.resize();
        wait_for(|| shown(&s.out, "a approve"), 2000).await;
        s.keys.emit("x");
        s.keys.emit("s");
        wait_for(|| shown(&s.out, "y confirms"), 2000).await;
        assert_one_confirm_row(&s, "reject P1 as style");
        s.keys.emit("y");
        wait_for(|| !written(&sent).is_empty(), 2000).await;
        assert_eq!(written(&sent)[0].0, "reject");
        s.keys.emit("\x03");
        assert_restored(&s, 0).await;
    });
}

#[test]
fn a_stale_refusal_fetches_a_snapshot_and_a_new_confirm_then_sends() {
    run(async {
        let clock = Rc::new(Cell::new(now()));
        let item = question_item(json!([{ "key": "1a", "label": "main" }]));
        let (call, sent) = recorded(item);
        let requests = Rc::new(Cell::new(0));
        let s = session_with(
            Rc::clone(&clock),
            80,
            24,
            counted(&requests, |_| Ok(busy())),
            60_000,
            Some(call),
        );
        confirm_main(&s).await;
        let before = requests.get();
        clock.set(now() + 10_100);
        s.keys.emit("y");
        wait_for(|| requests.get() == before + 1, 500).await;
        wait_for(|| shown(&s.out, "refreshing, confirm again"), 2000).await;
        assert!(written(&sent).is_empty());
        wait_for(|| !header_of(&s.out).contains("stale"), 2000).await;
        assert!(!shown(&s.out, "y confirms"), "the refusal drops the prompt");
        s.keys.emit("y");
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(written(&sent).is_empty(), "y alone confirms nothing");
        s.keys.emit("\r");
        wait_for(|| shown(&s.out, "y confirms"), 2000).await;
        s.keys.emit("y");
        wait_for(|| written(&sent).len() == 1, 2000).await;
        s.keys.emit("\x03");
        assert_restored(&s, 0).await;
    });
}

fn shown(out: &FakeOutput, text: &str) -> bool {
    out.screen().iter().any(|row| row.contains(text))
}

fn last_row(out: &FakeOutput) -> String {
    out.screen().last().cloned().unwrap_or_default()
}

fn pending_proposal() -> Value {
    with(
        &empty(),
        needs_with(json!({
            "proposals": {
                "items": [{
                    "id": "P1",
                    "agent": "alpha",
                    "tool": "fake.post",
                    "summary": "post P1",
                    "expiresAt": iso(now() + 30 * MINUTE),
                }],
                "more": 0,
            },
        })),
    )
}

fn proposal_item(status: &str, note: &str) -> Value {
    json!({
        "kind": "proposal",
        "proposal": {
            "id": "P1",
            "agent": "alpha",
            "project": null,
            "tool": "fake.post",
            "args": { "note": note },
            "summary": "post P1",
            "preconditions": [],
            "status": status,
            "createdAt": iso(now()),
            "expiresAt": iso(now() + 30 * MINUTE),
            "decision": null,
            "attempts": 0,
            "externalRef": null,
            "settledAt": null,
            "failure": null,
        },
    })
}

fn long_note() -> String {
    (1..=80)
        .map(|n| format!("filler {n}"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn proposal_session(rows: usize, status: &str, note: &str) -> (Session, Sent) {
    let (call, sent) = recorded(proposal_item(status, note));
    let snapshot = pending_proposal();
    let s = session_with(
        Rc::new(Cell::new(now())),
        80,
        rows,
        fetch_with(move || Ok(snapshot.clone())),
        60_000,
        Some(call),
    );
    (s, sent)
}

/// Opens the first need of the You list, then waits for its detail keys.
async fn reach_proposal(s: &Session, keys_row: &str) {
    wait_for(|| header_of(&s.out).contains(" · live"), 2000).await;
    s.keys.emit("\r");
    wait_for(|| shown(&s.out, "fake.post"), 2000).await;
    s.keys.emit("\r");
    wait_for(|| shown(&s.out, keys_row), 2000).await;
}

fn position_end(out: &FakeOutput) -> bool {
    out.screen().iter().any(|row| {
        let Some(rest) = row.strip_prefix("lines ") else {
            return false;
        };
        let mut words = rest.split(" of ");
        let last = words.next().and_then(|range| range.split('-').nth(1));
        last.is_some() && last == words.next().map(str::trim)
    })
}

fn to_the_end(s: &Session) {
    for _ in 0..40 {
        if position_end(&s.out) {
            return;
        }
        s.keys.emit(" ");
    }
    panic!("never reached the end: {:?}", s.out.screen());
}

const APPROVING: &str = "approve fake.post P1 with these arguments? y confirms";

#[test]
fn a_second_decision_while_one_is_pending_sends_no_second_request() {
    run(async {
        let sent: Sent = Rc::default();
        let log = Rc::clone(&sent);
        let (release, held) = oneshot::channel::<()>();
        let held = Rc::new(RefCell::new(Some(held)));
        let call: CallFn = Rc::new(move |_socket, method, params| {
            log.borrow_mut().push((method.to_string(), params.clone()));
            let item = question_item(json!([{ "key": "1a", "label": "main" }]));
            let wait = if method == "item" {
                None
            } else {
                held.borrow_mut().take()
            };
            Box::pin(async move {
                if let Some(wait) = wait {
                    let _ = wait.await;
                    return Ok(json!({}));
                }
                Ok(item)
            })
        });
        let s = session_with(
            Rc::new(Cell::new(now())),
            80,
            24,
            fetch_with(|| Ok(busy())),
            60_000,
            Some(call),
        );
        reach_question(&s).await;
        s.keys.emit("1a");
        s.keys.emit("\r");
        wait_for(|| shown(&s.out, "y confirms"), 2000).await;
        s.keys.emit("y");
        wait_for(|| written(&sent).len() == 1, 2000).await;
        for key in ["y", "1a", "\r", "y", "y"] {
            s.keys.emit(key);
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(written(&sent).len(), 1, "one call in flight at most");
        assert!(
            shown(&s.out, "waiting for the daemon"),
            "{:?}",
            s.out.screen()
        );
        let _ = release.send(());
        wait_for(|| shown(&s.out, "answered Q1"), 2000).await;
        s.keys.emit("\x03");
        assert_restored(&s, 0).await;
    });
}

#[test]
fn a_call_past_its_deadline_keeps_the_slot_until_its_exchange_ends() {
    run(async {
        let sent: Sent = Rc::default();
        let log = Rc::clone(&sent);
        let (release, held) = oneshot::channel::<()>();
        let held = Rc::new(RefCell::new(Some(held)));
        let call: CallFn = Rc::new(move |_socket, method, params| {
            log.borrow_mut().push((method.to_string(), params.clone()));
            let item = question_item(json!([{ "key": "1a", "label": "main" }]));
            let wait = if method == "item" {
                None
            } else {
                held.borrow_mut().take()
            };
            Box::pin(async move {
                if let Some(wait) = wait {
                    let _ = wait.await;
                    return Ok(json!({}));
                }
                Ok(item)
            })
        });
        let s = session_with(
            Rc::new(Cell::new(now())),
            80,
            24,
            fetch_with(|| Ok(busy())),
            60_000,
            Some(call),
        );
        reach_question(&s).await;
        s.keys.emit("1a");
        s.keys.emit("\r");
        wait_for(|| shown(&s.out, "y confirms"), 2000).await;
        s.keys.emit("y");
        wait_for(|| written(&sent).len() == 1, 2000).await;
        tokio::time::pause();
        tokio::time::sleep(Duration::from_millis(16_000)).await;
        assert!(
            shown(&s.out, "the request is still open"),
            "{:?}",
            s.out.screen()
        );
        for key in ["r", "1a", "\r", "y", "y"] {
            s.keys.emit(key);
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(written(&sent).len(), 1, "no second call past the deadline");
        assert!(
            shown(&s.out, "the request is still open"),
            "a key keeps the overdue notice: {:?}",
            s.out.screen()
        );
        let _ = release.send(());
        wait_for(|| shown(&s.out, "answered Q1"), 2000).await;
        s.keys.emit("\x03");
        assert_restored(&s, 0).await;
    });
}

#[test]
fn each_proposal_decision_sends_one_call_only_after_y() {
    let cases: [(&str, &str, &[&str], &str, Value); 4] = [
        (
            "pending",
            "a approve",
            &["a"],
            "approve",
            json!({ "id": "P1", "via": "board" }),
        ),
        (
            "pending",
            "a approve",
            &["x", "w"],
            "reject",
            json!({ "id": "P1", "reason": "wrong", "via": "board" }),
        ),
        (
            "unknown",
            "d done",
            &["d"],
            "settle",
            json!({ "id": "P1", "outcome": "done" }),
        ),
        (
            "unknown",
            "d done",
            &["f"],
            "settle",
            json!({ "id": "P1", "outcome": "failed" }),
        ),
    ];
    for (status, keys_row, presses, method, params) in cases {
        run(async move {
            let (s, sent) = proposal_session(24, status, "short");
            reach_proposal(&s, keys_row).await;
            for key in presses {
                s.keys.emit(key);
            }
            wait_for(|| shown(&s.out, "y confirms"), 2000).await;
            assert!(written(&sent).is_empty(), "{method}: nothing before y");
            s.keys.emit("y");
            wait_for(|| !written(&sent).is_empty(), 2000).await;
            tokio::time::sleep(Duration::from_millis(50)).await;
            assert_eq!(written(&sent), vec![(method.to_string(), params)]);
            s.keys.emit("\x03");
            assert_restored(&s, 0).await;
        });
    }
}

#[test]
fn a_snapshot_aged_9_9_seconds_still_decides_and_older_than_10_does_not() {
    for (age, sends) in [(9_900, true), (10_000, true), (10_100, false)] {
        run(async move {
            let clock = Rc::new(Cell::new(now()));
            let item = question_item(json!([{ "key": "1a", "label": "main" }]));
            let (s, sent) = decide_session(Rc::clone(&clock), item);
            reach_question(&s).await;
            s.keys.emit("1a");
            s.keys.emit("\r");
            wait_for(|| shown(&s.out, "y confirms"), 2000).await;
            clock.set(now() + age);
            s.keys.emit("y");
            if sends {
                wait_for(|| written(&sent).len() == 1, 2000).await;
            } else {
                wait_for(|| shown(&s.out, "not sent: the snapshot is 10 s old"), 2000).await;
                assert!(written(&sent).is_empty(), "{age}");
            }
            s.keys.emit("\x03");
            assert_restored(&s, 0).await;
        });
    }
}

#[test]
fn a_long_option_label_keeps_one_confirm_row_and_is_sent_whole() {
    run(async {
        let label = format!("{}END", "m".repeat(300));
        let item = question_item(json!([{ "key": "1a", "label": label }]));
        let (s, sent) = decide_session(Rc::new(Cell::new(now())), item);
        reach_question(&s).await;
        let before = s.out.screen().len();
        s.keys.emit("1a");
        s.keys.emit("\r");
        wait_for(|| shown(&s.out, "y confirms"), 2000).await;
        let screen = s.out.screen();
        assert_eq!(screen.len(), before, "{screen:?}");
        let at = screen
            .iter()
            .position(|row| row.starts_with("answer Q1 with 1a"))
            .expect("the confirm line");
        assert_eq!(at + 1, screen.len(), "one confirm row: {screen:?}");
        let line = &screen[at];
        assert!(line.ends_with("…)? y confirms · v view"), "{line}");
        assert!(!line.contains("END"), "{line}");
        s.keys.emit("v");
        wait_for(|| shown(&s.out, "back"), 2000).await;
        assert!(shown(&s.out, "END"), "{:?}", s.out.screen());
        assert!(written(&sent).is_empty());
        s.keys.emit("q");
        wait_for(|| shown(&s.out, "y confirms"), 2000).await;
        s.keys.emit("y");
        wait_for(|| !written(&sent).is_empty(), 2000).await;
        assert_eq!(
            written(&sent),
            vec![(
                "answer-question".to_string(),
                json!({ "id": "Q1", "key": "1a", "seen": "S1" })
            )]
        );
        s.keys.emit("\x03");
        assert_restored(&s, 0).await;
    });
}

#[test]
fn a_narrow_confirm_row_keeps_y_and_v_view() {
    run(async {
        let text = format!("{}END", "w".repeat(300));
        let item = question_item(json!([]));
        let (s, sent) = decide_session(Rc::new(Cell::new(now())), item);
        reach_question(&s).await;
        s.keys.emit(&text);
        s.keys.emit("\r");
        wait_for(|| shown(&s.out, "y confirms"), 2000).await;
        for (columns, keys) in [(40, "y confirms · v view"), (20, "y confirms · v view")] {
            s.out.columns.set(Some(columns));
            s.out.resize();
            assert_eq!(last_row(&s.out), keys, "{columns}: {:?}", s.out.screen());
        }
        s.keys.emit("v");
        wait_for(|| shown(&s.out, &"w".repeat(20)), 2000).await;
        assert!(written(&sent).is_empty());
        s.keys.emit("\x03");
        assert_restored(&s, 0).await;
    });
}

#[test]
fn a_long_text_answer_keeps_one_confirm_row_at_any_width() {
    run(async {
        let text = format!("{}END", "w".repeat(300));
        let item = question_item(json!([]));
        let (s, sent) = decide_session(Rc::new(Cell::new(now())), item);
        reach_question(&s).await;
        s.keys.emit(&text);
        s.keys.emit("\r");
        wait_for(|| shown(&s.out, "y confirms"), 2000).await;
        for columns in [80, 120, 100] {
            s.out.columns.set(Some(columns));
            s.out.resize();
            let screen = s.out.screen();
            let line = last_row(&s.out);
            assert!(
                line.starts_with("answer Q1 with text \"w")
                    && line.ends_with("\"… (303 characters)? y confirms · v view"),
                "{columns}: {screen:?}"
            );
            assert!(line.chars().count() <= columns, "{columns}: {line}");
            assert!(
                screen[screen.len() - 2].starts_with("answer: "),
                "{columns}: one confirm row under the answer line: {screen:?}"
            );
        }
        s.keys.emit("y");
        wait_for(|| !written(&sent).is_empty(), 2000).await;
        assert_eq!(
            written(&sent),
            vec![(
                "answer-question".to_string(),
                json!({ "id": "Q1", "text": text, "seen": "S1" })
            )]
        );
        s.keys.emit("\x03");
        assert_restored(&s, 0).await;
    });
}

#[test]
fn a_resize_after_scrolling_makes_a_refuse() {
    run(async {
        let (s, sent) = proposal_session(24, "pending", &long_note());
        reach_proposal(&s, "a approve").await;
        s.keys.emit("a");
        assert!(
            last_row(&s.out).starts_with("scroll through the whole effect before approving"),
            "{:?}",
            s.out.screen()
        );
        to_the_end(&s);
        s.out.rows.set(Some(23));
        s.out.resize();
        s.keys.emit("a");
        assert!(
            last_row(&s.out).starts_with("scroll through the whole effect before approving"),
            "{:?}",
            s.out.screen()
        );
        assert!(written(&sent).is_empty());
        s.keys.emit("\x03");
        assert_restored(&s, 0).await;
    });
}

#[test]
fn a_resize_during_confirm_resets_the_read_credit() {
    run(async {
        let (s, sent) = proposal_session(24, "pending", &long_note());
        reach_proposal(&s, "a approve").await;
        to_the_end(&s);
        s.keys.emit("a");
        assert!(
            last_row(&s.out).starts_with(APPROVING),
            "{:?}",
            s.out.screen()
        );
        s.out.rows.set(Some(23));
        s.out.resize();
        s.keys.emit("y");
        assert!(
            last_row(&s.out).starts_with("scroll through the whole effect before approving"),
            "{:?}",
            s.out.screen()
        );
        assert!(written(&sent).is_empty());
        for _ in 0..100 {
            s.keys.emit("\x1b[A");
        }
        to_the_end(&s);
        s.keys.emit("a");
        s.keys.emit("y");
        wait_for(|| !written(&sent).is_empty(), 2000).await;
        s.keys.emit("\x03");
        assert_restored(&s, 0).await;
    });
}

#[test]
fn a_suspended_board_fetch_does_not_block_a_decision() {
    run(async {
        let clock = Rc::new(Cell::new(now()));
        let fetches = Rc::new(Cell::new(0));
        let release: Rc<RefCell<Option<oneshot::Sender<()>>>> = Rc::default();
        let fetch: FetchFn = {
            let fetches = Rc::clone(&fetches);
            let release = Rc::clone(&release);
            Rc::new(move |_socket, _timeout| {
                fetches.set(fetches.get() + 1);
                let at = fetches.get();
                let (sender, receiver) = oneshot::channel();
                if at == 2 {
                    *release.borrow_mut() = Some(sender);
                }
                Box::pin(async move {
                    match at {
                        1 => Ok(busy()),
                        2 => {
                            let _ = receiver.await;
                            Err(FetchError::Failed("down".to_string()))
                        }
                        _ => Err(FetchError::Failed("down".to_string())),
                    }
                })
            })
        };
        let (call, sent) = recorded(question_item(json!([{ "key": "1a", "label": "main" }])));
        let s = session_with(Rc::clone(&clock), 80, 24, fetch, 100, Some(call));
        reach_question(&s).await;
        wait_for(|| fetches.get() >= 2, 2000).await;
        s.keys.emit("1a");
        s.keys.emit("\r");
        wait_for(|| shown(&s.out, "y confirms"), 2000).await;
        clock.set(now() + 9_900);
        s.keys.emit("y");
        wait_for(|| written(&sent).len() == 1, 2000).await;
        wait_for(|| shown(&s.out, "answered Q1"), 2000).await;
        if let Some(sender) = release.borrow_mut().take() {
            let _ = sender.send(());
        }
        wait_for(|| fetches.get() >= 3, 2000).await;
        s.keys.emit("\r");
        wait_for(|| shown(&s.out, "question Q1 · from"), 2000).await;
        s.keys.emit("1a");
        s.keys.emit("\r");
        wait_for(|| shown(&s.out, "y confirms"), 2000).await;
        clock.set(now() + 10_100);
        s.keys.emit("y");
        wait_for(|| shown(&s.out, "not sent"), 2000).await;
        assert_eq!(written(&sent).len(), 1, "the late confirm sent nothing");
        s.keys.emit("\x03");
        assert_restored(&s, 0).await;
    });
}

fn long_arg_item() -> Value {
    proposal_item("pending", &"x".repeat(400))
}

fn counted_proposal_fetch(fetches: &Rc<Cell<usize>>) -> FetchFn {
    let fetches = Rc::clone(fetches);
    let snapshot = pending_proposal();
    Rc::new(move |_socket, _timeout| {
        fetches.set(fetches.get() + 1);
        let reply = Ok(snapshot.clone());
        Box::pin(async move { reply })
    })
}

fn not_shown(out: &FakeOutput) -> bool {
    last_row(out).starts_with("scroll through the whole effect before approving")
}

#[test]
fn approves_only_once_every_line_has_been_drawn() {
    run(async {
        let (call, sent) = recorded(long_arg_item());
        let fetches = Rc::new(Cell::new(0));
        let s = session_with(
            Rc::new(Cell::new(now())),
            80,
            12,
            counted_proposal_fetch(&fetches),
            20,
            Some(call),
        );
        reach_proposal(&s, "a approve").await;
        s.keys.emit("a");
        assert!(not_shown(&s.out), "{:?}", s.out.screen());
        to_the_end(&s);
        let before = fetches.get();
        wait_for(|| fetches.get() >= before + 2, 2000).await;
        s.keys.emit("a");
        assert!(
            last_row(&s.out).starts_with(APPROVING),
            "{:?}",
            s.out.screen()
        );
        s.keys.emit("n");
        s.out.columns.set(Some(79));
        s.out.resize();
        s.keys.emit("a");
        assert!(
            not_shown(&s.out),
            "a rewrap starts over: {:?}",
            s.out.screen()
        );
        for _ in 0..100 {
            s.keys.emit("\x1b[A");
        }
        to_the_end(&s);
        s.keys.emit("a");
        assert!(
            last_row(&s.out).starts_with(APPROVING),
            "{:?}",
            s.out.screen()
        );
        s.out.columns.set(Some(80));
        s.out.resize();
        assert!(
            last_row(&s.out).starts_with(APPROVING),
            "{:?}",
            s.out.screen()
        );
        s.keys.emit("y");
        assert!(not_shown(&s.out), "{:?}", s.out.screen());
        assert!(written(&sent).is_empty());
        s.keys.emit("\x03");
        assert_restored(&s, 0).await;
    });
}

#[test]
fn credits_no_row_when_the_size_changes_during_a_write() {
    for (rows, changed) in [(12, Some(15)), (40, Some(12)), (40, None)] {
        run(async move {
            let (call, sent) = recorded(proposal_item("pending", &long_note()));
            let snapshot = pending_proposal();
            let s = session_timed(
                Rc::new(Cell::new(now())),
                80,
                rows,
                fetch_with(move || Ok(snapshot.clone())),
                60_000,
                Some(gated(call)),
                60_000,
            );
            wait_for(|| header_of(&s.out).contains(" · live"), 2000).await;
            if let Some(changed) = changed {
                s.out
                    .rows_after
                    .replace(Some(("a approve".to_string(), changed)));
            }
            s.keys.emit("\r");
            wait_for(|| shown(&s.out, "fake.post"), 2000).await;
            s.keys.emit("\r");
            wait_for(|| shown(&s.out, "a approve"), 2000).await;
            if changed.is_none() {
                s.keys.emit(" ");
                s.out.resize();
            }
            to_the_end(&s);
            s.keys.emit("a");
            assert!(
                not_shown(&s.out),
                "{rows} -> {changed:?}: {:?}",
                s.out.screen()
            );
            for _ in 0..100 {
                s.keys.emit("\x1b[A");
            }
            to_the_end(&s);
            s.keys.emit("a");
            assert!(
                last_row(&s.out).starts_with(APPROVING),
                "{rows} -> {changed:?}: {:?}",
                s.out.screen()
            );
            assert!(written(&sent).is_empty());
            s.keys.emit("\x03");
            assert_restored(&s, 0).await;
        });
    }
}

#[test]
fn refuses_every_decision_while_the_item_draws_as_an_error() {
    let broken = "cannot decide: the cockpit could not draw this item whole";
    run(async move {
        let zone = Rc::new(RefCell::new("Mars/Olympus".to_string()));
        let zoned = Rc::clone(&zone);
        let (call, sent) = recorded(proposal_item("pending", "short"));
        let s = session_with(
            Rc::new(Cell::new(now())),
            80,
            30,
            fetch_with(move || {
                let mut snapshot = pending_proposal();
                snapshot["timezone"] = json!(zoned.borrow().clone());
                Ok(snapshot)
            }),
            20,
            Some(call),
        );
        wait_for(|| header_of(&s.out).contains(" · live"), 2000).await;
        s.keys.emit("\r");
        wait_for(|| shown(&s.out, "fake.post"), 2000).await;
        s.keys.emit("\r");
        wait_for(|| shown(&s.out, "cannot draw the item"), 2000).await;
        for key in ["a", "x"] {
            s.keys.emit(key);
            assert_eq!(last_row(&s.out), broken, "{key}");
        }
        *zone.borrow_mut() = "UTC".to_string();
        wait_for(|| shown(&s.out, "expires"), 2000).await;
        s.keys.emit("a");
        assert!(
            last_row(&s.out).starts_with(APPROVING),
            "{:?}",
            s.out.screen()
        );
        s.out.columns.set(Some(12));
        s.out.resize();
        s.keys.emit("y");
        let screen = s.out.screen();
        let tail = screen[screen.len().saturating_sub(5)..].join(" ");
        assert!(
            tail.contains("widen the pane to 20 columns to decide"),
            "{screen:?}"
        );
        assert!(written(&sent).is_empty());
        let methods: Vec<String> = sent.borrow().iter().map(|(m, _)| m.clone()).collect();
        assert!(methods.iter().all(|method| method == "item"), "{methods:?}");
        s.keys.emit("\x03");
        assert_restored(&s, 0).await;
    });
}

#[test]
fn shows_a_call_that_throws_as_a_refusal_and_draws_nothing_once_stopped() {
    run(async {
        let (release, held) = oneshot::channel::<()>();
        let held = Rc::new(RefCell::new(Some(held)));
        let calls = Rc::new(Cell::new(0));
        let counted = Rc::clone(&calls);
        let call: CallFn = Rc::new(move |_socket, method, _params| {
            let item = method == "item";
            if !item {
                counted.set(counted.get() + 1);
            }
            let first = counted.get() == 1;
            let receiver = if item || first {
                None
            } else {
                held.borrow_mut().take()
            };
            Box::pin(async move {
                if item {
                    return Ok(question_item(json!([{ "key": "1a", "label": "main" }])));
                }
                if first {
                    return Err("socket closed".to_string());
                }
                if let Some(receiver) = receiver {
                    let _ = receiver.await;
                }
                Ok(json!({}))
            })
        });
        let s = session_with(
            Rc::new(Cell::new(now())),
            80,
            24,
            fetch_with(|| Ok(busy())),
            60_000,
            Some(call),
        );
        reach_question(&s).await;
        s.keys.emit("1a");
        s.keys.emit("\r");
        wait_for(|| shown(&s.out, "y confirms"), 2000).await;
        s.keys.emit("y");
        wait_for(|| shown(&s.out, "fleet control: socket closed"), 2000).await;
        s.keys.emit("1a");
        s.keys.emit("\r");
        wait_for(|| shown(&s.out, "y confirms"), 2000).await;
        s.keys.emit("y");
        wait_for(|| calls.get() == 2, 2000).await;
        assert!(
            shown(&s.out, "waiting for the daemon"),
            "{:?}",
            s.out.screen()
        );
        s.keys.emit("\x03");
        assert_restored(&s, 0).await;
        let drawn = s.out.text();
        let _ = release.send(());
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(s.out.text(), drawn, "nothing drawn after the stop");
        assert_eq!(calls.get(), 2);
    });
}

fn stripped(stream: &str) -> String {
    let escapes = regex::Regex::new(r"\x1b\[[0-9;?]*[A-Za-z]").expect("valid pattern");
    escapes.replace_all(stream, "").into_owned()
}

fn no_control(text: &str) -> bool {
    !regex::Regex::new(r"[\p{Cc}\p{Cf}]")
        .expect("valid pattern")
        .is_match(text.replace(['\r', '\n'], "").as_str())
}

const EVIL: &str = "a\u{1b}[31m\u{9b}b\u{202e}c\u{200b}d";

#[test]
fn escapes_the_daemon_text_in_the_stream() {
    run(async {
        let mut snapshot = with(
            &empty(),
            needs_with(json!({
                "questions": { "items": [question("Q1", "t1", EVIL)], "more": 0 },
                "blocked": {
                    "items": [{ "session": "s9", "name": EVIL, "agent": null, "since": null }],
                    "more": 0,
                },
            })),
        );
        snapshot["threads"] = json!({
            "items": [thread("t1", EVIL, json!({ "error": EVIL, "wake": EVIL }))],
            "more": 0,
        });
        let item = json!({
            "kind": "question",
            "question": {
                "id": "Q1",
                "from": { "agent": EVIL },
                "project": null,
                "text": EVIL,
                "options": [{ "key": "1a", "label": EVIL }],
                "status": "open",
                "createdAt": iso(now()),
                "seen": "S1",
                "answer": null,
            },
        });
        let (call, _sent) = recorded(item);
        let s = session_with(
            Rc::new(Cell::new(now())),
            100,
            40,
            fetch_with(move || Ok(snapshot.clone())),
            60_000,
            Some(call),
        );
        wait_for(|| header_of(&s.out).contains(" · live"), 2000).await;
        let body = |s: &Session| {
            let stream = s.out.text();
            stripped(stream.split("\u{1b}[?1049h").nth(1).expect("entered"))
        };
        assert!(no_control(&body(&s)));
        assert!(s.out.screen().join("\n").contains("[31m"));
        s.keys.emit("\r");
        wait_for(|| shown(&s.out, "question Q1"), 2000).await;
        s.keys.emit("\r");
        wait_for(|| shown(&s.out, "options:"), 2000).await;
        assert!(no_control(&body(&s)));
        s.keys.emit("1a");
        s.keys.emit("\r");
        wait_for(|| shown(&s.out, "y confirms"), 2000).await;
        assert!(no_control(&body(&s)));
        s.keys.emit("\x03");
        assert_restored(&s, 0).await;
    });
}

#[test]
fn stops_for_good_when_a_frame_write_fails() {
    run(async {
        let (s, sent) = decide_session(
            Rc::new(Cell::new(now())),
            question_item(json!([{ "key": "1a", "label": "main" }])),
        );
        wait_for(|| header_of(&s.out).contains(" · live"), 2000).await;
        s.out
            .fail_on_frame
            .set(Some(s.out.frames_written.get() + 1));
        s.keys.emit("\r");
        assert_eq!(s.running.done().await, 1);
        assert!(s.out.text().ends_with(LEAVE));
        let text = s.out.text();
        for key in ["\r", "1a", "y", "r"] {
            s.keys.emit(key);
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(s.out.text(), text);
        assert!(sent.borrow().is_empty(), "{:?}", sent.borrow());
    });
}

const FILLER: usize = 18;

/// One snapshot at 80x24: two questions of one thread, a pane blocked on a
/// thread and one alone, a proposal, an unknown effect, a trust step, a cut
/// blocked list and more panes than a screen holds.
fn reach_fixture() -> Value {
    let pane = |session: &str, name: &str| json!({ "session": session, "name": name, "agent": null, "since": iso(now() - 2 * MINUTE) });
    let blocked: Vec<Value> = [pane("s1", "login"), pane("s9", "deploy")]
        .into_iter()
        .chain((1..=FILLER).map(|n| pane(&format!("f{n}"), &format!("filler{n}"))))
        .collect();
    let effect = |id: &str, tool: &str| {
        json!({
            "id": id, "agent": "alpha", "tool": tool, "summary": format!("send {id}"),
            "expiresAt": iso(now() + 30 * MINUTE),
        })
    };
    let mut snapshot = with(
        &busy(),
        needs_with(json!({
            "questions": {
                "items": [
                    question("Q1", "t1", "Which base?"),
                    question("Q2", "t1", "Which branch?"),
                ],
                "more": 0,
            },
            "proposals": { "items": [effect("P1", "fake.post")], "more": 0 },
            "unknown": { "items": [effect("U1", "fake.send")], "more": 0 },
            "blocked": { "items": blocked, "more": 3 },
            "trust": { "items": [{ "project": "p1", "repo": "/p/repo" }], "more": 0 },
        })),
    );
    snapshot["threads"]["items"][0]["session"] = json!("s1");
    snapshot
}

fn reach_session() -> (Session, Sent) {
    let sent: Sent = Rc::default();
    let log = Rc::clone(&sent);
    let call = call_with(move |method, params| {
        log.borrow_mut().push((method.to_string(), params.clone()));
        match (method, params["id"].as_str()) {
            ("jump", _) => Ok(json!({ "name": "deploy" })),
            ("item", Some(id)) if id.starts_with('Q') => Ok(question_item(json!([]))),
            ("item", _) => Ok(proposal_item("pending", "short")),
            _ => Ok(json!({})),
        }
    });
    let snapshot = reach_fixture();
    let s = session_with(
        Rc::new(Cell::new(now())),
        80,
        24,
        fetch_with(move || Ok(snapshot.clone())),
        60_000,
        Some(call),
    );
    (s, sent)
}

async fn reach_list(s: &Session) {
    wait_for(|| header_of(&s.out).contains(" · live"), 2000).await;
    s.keys.emit("\r");
    wait_for(|| shown(&s.out, "question Q1"), 2000).await;
}

fn calls(sent: &Sent) -> Vec<(String, Value)> {
    sent.borrow().clone()
}

#[test]
fn the_main_you_panel_is_cut_but_the_you_list_lists_every_need_in_order() {
    run(async {
        let (s, sent) = reach_session();
        wait_for(|| header_of(&s.out).contains(" · live"), 2000).await;
        assert!(shown(&s.out, "more"), "{:?}", s.out.screen());
        assert!(!shown(&s.out, "trust"), "{:?}", s.out.screen());
        s.keys.emit("\r");
        wait_for(|| shown(&s.out, "question Q1"), 2000).await;
        let mut seen: Vec<String> = Vec::new();
        for _ in 0..30 {
            for row in s.out.screen() {
                let row = row.trim_start_matches(['>', ' ']).to_string();
                if !row.is_empty() && !seen.contains(&row) {
                    seen.push(row);
                }
            }
            s.keys.emit("j");
        }
        let at = |needle: &str| {
            seen.iter()
                .position(|row| row.starts_with(needle))
                .unwrap_or_else(|| panic!("{needle} never listed: {seen:?}"))
        };
        let order = [
            "question Q1",
            "question Q2",
            "proposal P1",
            "unknown  U1",
            "blocked  s1",
            "blocked  s9",
            "blocked  f1 ",
            "blocked  f18",
            "blocked: 3 more not listed",
            "trust ",
        ];
        let positions: Vec<usize> = order.iter().map(|needle| at(needle)).collect();
        assert!(
            positions.windows(2).all(|pair| pair[0] < pair[1]),
            "{seen:?}"
        );
        let screen = s.out.screen();
        assert!(!shown(&s.out, "question Q1"), "scrolled: {screen:?}");
        assert!(
            screen.iter().any(|row| row.starts_with("> trust")),
            "the last need is selected: {screen:?}"
        );
        assert!(calls(&sent).is_empty());
        s.keys.emit("\x03");
        assert_restored(&s, 0).await;
    });
}

#[test]
fn enter_on_each_need_sends_only_what_its_kind_allows() {
    let last = 7 + FILLER;
    let cases: Vec<(usize, Vec<(&str, Value)>)> = vec![
        (0, vec![("item", json!({ "id": "Q1" }))]),
        (1, vec![("item", json!({ "id": "Q2" }))]),
        (2, vec![("item", json!({ "id": "P1" }))]),
        (3, vec![("item", json!({ "id": "U1" }))]),
        (4, vec![("jump", json!({ "session": "s1" }))]),
        (5, vec![("jump", json!({ "session": "s9" }))]),
        (
            6 + FILLER - 1,
            vec![("jump", json!({ "session": format!("f{FILLER}") }))],
        ),
        (6 + FILLER, vec![]),
        (last, vec![]),
    ];
    for (index, want) in cases {
        run(async move {
            let (s, sent) = reach_session();
            reach_list(&s).await;
            for _ in 0..index {
                s.keys.emit("j");
            }
            s.keys.emit("\r");
            if want.is_empty() {
                tokio::time::sleep(Duration::from_millis(150)).await;
            } else {
                wait_for(|| calls(&sent).len() >= want.len(), 2000).await;
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            let want: Vec<(String, Value)> = want
                .into_iter()
                .map(|(method, params)| (method.to_string(), params))
                .collect();
            assert_eq!(calls(&sent), want, "entry {index}: {:?}", s.out.screen());
            assert!(
                !shown(&s.out, "y confirms"),
                "entry {index}: {:?}",
                s.out.screen()
            );
            s.keys.emit("\x03");
            assert_restored(&s, 0).await;
        });
    }
}

mod journal_panel {
    use super::*;
    use fleet::control::journal::{Journal, TimelineFn, TimelineFuture};
    use fleet::control::picture::{Tab, View, control_screen};

    const LIMIT: i64 = 500;

    /// A fake daemon journal: events `1..=count`, each drawn as `<tag><seq>x`.
    struct Db {
        epoch: String,
        tag: String,
        count: i64,
        fail: bool,
        answer_ms: u64,
        silent: bool,
        calls: Vec<Value>,
    }

    fn db(answer_ms: u64) -> Rc<RefCell<Db>> {
        Rc::new(RefCell::new(Db {
            epoch: "A".into(),
            tag: "a".into(),
            count: 0,
            fail: false,
            answer_ms,
            silent: false,
            calls: Vec::new(),
        }))
    }

    /// The daemon's `timeline`, answered `answer_ms` after the read.
    fn timeline(db: &Rc<RefCell<Db>>) -> TimelineFn {
        let db = Rc::clone(db);
        Rc::new(move |_socket, params| -> TimelineFuture {
            let (reply, wait, silent) = {
                let mut db = db.borrow_mut();
                db.calls.push(params.clone());
                let foreign = params["epoch"]
                    .as_str()
                    .is_some_and(|epoch| epoch != db.epoch);
                let given = params["after"].as_i64();
                let reset = foreign || given.is_some_and(|a| a > db.count);
                let cursor = given.filter(|_| !reset);
                let after = cursor.unwrap_or(0);
                let first = (after + 1).max(db.count - LIMIT + 1);
                let events: Vec<Value> = (first..=db.count)
                    .map(|seq| {
                        json!({"seq": seq, "at": iso(now()), "kind": "wake",
                            "thread": null, "subject": "k", "text": format!("{}{seq}x", db.tag)})
                    })
                    .collect();
                let skipped = (first - after - 1).max(0);
                let next = if events.is_empty() {
                    cursor
                } else {
                    Some(db.count)
                };
                let reply = if db.fail {
                    Err("daemon refused".to_string())
                } else {
                    Ok(json!({"epoch": db.epoch, "events": events, "next": next,
                        "skipped": skipped, "reset": reset}))
                };
                (reply, db.answer_ms, db.silent)
            };
            Box::pin(async move {
                if silent {
                    std::future::pending::<()>().await;
                }
                tokio::time::sleep(Duration::from_millis(wait)).await;
                reply
            })
        })
    }

    fn open(db: &Rc<RefCell<Db>>, rows: usize, log: Option<PathBuf>) -> Session {
        let keys = fake_input();
        let out = fake_output(Some(120), Some(rows));
        let clock = Rc::new(Cell::new(now()));
        let running = start_control(ControlOptions {
            socket: PathBuf::from("/s"),
            call: None,
            fetch: Some(Rc::new(|_, _| Box::pin(async { Ok(empty()) }))),
            input: keys.clone(),
            output: out.clone(),
            on: Rc::new(|_, _| {}),
            now: Some(Rc::new({
                let clock = Rc::clone(&clock);
                move || clock.get()
            })),
            repaint_ms: None,
            fetch_every_ms: Some(2_000),
            timeline: Some(timeline(db)),
            timeline_every_ms: None,
            log_path: log,
            series: Some(series_with(|| Ok(fixed_series()))),
            series_every_ms: None,
            open: None,
            color: false,
            truecolor: false,
        });
        Session {
            keys,
            out,
            opened: Rc::default(),
            signals: Rc::default(),
            clock,
            running,
        }
    }

    async fn pass(ms: u64) {
        for _ in 0..ms / 10 {
            tokio::time::advance(Duration::from_millis(10)).await;
            tokio::task::yield_now().await;
        }
    }

    /// Virtual ms from now until `token` is drawn, `None` after `limit_ms`.
    async fn until_drawn(s: &Session, token: &str, limit_ms: u64) -> Option<u64> {
        for step in 0..limit_ms / 10 {
            if s.out.text().contains(token) {
                return Some(step * 10);
            }
            pass(10).await;
        }
        None
    }

    fn drawn(s: &Session) -> String {
        s.out.screen().join("\n")
    }

    fn events_drawn(s: &Session) -> usize {
        drawn(s)
            .lines()
            .filter(|row| row.contains(" wake "))
            .count()
    }

    /// `backlog` events arrive at once while each read takes `answer_ms`.
    fn draws_a_backlog(answer_ms: u64, backlog: i64, skipped: i64) {
        run(async move {
            tokio::time::pause();
            let db = db(answer_ms);
            db.borrow_mut().count = 1;
            let s = open(&db, 1600, None);
            assert!(until_drawn(&s, "a1x", 2_000).await.is_some());
            // Just after a read, the worst moment.
            pass(1_010).await;
            db.borrow_mut().count = 1 + backlog;
            let newest = format!("a{}x", 1 + backlog);
            let waited = until_drawn(&s, &newest, 3_000).await.expect("drawn");
            assert!(waited < 2_000 - 10, "{backlog}: drawn after {waited} ms");
            if answer_ms == 100 {
                assert!(waited <= 1_100);
            }
            pass(3_000).await;
            let screen = drawn(&s);
            let line = format!("... {skipped} earlier events not shown");
            assert_eq!(screen.contains(&line), skipped > 0, "{backlog}\n{screen}");
            assert!(!screen.contains("... 0 earlier"));
            // The newest 500, none twice, the older event counted once it leaves.
            assert_eq!(events_drawn(&s) as i64, 500.min(1 + backlog), "{backlog}");
            assert_eq!(screen.contains("a1x"), backlog < 500, "{backlog}");
            s.running.stop(0);
        });
    }

    #[test]
    fn a_backlog_draws_its_newest_event_within_2_s_and_the_skip_line_only_past_the_limit() {
        draws_a_backlog(100, 499, 0);
        draws_a_backlog(100, 500, 1);
    }

    #[test]
    fn a_backlog_read_slowly_draws_its_newest_event_within_2_s() {
        draws_a_backlog(390, 500, 1);
        draws_a_backlog(390, 501, 2);
    }

    #[test]
    fn a_long_backlog_read_slowly_draws_its_newest_event_within_2_s() {
        draws_a_backlog(390, 15_000, 14_501);
    }

    #[test]
    fn a_failed_poll_keeps_the_cursor_and_the_events_and_the_next_one_counts_both_bursts() {
        run(async {
            tokio::time::pause();
            let db = db(10);
            db.borrow_mut().count = 1;
            let s = open(&db, 1600, None);
            assert!(until_drawn(&s, "a1x", 2_000).await.is_some());
            pass(1_000).await;
            db.borrow_mut().fail = true;
            db.borrow_mut().count = 301;
            pass(2_000).await;
            let screen = drawn(&s);
            assert!(
                screen.contains("Journal · stale") && screen.contains("a1x"),
                "{screen}"
            );
            db.borrow_mut().count = 601;
            db.borrow_mut().fail = false;
            pass(1_100).await;
            let screen = drawn(&s);
            assert!(
                screen.contains("... 101 earlier events not shown"),
                "{screen}"
            );
            assert!(!screen.contains("stale"));
            assert_eq!(events_drawn(&s), 500);
            let calls = db.borrow().calls.clone();
            let failed = calls.iter().rev().nth(1).expect("a call");
            assert_eq!(failed["after"], 1);
            assert_eq!(failed["epoch"], "A");
            s.running.stop(0);
        });
    }

    #[test]
    fn a_new_epoch_drops_the_list_once_whatever_its_newest_seq() {
        for new_count in [2, 5, 9, 0] {
            run(async move {
                tokio::time::pause();
                let db = db(10);
                db.borrow_mut().count = 5;
                let s = open(&db, 100, None);
                assert!(until_drawn(&s, "a5x", 2_000).await.is_some());
                {
                    let mut db = db.borrow_mut();
                    db.epoch = "B".into();
                    db.tag = "b".into();
                    db.count = new_count;
                }
                pass(1_500).await;
                let screen = drawn(&s);
                assert!(
                    !screen.contains("a1x") && !screen.contains("a5x"),
                    "{new_count}\n{screen}"
                );
                assert_eq!(
                    events_drawn(&s),
                    new_count as usize,
                    "{new_count}\n{screen}"
                );
                if new_count == 0 {
                    assert!(screen.contains("no event yet"));
                }
                let before = db.borrow().calls.len();
                pass(3_000).await;
                assert_eq!(events_drawn(&s), new_count as usize);
                for call in &db.borrow().calls[before..] {
                    assert_eq!(call["epoch"], "B", "the new epoch is kept");
                }
                s.running.stop(0);
            });
        }
    }

    #[test]
    fn a_burst_after_an_empty_poll_still_counts_what_it_skips() {
        run(async {
            tokio::time::pause();
            let db = db(10);
            let s = open(&db, 1600, None);
            pass(1_500).await;
            assert!(drawn(&s).contains("no event yet"));
            db.borrow_mut().count = 700;
            pass(1_100).await;
            let screen = drawn(&s);
            assert!(
                screen.contains("... 200 earlier events not shown"),
                "{screen}"
            );
            assert_eq!(events_drawn(&s), 500);
            let calls = db.borrow().calls.clone();
            assert_eq!(calls[0].get("after"), None, "no epoch yet");
            assert_eq!(calls[1]["after"], 0, "{calls:?}");
            s.running.stop(0);
        });
    }

    #[test]
    fn a_short_panel_keeps_the_skip_line_on_its_first_row() {
        for (count, backlog, counted) in [
            (1, 15_000, 15_001),
            (40, 0, 40),
            (600, 0, 600),
            (600, 1, 601),
        ] {
            run(async move {
                tokio::time::pause();
                let db = db(10);
                db.borrow_mut().count = count;
                let s = open(&db, 24, None);
                let first = format!("a{count}x");
                assert!(until_drawn(&s, &first, 2_000).await.is_some());
                pass(1_000).await;
                db.borrow_mut().count = count + backlog;
                pass(2_000).await;
                let rows = s.out.screen();
                let title = rows
                    .iter()
                    .position(|row| row.contains("─ Journal "))
                    .expect("panel");
                let marker = inner(&rows[title + 1]);
                let hidden: i64 = marker
                    .strip_prefix("... ")
                    .and_then(|rest| rest.strip_suffix(" earlier events not shown"))
                    .and_then(|n| n.parse().ok())
                    .unwrap_or_else(|| panic!("{count}: {marker}\n{}", rows.join("\n")));
                assert!(hidden > 0, "{count}: {marker}");
                let shown = rows[title + 2..]
                    .iter()
                    .filter(|row| row.contains(" wake "))
                    .count() as i64;
                assert_eq!(hidden + shown, counted, "{count}: every event counted once");
                let newest = format!("a{}x", count + backlog);
                assert!(rows.iter().any(|row| row.contains(&newest)), "{count}");
                s.running.stop(0);
            });
        }
    }

    #[test]
    fn the_timeline_transport_gives_up_at_its_deadline() {
        let dir = temp_dir();
        let socket = dir.path().join("silent.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        let held = std::thread::spawn(move || listener.accept().map(|(stream, _)| stream));
        let started = std::time::Instant::now();
        let reply = run(fleet::board::run::call_daemon_within(
            &socket,
            "timeline",
            &json!({}),
            200,
        ));
        let took = started.elapsed();
        assert!(reply.is_err(), "{reply:?}");
        assert!(took < Duration::from_millis(2_000), "{took:?}");
        drop(held.join());
    }

    #[test]
    fn one_timeline_call_is_in_flight_and_the_board_keeps_going() {
        run(async {
            tokio::time::pause();
            let db = db(10);
            db.borrow_mut().silent = true;
            let s = open(&db, 40, None);
            pass(3_500).await;
            assert_eq!(db.borrow().calls.len(), 1);
            assert!(header_of(&s.out).contains(" live"), "{}", header_of(&s.out));
            s.running.stop(0);
        });
    }

    #[test]
    fn the_journal_draws_below_the_overview_panels_and_says_when_empty() {
        run(async {
            tokio::time::pause();
            let db = db(10);
            let s = open(&db, 30, None);
            pass(1_500).await;
            let rows = s.out.screen();
            let title = rows
                .iter()
                .position(|row| row.contains("─ Journal "))
                .expect("panel");
            assert_eq!(inner(&rows[title + 1]), "no event yet");
            assert!(
                rows.iter()
                    .position(|row| row.contains("─ Failing "))
                    .expect("failing")
                    < title
            );
            db.borrow_mut().count = 2;
            pass(1_100).await;
            let rows = s.out.screen();
            let row = rows.iter().find(|row| row.contains("a2x")).expect("event");
            assert!(
                row.trim().starts_with("12:00:00 wake") || row.contains("wake"),
                "{row}"
            );
            s.running.stop(0);
        });
    }

    #[test]
    fn l_tails_the_daemon_log_through_a_rotation_and_a_missing_file() {
        run(async {
            tokio::time::pause();
            let dir = temp_dir();
            let path = dir.path().join("daemon.log");
            std::fs::write(&path, "one\ntwo\nthree\n").unwrap();
            let db = db(10);
            let s = open(&db, 24, Some(path.clone()));
            pass(300).await;
            assert!(header_of(&s.out).contains("live"));
            s.keys.emit("l");
            pass(200).await;
            let screen = drawn(&s);
            assert!(
                screen.contains("three") && screen.contains("[6 Log]"),
                "{screen}"
            );
            let rotated = dir.path().join("daemon.log.new");
            std::fs::write(&rotated, "rotated\n").unwrap();
            std::fs::rename(&rotated, &path).unwrap();
            pass(1_100).await;
            let screen = drawn(&s);
            assert!(
                screen.contains("rotated") && !screen.contains("three"),
                "{screen}"
            );
            std::fs::write(&path, "x\n").unwrap();
            pass(1_100).await;
            assert!(!drawn(&s).contains("rotated"));
            std::fs::remove_file(&path).unwrap();
            pass(1_100).await;
            assert!(drawn(&s).contains(&format!("no daemon log at {}", path.display())));
            s.keys.emit("l");
            pass(200).await;
            assert!(drawn(&s).contains("[1 Overview]"));
            s.keys.emit("l");
            pass(100).await;
            assert!(drawn(&s).contains("[6 Log]"));
            // A lone Esc, with nothing after it, is let go after its wait.
            s.keys.emit("\u{1b}");
            pass(200).await;
            assert!(drawn(&s).contains("[1 Overview]"));
            s.running.stop(0);
        });
    }

    /// A Journal that polled three events once: a source, a relay step on
    /// `thread`, then a failed CI run on it, the newest.
    fn three_events(thread: Value) -> Rc<Journal> {
        let page = json!({"epoch": "A", "next": 9, "skipped": 0, "reset": false, "events": [
            {"seq": 7, "at": iso(now() - 120_000), "kind": "source", "thread": null,
                "subject": "linear:ENG-1", "text": "linear ENG-1 new"},
            {"seq": 8, "at": iso(now() - 60_000), "kind": "relay", "thread": thread,
                "subject": "judging", "text": "planning -> judging"},
            {"seq": 9, "at": iso(now()), "kind": "ci", "thread": thread,
                "subject": "#12", "text": "failed abc1234"},
        ]});
        let journal = Rc::new(Journal::new(Rc::new(
            move |_socket, _params| -> TimelineFuture {
                let page = page.clone();
                Box::pin(async move { Ok(page) })
            },
        )));
        run({
            let journal = Rc::clone(&journal);
            async move {
                journal
                    .poll(PathBuf::from("/s"), || {})
                    .expect("started")
                    .await
                    .expect("polled");
            }
        });
        journal
    }

    /// `tab` at `width` x `rows` with `journal`, as plain rows.
    fn journal_screen(
        snapshot: &Value,
        journal: &Journal,
        activity: Option<&Activity>,
        tab: Tab,
        (width, rows): (usize, usize),
    ) -> Vec<String> {
        let snapshot = snap(snapshot);
        control_screen(
            &Look {
                snapshot: Some(&snapshot),
                fresh_at: now(),
                now: now(),
                problem: None,
                width,
                rows: Some(rows),
                activity,
            },
            &View {
                tab,
                cursor: 0,
                notice: None,
            },
            Some(journal),
            &|_| Vec::new(),
        )
        .rows
        .iter()
        .map(|row| {
            row.iter()
                .map(|part| part.text())
                .collect::<String>()
                .trim_end()
                .to_string()
        })
        .collect()
    }

    /// Before the first snapshot the wide Overview keeps its waiting line
    /// above the Journal.
    #[test]
    fn the_wide_overview_says_it_waits_for_the_first_snapshot() {
        let journal = three_events(Value::Null);
        let rows: Vec<String> = control_screen(
            &Look {
                snapshot: None,
                fresh_at: 0,
                now: now(),
                problem: None,
                width: 120,
                rows: Some(24),
                activity: None,
            },
            &View {
                tab: Tab::Overview,
                cursor: 0,
                notice: None,
            },
            Some(&journal),
            &|_| Vec::new(),
        )
        .rows
        .iter()
        .map(|row| row.iter().map(|part| part.text()).collect())
        .collect();
        assert!(
            rows.iter()
                .any(|row| row.contains("waiting for the first snapshot")),
            "{rows:#?}"
        );
        assert!(
            rows.iter().any(|row| row.contains("─ Journal ")),
            "{rows:#?}"
        );
    }

    /// The Journal panel and a relay line, as drawn at 30 rows.
    #[test]
    fn the_journal_and_a_relay_line_match_their_goldens() {
        let mut snapshot = busy();
        snapshot["threads"]["items"][0]["relay"] =
            json!({"phase": "judging", "runs": 2, "runCap": 6});
        let journal = three_events(snapshot["threads"]["items"][0]["id"].clone());
        for width in [80, 120] {
            let rows = journal_screen(&snapshot, &journal, None, Tab::Overview, (width, 30));
            golden(
                &format!("journal-{width}x30.txt"),
                &format!("{}\n", rows.join("\n")),
            );
        }
    }

    /// At the smallest height, Overview keeps Failing over the Journal and
    /// the Activity tab keeps the Journal title and its newest event.
    #[test]
    fn short_screens_keep_failing_on_overview_and_the_journal_on_activity() {
        let snapshot = busy();
        let journal = three_events(snapshot["threads"]["items"][0]["id"].clone());
        for width in [80, 120] {
            let rows = journal_screen(&snapshot, &journal, None, Tab::Overview, (width, 10));
            assert_eq!(rows.len(), 10, "{rows:#?}");
            assert!(
                rows.iter().any(|row| row.contains("─ Failing 1 ")),
                "{rows:#?}"
            );
            assert!(rows.iter().any(|row| row.contains("billing")), "{rows:#?}");
        }
        // A failed refresh adds the trouble line and leaves five body rows.
        let snapshot_value = snap(&snapshot);
        for width in [80, 120] {
            let rows: Vec<String> = control_screen(
                &Look {
                    snapshot: Some(&snapshot_value),
                    fresh_at: now(),
                    now: now(),
                    problem: Some(&Problem::Failed("timeout".into())),
                    width,
                    rows: Some(10),
                    activity: None,
                },
                &View {
                    tab: Tab::Overview,
                    cursor: 0,
                    notice: None,
                },
                Some(&journal),
                &|_| Vec::new(),
            )
            .rows
            .iter()
            .map(|row| row.iter().map(|part| part.text()).collect::<String>())
            .collect();
            assert_eq!(rows.len(), 10, "{rows:#?}");
            assert!(rows.iter().any(|row| row.contains("billing")), "{rows:#?}");
        }
        // Two failed CI runs keep one of them and the count over the Journal.
        let mut two = busy();
        two["threads"]["items"].as_array_mut().unwrap().push(thread(
            "t4",
            "payroll",
            json!({
                "pr": { "number": 15, "state": "OPEN", "waiting": "checks failed" },
                "checks": "failed",
            }),
        ));
        for (width, height) in [(80, 13), (80, 10), (120, 10)] {
            let rows = journal_screen(&two, &journal, None, Tab::Overview, (width, height));
            assert!(
                rows.iter().any(|row| row.contains("─ Failing 2 ")),
                "{rows:#?}"
            );
            assert!(
                rows.iter()
                    .any(|row| row.contains("billing failed") || row.contains("payroll failed")),
                "{rows:#?}"
            );
        }
        // A dropped Journal gives its rows back to the panels.
        let rows = journal_screen(&snapshot, &journal, None, Tab::Overview, (80, 12));
        assert!(
            !rows.iter().any(|row| row.starts_with("─ Journal")),
            "{rows:#?}"
        );
        for token in ["login", "deploy", "in progress", "billing"] {
            assert!(
                rows.iter().any(|row| row.contains(token)),
                "{token}: {rows:#?}"
            );
        }
        let activity = live_activity();
        for width in [80, 120] {
            let rows = journal_screen(
                &snapshot,
                &journal,
                Some(&activity),
                Tab::Activity,
                (width, 10),
            );
            assert_eq!(rows.len(), 10, "{rows:#?}");
            assert!(
                rows.iter().any(|row| row.contains("─ Journal ")),
                "{rows:#?}"
            );
            assert!(
                rows.iter().any(|row| row.contains("failed abc1234")),
                "{rows:#?}"
            );
        }
    }

    #[test]
    fn the_log_tail_keeps_a_last_line_longer_than_its_window() {
        let dir = temp_dir();
        let path = dir.path().join("daemon.log");
        let long = "y".repeat(300 * 1024);
        std::fs::write(&path, format!("old\n{long}")).unwrap();
        let lines = fleet::control::log::tail(&path, 5);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].len(), 256 * 1024);
        std::fs::write(&path, format!("{long}\nlast\n")).unwrap();
        assert_eq!(
            fleet::control::log::tail(&path, 5),
            vec!["last".to_string()]
        );
    }

    #[test]
    fn once_draws_no_journal_and_a_relay_line_names_its_phase() {
        let mut snapshot = busy();
        snapshot["threads"]["items"][0]["relay"] =
            json!({"phase": "judging", "runs": 2, "runCap": 6});
        snapshot["threads"]["items"][1]["relay"] =
            json!({"phase": "implementing", "runs": 3, "runCap": 6});
        let rows = picture(&snapshot, 120, None);
        assert!(rows.iter().all(|row| !row.contains("Journal")));
        assert!(
            rows.iter()
                .any(|row| row.contains("relay    login   judging 2/6")),
            "{rows:?}"
        );
        let implementing = rows
            .iter()
            .find(|row| row.contains("implementing"))
            .expect("row");
        assert!(!implementing.contains("3/6"), "{implementing}");
    }
}

/// 24 hourly entries: `null` except the `(hour, value)` pairs.
fn hours(values: &[(usize, f64)]) -> Value {
    let mut list = vec![Value::Null; 24];
    for (hour, value) in values {
        list[*hour] = json!(value);
    }
    Value::Array(list)
}

fn series_reply(wakes: Value) -> Value {
    json!({
        "from": "2026-10-16T11:00:00.000Z",
        "wakes": wakes,
        "ticksOk": hours(&[(20, 4.0), (21, 2.0), (23, 1.0)]),
        "ticksFailed": hours(&[]),
        "tokens": hours(&[(5, 0.0), (6, 12_500.0), (22, 480_000.0)]),
        "socketMs": hours(&[(22, 1.5), (23, 4.25)]),
    })
}

fn parsed(reply: &Value) -> Series {
    Series::from_value(reply).expect("valid series")
}

/// Nulls, a recorded zero in `tokens` and a peak of 3 in `wakes`.
fn fixed_series() -> Series {
    parsed(&series_reply(hours(&[
        (19, 1.0),
        (21, 3.0),
        (22, 0.0),
        (23, 2.0),
    ])))
}

fn wakes_peaking(peak: f64) -> Series {
    parsed(&series_reply(hours(&[(22, peak), (23, 1.0)])))
}

fn series_with(answer: impl Fn() -> Result<Series, SeriesError> + 'static) -> SeriesFn {
    Rc::new(move |_socket, _timeout| {
        let reply = answer();
        Box::pin(async move { reply })
    })
}

fn counted_series(
    requests: &Rc<Cell<usize>>,
    answer: impl Fn(usize) -> Result<Series, SeriesError> + 'static,
) -> SeriesFn {
    let requests = Rc::clone(requests);
    Rc::new(move |_socket, _timeout| {
        requests.set(requests.get() + 1);
        let reply = answer(requests.get());
        Box::pin(async move { reply })
    })
}

/// A series fetch that waits for the sender kept in `release`.
fn held_series(
    requests: &Rc<Cell<usize>>,
    release: &Rc<RefCell<Option<oneshot::Sender<()>>>>,
) -> SeriesFn {
    let requests = Rc::clone(requests);
    let release = Rc::clone(release);
    Rc::new(move |_socket, _timeout| {
        requests.set(requests.get() + 1);
        let (sender, receiver) = oneshot::channel();
        *release.borrow_mut() = Some(sender);
        Box::pin(async move {
            let _ = receiver.await;
            Ok(fixed_series())
        })
    })
}

/// A framed row without its borders and the spaces inside them.
fn inner(row: &str) -> &str {
    let row = row.trim();
    let row = row.strip_prefix('│').unwrap_or(row);
    row.strip_suffix('│').unwrap_or(row).trim()
}

/// The first screen row holding `label`, without its frame's right border.
fn row_of(out: &FakeOutput, label: &str) -> Option<String> {
    out.screen()
        .into_iter()
        .map(|row| {
            let row = row.trim_end();
            row.strip_suffix('│').unwrap_or(row).trim_end().to_string()
        })
        .find(|row| row.contains(label))
}

fn live_activity() -> Activity {
    Activity {
        series: Some(fixed_series()),
        fresh_at: now(),
        problem: None,
        inflight: false,
    }
}

fn picture_with(
    snapshot: &Value,
    width: usize,
    rows: Option<usize>,
    activity: Option<&Activity>,
) -> Vec<String> {
    let snapshot = snap(snapshot);
    control_picture(&Look {
        snapshot: Some(&snapshot),
        fresh_at: now(),
        now: now(),
        problem: None,
        width,
        rows,
        activity,
    })
    .iter()
    .map(|row| {
        row.iter()
            .map(|part| part.text())
            .collect::<String>()
            .trim_end()
            .to_string()
    })
    .collect()
}

#[test]
fn spark_blanks_nulls_and_draws_every_stored_value_at_least_one_block() {
    let cells = |values: &[Option<f64>]| spark(values);
    assert_eq!(cells(&[None, Some(0.0), None]), " ▁ ");
    assert_eq!(
        cells(&[Some(0.0), Some(0.0)]),
        "▁▁",
        "an all-zero hour range"
    );
    assert_eq!(cells(&[Some(0.0), Some(1.0), Some(8.0)]), "▁▁█");
    assert_eq!(cells(&[Some(1.0), Some(4.0), Some(8.0)]), "▁▄█");
    assert_eq!(cells(&[Some(7.0), Some(8.0)]), "▇█");
    assert_eq!(cells(&[Some(0.001), Some(1000.0)]), "▁█");
    assert_eq!(cells(&[]), "");
    assert_eq!(spark(&vec![None; 24]).chars().count(), 24);
}

#[test]
fn the_peak_is_the_largest_entry_in_the_form_of_its_unit() {
    let peak = |values: &[Option<f64>], unit| peak_text(values, unit);
    for unit in [Unit::Count, Unit::Tokens, Unit::Ms] {
        assert_eq!(peak(&[None, None], unit), "-");
    }
    assert_eq!(peak(&[Some(0.0), None], Unit::Count), "0");
    assert_eq!(peak(&[Some(3.0), Some(7.0)], Unit::Count), "7");
    assert_eq!(peak(&[Some(12_000.0)], Unit::Count), "12000");
    assert_eq!(peak(&[Some(9_999.0)], Unit::Tokens), "9999");
    assert_eq!(peak(&[Some(12_500.0)], Unit::Tokens), "12k");
    assert_eq!(peak(&[Some(480_000.0)], Unit::Tokens), "480k");
    assert_eq!(peak(&[Some(2_400_000.0)], Unit::Tokens), "2.4M");
    assert_eq!(peak(&[Some(41.0)], Unit::Ms), "41.0");
    assert_eq!(peak(&[Some(4.25)], Unit::Ms), "4.2");
}

#[test]
fn a_series_is_valid_only_with_from_and_five_arrays_of_24_non_negative_entries() {
    let good = series_reply(hours(&[(23, 1.0)]));
    assert!(Series::from_value(&good).is_ok());
    let malformed = SeriesError::Failed("malformed series".to_string());
    let broken = |key: &str, value: Value| {
        let mut reply = good.clone();
        reply[key] = value;
        Series::from_value(&reply)
    };
    let short = Value::Array(vec![Value::Null; 23]);
    let long = Value::Array(vec![Value::Null; 25]);
    for key in ["wakes", "ticksOk", "ticksFailed", "tokens", "socketMs"] {
        assert_eq!(broken(key, short.clone()), Err(malformed.clone()), "{key}");
        assert_eq!(broken(key, long.clone()), Err(malformed.clone()), "{key}");
        assert_eq!(broken(key, json!({})), Err(malformed.clone()), "{key}");
        assert_eq!(broken(key, Value::Null), Err(malformed.clone()), "{key}");
        let mut entries = vec![Value::Null; 24];
        entries[3] = json!(-1);
        assert_eq!(broken(key, entries.into()), Err(malformed.clone()), "{key}");
        let mut entries = vec![Value::Null; 24];
        entries[3] = json!("4");
        assert_eq!(broken(key, entries.into()), Err(malformed.clone()), "{key}");
    }
    assert_eq!(broken("from", json!(5)), Err(malformed.clone()));
    assert_eq!(broken("from", Value::Null), Err(malformed));
}

/// A daemon that answers each request line with `reply` (plus the id).
fn reply_server(reply: Value) -> (tempfile::TempDir, PathBuf, Arc<Mutex<Vec<Value>>>) {
    let dir = temp_dir();
    let path = dir.path().join("series.sock");
    let listener = UnixListener::bind(&path).expect("bind");
    let requests = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&requests);
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut line = String::new();
            if BufReader::new(&stream).read_line(&mut line).is_err() {
                continue;
            }
            let Ok(parsed) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            seen.lock().expect("lock").push(parsed.clone());
            let mut body = reply.clone();
            body["id"] = parsed["id"].clone();
            let mut stream = &stream;
            let _ = writeln!(stream, "{body}");
        }
    });
    (dir, path, requests)
}

#[test]
fn fetch_series_sends_the_method_alone_and_reads_the_code_of_a_refusal() {
    let cases: Vec<(Value, Result<Series, SeriesError>)> = vec![
        (
            json!({"ok": true, "result": series_reply(hours(&[(23, 2.0)]))}),
            Ok(parsed(&series_reply(hours(&[(23, 2.0)])))),
        ),
        (
            json!({"ok": false, "error": "unknown method: series", "code": "unknown_method"}),
            Err(SeriesError::Unsupported),
        ),
        (
            json!({"ok": false, "error": "series is for the owner", "code": "forbidden"}),
            Err(SeriesError::Failed("series is for the owner".into())),
        ),
        (
            json!({"ok": false, "error": "unknown_method"}),
            Err(SeriesError::Failed("unknown_method".into())),
        ),
        (
            json!({"ok": true, "result": {"from": "x", "wakes": []}}),
            Err(SeriesError::Failed("malformed series".into())),
        ),
    ];
    for (reply, want) in cases {
        let (_dir, socket, requests) = reply_server(reply.clone());
        let got = run(async move { fetch_series(&socket, Some(2_000)).await });
        assert_eq!(got, want, "{reply}");
        let sent = requests.lock().expect("lock").clone();
        assert_eq!(sent.len(), 1);
        let mut request = sent[0].clone();
        if let Some(object) = request.as_object_mut() {
            object.remove("id");
        }
        assert_eq!(request, json!({ "method": "series" }));
    }
    let gone = run(async { fetch_series(Path::new("/nonexistent/fleet.sock"), Some(500)).await });
    assert!(matches!(gone, Err(SeriesError::Unreachable(_))), "{gone:?}");
}

#[test]
fn the_activity_panel_draws_five_rows_with_blanks_a_zero_and_the_peaks() {
    let activity = live_activity();
    for (columns, name) in [(80, "activity-80.txt"), (120, "activity-120.txt")] {
        let rows = picture_with(&busy(), columns, Some(40), Some(&activity));
        golden(name, &format!("{}\n", rows.join("\n")));
        assert!(rows.iter().all(|row| row.chars().count() <= columns));
    }
    let rows = picture_with(&busy(), 80, Some(40), Some(&activity));
    let line = |label: &str| {
        rows.iter()
            .find(|row| row.trim_start().starts_with(label))
            .unwrap_or_else(|| panic!("{label}: {rows:?}"))
            .trim()
            .to_string()
    };
    assert_eq!(line("wakes"), "wakes                         ▃ █▁▅ 3");
    assert!(line("ticks ok").ends_with(" 4"));
    assert!(
        line("failed").ends_with(" -"),
        "no row at all: a blank peak"
    );
    assert!(line("1-shot tok").ends_with(" 480k"));
    assert!(line("socket ms").ends_with(" 4.2"));
}

#[test]
fn the_panel_sits_under_threads_on_the_right_then_after_loops_when_stacked() {
    let activity = live_activity();
    let wide = picture_with(&busy(), 120, Some(40), Some(&activity));
    let at = |text: &str| wide.iter().position(|row| row.contains(text));
    let (threads, panel) = (at("─ Threads"), at("─ Activity"));
    assert!(
        threads.is_some() && panel.is_some() && threads < panel,
        "{wide:?}"
    );
    let title = wide[panel.expect("panel")].clone();
    assert!(
        title.find("─ Activity").expect("title") > 50,
        "right column: {title}"
    );
    let stacked = picture_with(&busy(), 80, Some(40), Some(&activity));
    let order: Vec<usize> = ["─ You", "─ Threads", "─ Loops", "─ Activity"]
        .iter()
        .map(|title| {
            stacked
                .iter()
                .position(|row| row.starts_with(title))
                .unwrap_or_else(|| panic!("{title}: {stacked:?}"))
        })
        .collect();
    assert!(order.windows(2).all(|pair| pair[0] < pair[1]), "{order:?}");
}

#[test]
fn no_activity_draws_no_panel_and_no_trace_of_one() {
    for columns in [80, 120] {
        for rows in [Some(40), None] {
            let text = picture_with(&busy(), columns, rows, None).join("\n");
            assert!(!text.contains("Activity"), "{text}");
            assert!(!text.contains("loading"), "{text}");
        }
    }
}

#[test]
fn the_panel_says_loading_then_the_cause_and_marks_stale_after_125_seconds() {
    let drawn =
        |activity: &Activity| picture_with(&busy(), 200, Some(40), Some(activity)).join("\n");
    let blank = Activity::default();
    assert!(drawn(&blank).contains("─ Activity 24 h UTC ─"));
    assert!(drawn(&blank).contains("  loading"));
    let failed = Activity {
        problem: Some(SeriesError::Timeout("no series within 5000 ms".into())),
        ..Activity::default()
    };
    let text = drawn(&failed);
    assert!(
        text.contains("  series: no series within 5000 ms"),
        "{text}"
    );
    assert!(!text.contains("retrying"));
    let unsupported = Activity {
        problem: Some(SeriesError::Unsupported),
        ..Activity::default()
    };
    assert!(
        drawn(&unsupported)
            .contains("  series is not served by this daemon; run fleet-service update")
    );
    let at = |age: i64| Activity {
        fresh_at: now() - age,
        ..live_activity()
    };
    assert!(!drawn(&at(125_000)).contains("stale"));
    assert!(drawn(&at(125_001)).contains("─ Activity 24 h UTC · stale ─"));
}

#[test]
fn two_different_replies_are_drawn_in_turn() {
    run(async {
        let requests = Rc::new(Cell::new(0));
        let s = session_series(
            Rc::new(Cell::new(now())),
            120,
            24,
            (fetch_with(|| Ok(busy())), 40),
            (
                counted_series(&requests, |count| {
                    Ok(wakes_peaking(if count == 1 { 3.0 } else { 7.0 }))
                }),
                40,
            ),
        );
        let wakes = || row_of(&s.out, "wakes").unwrap_or_default();
        wait_for(|| wakes().ends_with(" 3"), 2000).await;
        wait_for(|| wakes().ends_with(" 7"), 2000).await;
        s.running.stop(0);
        assert_restored(&s, 0).await;
    });
}

#[test]
fn a_timeout_marks_the_panel_stale_while_the_header_stays_live() {
    run(async {
        let requests = Rc::new(Cell::new(0));
        let clock = Rc::new(Cell::new(now()));
        let s = session_series(
            Rc::clone(&clock),
            120,
            24,
            (fetch_with(|| Ok(busy())), 40),
            (
                counted_series(&requests, |count| {
                    if count == 1 {
                        Ok(fixed_series())
                    } else {
                        Err(SeriesError::Timeout("no series within 5000 ms".into()))
                    }
                }),
                40,
            ),
        );
        wait_for(|| row_of(&s.out, "wakes").is_some(), 2000).await;
        wait_for(|| requests.get() >= 3, 2000).await;
        clock.set(now() + 125_000);
        tokio::time::sleep(Duration::from_millis(150)).await;
        assert!(
            row_of(&s.out, "─ Activity 24 h UTC ─").is_some(),
            "not stale at 125 s"
        );
        clock.set(now() + 125_001);
        wait_for(
            || row_of(&s.out, "Activity 24 h UTC · stale").is_some(),
            2000,
        )
        .await;
        wait_for(|| header_of(&s.out).contains(" · live"), 2000).await;
        assert!(row_of(&s.out, "wakes").is_some(), "the last series stays");
        assert!(!s.out.screen().iter().any(|row| row.contains("retrying")));
        s.running.stop(0);
        assert_restored(&s, 0).await;
    });
}

#[test]
fn a_first_failure_shows_one_cause_row_and_never_retrying() {
    run(async {
        let s = session_series(
            Rc::new(Cell::new(now())),
            200,
            24,
            (fetch_with(|| Ok(busy())), 40),
            (
                series_with(|| Err(SeriesError::Timeout("no series within 5000 ms".into()))),
                40,
            ),
        );
        wait_for(
            || row_of(&s.out, "series: no series within 5000 ms").is_some(),
            2000,
        )
        .await;
        assert!(header_of(&s.out).contains(" · live"));
        assert!(!s.out.screen().iter().any(|row| row.contains("retrying")));
        s.running.stop(0);
        assert_restored(&s, 0).await;
    });
}

#[test]
fn unknown_method_after_a_good_reply_still_says_so_then_recovers() {
    run(async {
        let unsupported = Rc::new(Cell::new(false));
        let requests = Rc::new(Cell::new(0));
        let answer = Rc::clone(&unsupported);
        let s = session_series(
            Rc::new(Cell::new(now())),
            200,
            24,
            (fetch_with(|| Ok(busy())), 40),
            (
                counted_series(&requests, move |_| {
                    if answer.get() {
                        Err(SeriesError::Unsupported)
                    } else {
                        Ok(fixed_series())
                    }
                }),
                40,
            ),
        );
        wait_for(|| row_of(&s.out, "wakes").is_some(), 2000).await;
        unsupported.set(true);
        wait_for(
            || row_of(&s.out, "not served by this daemon").is_some(),
            2000,
        )
        .await;
        assert!(row_of(&s.out, "wakes").is_none(), "no old graph under it");
        unsupported.set(false);
        wait_for(|| row_of(&s.out, "wakes").is_some(), 2000).await;
        assert!(row_of(&s.out, "not served").is_none());
        s.running.stop(0);
        assert_restored(&s, 0).await;
    });
}

#[test]
fn a_series_fetch_that_never_answers_ends_at_its_deadline_and_the_next_one_draws() {
    run(async {
        tokio::time::pause();
        let asked = Rc::new(Cell::new(0));
        let series: SeriesFn = {
            let asked = Rc::clone(&asked);
            Rc::new(move |_socket, _timeout| {
                asked.set(asked.get() + 1);
                if asked.get() == 1 {
                    Box::pin(std::future::pending())
                } else {
                    Box::pin(async { Ok(fixed_series()) })
                }
            })
        };
        let s = session_series(
            Rc::new(Cell::new(now())),
            120,
            24,
            (fetch_with(|| Ok(busy())), 40),
            (series, 40),
        );
        wait_for(|| row_of(&s.out, "loading").is_some(), 2000).await;
        tokio::time::sleep(Duration::from_millis(4_500)).await;
        assert_eq!(asked.get(), 1, "the guard holds until the deadline");
        wait_for(|| row_of(&s.out, "wakes").is_some(), 3000).await;
        assert!(asked.get() >= 2);
        assert!(header_of(&s.out).contains(" · live"));
        s.running.stop(0);
        assert_restored(&s, 0).await;
    });
}

#[test]
fn unknown_method_says_so_and_polling_goes_on_until_a_daemon_serves_series() {
    run(async {
        let requests = Rc::new(Cell::new(0));
        let s = session_series(
            Rc::new(Cell::new(now())),
            200,
            24,
            (fetch_with(|| Ok(busy())), 40),
            (
                counted_series(&requests, |count| {
                    if count <= 2 {
                        Err(SeriesError::Unsupported)
                    } else {
                        Ok(fixed_series())
                    }
                }),
                40,
            ),
        );
        wait_for(
            || {
                row_of(
                    &s.out,
                    "series is not served by this daemon; run fleet-service update",
                )
                .is_some()
            },
            2000,
        )
        .await;
        wait_for(|| row_of(&s.out, "wakes").is_some(), 2000).await;
        assert!(row_of(&s.out, "not served").is_none());
        assert!(requests.get() >= 3);
        s.running.stop(0);
        assert_restored(&s, 0).await;
    });
}

#[test]
fn a_suspended_series_fetch_blocks_neither_the_board_nor_the_repaint() {
    run(async {
        let boards = Rc::new(Cell::new(0));
        let asked = Rc::new(Cell::new(0));
        let release: Rc<RefCell<Option<oneshot::Sender<()>>>> = Rc::default();
        let s = session_series(
            Rc::new(Cell::new(now())),
            120,
            24,
            (counted(&boards, |_| Ok(busy())), 40),
            (held_series(&asked, &release), 40),
        );
        wait_for(|| boards.get() >= 4, 2000).await;
        assert!(row_of(&s.out, "loading").is_some());
        s.clock.set(now() + 3_000);
        wait_for(|| header_of(&s.out).contains("12:00:03"), 2000).await;
        tokio::time::sleep(Duration::from_millis(150)).await;
        assert_eq!(
            asked.get(),
            1,
            "no second series request while one is pending"
        );
        if let Some(sender) = release.borrow_mut().take() {
            let _ = sender.send(());
        }
        wait_for(|| row_of(&s.out, "wakes").is_some(), 2000).await;
        s.running.stop(0);
        assert_restored(&s, 0).await;
    });
}

#[test]
fn a_suspended_board_fetch_does_not_hold_back_the_series() {
    run(async {
        let boards = Rc::new(Cell::new(0));
        let board: FetchFn = {
            let boards = Rc::clone(&boards);
            Rc::new(move |_socket, _timeout| {
                boards.set(boards.get() + 1);
                if boards.get() == 1 {
                    Box::pin(async { Ok(busy()) })
                } else {
                    Box::pin(std::future::pending())
                }
            })
        };
        let asked = Rc::new(Cell::new(0));
        let s = session_series(
            Rc::new(Cell::new(now())),
            120,
            24,
            (board, 40),
            (counted_series(&asked, |_| Ok(fixed_series())), 40),
        );
        wait_for(|| boards.get() == 2 && asked.get() >= 3, 2000).await;
        s.running.stop(0);
        assert_restored(&s, 0).await;
    });
}

#[test]
fn r_in_the_you_list_starts_both_fetches() {
    run(async {
        let boards = Rc::new(Cell::new(0));
        let asked = Rc::new(Cell::new(0));
        let s = session_series(
            Rc::new(Cell::new(now())),
            120,
            24,
            (counted(&boards, |_| Ok(busy())), 60_000),
            (counted_series(&asked, |_| Ok(fixed_series())), 60_000),
        );
        wait_for(|| header_of(&s.out).contains(" · live"), 2000).await;
        wait_for(|| asked.get() == 1, 2000).await;
        s.keys.emit("\r");
        wait_for(|| shown(&s.out, "Which base?"), 2000).await;
        s.keys.emit("r");
        wait_for(|| boards.get() == 2 && asked.get() == 2, 2000).await;
        s.keys.emit("\x03");
        assert_restored(&s, 0).await;
    });
}

#[test]
fn r_starts_both_fetches_each_behind_its_own_guard() {
    run(async {
        let boards = Rc::new(Cell::new(0));
        let asked = Rc::new(Cell::new(0));
        let release: Rc<RefCell<Option<oneshot::Sender<()>>>> = Rc::default();
        let s = session_series(
            Rc::new(Cell::new(now())),
            120,
            24,
            (counted(&boards, |_| Ok(busy())), 60_000),
            (held_series(&asked, &release), 60_000),
        );
        wait_for(|| header_of(&s.out).contains(" · live"), 2000).await;
        assert_eq!((boards.get(), asked.get()), (1, 1), "one of each at start");
        s.keys.emit("r");
        wait_for(|| boards.get() == 2, 2000).await;
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(asked.get(), 1, "the pending series fetch is not doubled");
        if let Some(sender) = release.borrow_mut().take() {
            let _ = sender.send(());
        }
        wait_for(|| row_of(&s.out, "wakes").is_some(), 2000).await;
        s.keys.emit("r");
        wait_for(|| boards.get() == 3 && asked.get() == 2, 2000).await;
        s.keys.emit("q");
        assert_restored(&s, 0).await;
    });
}

fn progress(visits: &[&str], estimate: Value) -> Value {
    json!({
        "visits": visits,
        "activeMs": { "progress": 600_000, "checks": 120_000, "review": 0 },
        "waiting": false,
        "sample": 7,
        "estimate": estimate,
    })
}

fn estimate(remaining_ms: i64, percent: i64, late: bool) -> Value {
    json!({
        "elapsedMs": 720_000,
        "remainingMs": remaining_ms,
        "percent": percent,
        "late": late,
    })
}

fn checks_pr() -> Value {
    json!({ "number": 12, "state": "OPEN", "waiting": "checks running" })
}

fn stepped(over: Value) -> Value {
    let mut snapshot = empty();
    snapshot["threads"] = json!({
        "items": [thread("t1", "login", with(&json!({ "pr": checks_pr() }), over))],
        "more": 0,
    });
    snapshot
}

fn threads_rows(rows: &[String]) -> Vec<&String> {
    rows.iter().filter(|row| row.contains("login")).collect()
}

#[test]
fn a_single_thread_row_shows_its_trail_and_estimate() {
    let snapshot = stepped(json!({
        "progress": progress(&["progress", "checks"], estimate(8 * MINUTE + 1, 62, false)),
    }));
    let rows = picture(&snapshot, 99, None);
    assert!(
        rows.iter().any(|row| row
            .trim_end()
            .ends_with(" ~62 % · ~12:09 Progress > Checks")),
        "{rows:?}"
    );
}

#[test]
fn a_long_trail_never_hides_the_estimate() {
    let visits: Vec<&str> = (0..12)
        .map(|index| if index % 2 == 0 { "checks" } else { "review" })
        .collect();
    let snapshot = stepped(json!({
        "progress": progress(&visits, estimate(8 * MINUTE, 62, false)),
    }));
    for columns in [80, 120] {
        let rows = picture(&snapshot, columns, None);
        let row = threads_rows(&rows).into_iter().next().expect("row").clone();
        assert!(row.contains(" ~62 % · ~12:08"), "{columns}: {row}");
    }
}

#[test]
fn the_eta_is_the_snapshot_time_plus_the_remainder_rounded_up_to_the_minute() {
    for (remaining, time) in [
        (8 * MINUTE, "~12:08"),
        (8 * MINUTE + 1, "~12:09"),
        (0, "~12:00"),
    ] {
        let snapshot = stepped(json!({
            "progress": progress(&["checks"], estimate(remaining, 50, false)),
        }));
        let rows = picture(&snapshot, 99, None);
        assert!(
            rows.iter()
                .any(|row| row.ends_with(&format!("~50 % · {time} Checks"))),
            "{remaining}: {rows:?}"
        );
    }
}

#[test]
fn an_eta_on_another_local_day_carries_the_day() {
    let snapshot = stepped(json!({
        "progress": progress(&["checks"], estimate(13 * 60 * MINUTE, 40, false)),
    }));
    let rows = picture(&snapshot, 99, None);
    assert!(
        rows.iter()
            .any(|row| row.ends_with("~40 % · ~18 Oct, 01:00 Checks")),
        "{rows:?}"
    );
}

#[test]
fn a_late_estimate_shows_late_never_a_time() {
    let snapshot = stepped(json!({
        "progress": progress(&["progress", "checks"], estimate(0, 88, true)),
    }));
    let rows = picture(&snapshot, 99, None);
    let row = threads_rows(&rows).into_iter().next().expect("row").clone();
    assert!(row.ends_with(" ~88 % · late Progress > Checks"), "{row}");
    assert_eq!(row.matches('~').count(), 1, "{row}");
    assert!(!row.contains("12:00"), "no clock time: {row}");
}

#[test]
fn a_ticket_only_row_has_no_trail_and_no_estimate() {
    let mut snapshot = empty();
    snapshot["tickets"] = json!({
        "items": [{
            "url": null,
            "id": "k1",
            "identifier": "ENG-1",
            "title": "Fix the login",
            "project": "p1",
            "state": "waiting",
            "thread": null,
            "question": null,
        }],
        "more": 0,
    });
    let rows = picture(&snapshot, 99, None);
    let row = rows
        .iter()
        .find(|row| row.contains("ENG-1"))
        .expect("ticket row");
    assert!(row.contains("Waiting for triage"), "{row}");
    assert!(
        !row.contains('%') && !row.contains('~') && !row.contains('>'),
        "{row}"
    );
}

#[test]
fn a_blocked_pane_hides_the_estimate_but_keeps_the_trail() {
    let mut snapshot = stepped(json!({
        "session": "s1",
        "progress": progress(&["progress", "checks"], estimate(8 * MINUTE, 62, false)),
    }));
    snapshot["panes"] = json!([{
        "session": "s1",
        "name": "login",
        "agent": null,
        "harness": "claude",
        "cwd": "/p/threads/t1",
        "state": "blocked",
        "pending": null,
    }]);
    snapshot["needsYou"]["blocked"] = json!({
        "items": [{ "session": "s1", "name": "login", "agent": null, "since": iso(now() - 2 * MINUTE) }],
        "more": 0,
    });
    let rows = picture(&snapshot, 99, None);
    let row = threads_rows(&rows).into_iter().last().expect("row").clone();
    assert!(row.contains("Pane blocked"), "{rows:?}");
    assert!(row.ends_with(" Progress > Checks"), "{row}");
    assert!(!row.contains('%'), "{row}");
}

#[test]
fn no_estimate_when_progress_is_absent_or_has_none() {
    let none = stepped(json!({ "progress": progress(&["progress", "checks"], Value::Null) }));
    let rows = picture(&none, 99, None);
    assert!(
        rows.iter().any(|row| row.ends_with("Progress > Checks")),
        "{rows:?}"
    );
    assert!(rows.iter().all(|row| !row.contains('%')), "{rows:?}");
    let absent = picture(&stepped(json!({})), 99, None);
    assert!(
        absent
            .iter()
            .all(|row| !row.contains('%') && !row.contains('>')),
        "{absent:?}"
    );
}

#[test]
fn the_estimate_is_hidden_for_a_group_of_several_threads() {
    let mut snapshot = stepped(json!({
        "progress": progress(&["checks"], estimate(8 * MINUTE, 62, false)),
    }));
    snapshot["threads"]["items"]
        .as_array_mut()
        .expect("items")
        .push(thread("t2", "child", json!({ "parent": "t1" })));
    let rows = picture(&snapshot, 99, None);
    assert!(rows.iter().any(|row| row.contains("login")), "{rows:?}");
    assert!(
        rows.iter()
            .all(|row| !row.contains('%') && !row.contains("Checks >")),
        "{rows:?}"
    );
}

#[test]
fn the_estimate_is_hidden_while_the_thread_needs_you() {
    let mut snapshot = stepped(json!({
        "progress": progress(&["progress", "checks"], estimate(8 * MINUTE, 62, false)),
    }));
    snapshot["needsYou"]["questions"] = json!({
        "items": [question("Q1", "t1", "Which base?")],
        "more": 0,
    });
    let rows = picture(&snapshot, 99, None);
    assert!(
        rows.iter()
            .any(|row| row.contains("Answer question") && row.contains("Progress > Checks")),
        "{rows:?}"
    );
    assert!(rows.iter().all(|row| !row.contains('%')), "{rows:?}");
}

#[test]
fn a_narrow_threads_row_is_cut_with_an_ellipsis_inside_its_width() {
    let snapshot = stepped(json!({
        "progress": progress(&["progress", "checks"], estimate(8 * MINUTE, 62, false)),
    }));
    for width in [40, 60] {
        let rows = picture(&snapshot, width, None);
        assert!(
            rows.iter().all(|row| row.chars().count() <= width),
            "{rows:?}"
        );
        let row = threads_rows(&rows).into_iter().next().expect("row").clone();
        assert!(row.ends_with('…'), "{row}");
    }
}

#[test]
fn once_renders_a_stepped_row_at_80_and_120_columns() {
    let mut snapshot = empty();
    snapshot["threads"] = json!({
        "items": [thread("t1", "ui", json!({
            "progress": progress(&["progress"], estimate(8 * MINUTE + 1, 62, false)),
        }))],
        "more": 0,
    });
    for columns in [80, 120] {
        let (text, code) = once(snapshot.clone(), columns);
        assert_eq!(code, 0);
        assert!(text.contains("~62 % · ~12:09"), "{text}");
        golden(&format!("stepped-{columns}.txt"), &text);
        assert!(
            text.lines().all(|line| line.chars().count() <= columns),
            "{text}"
        );
    }
}

/// One tab of the live cockpit as plain rows.
fn tab_screen(snapshot: &Value, tab: Tab, width: usize, rows: usize) -> Vec<String> {
    let snapshot = snap(snapshot);
    let activity = live_activity();
    control_screen(
        &Look {
            snapshot: Some(&snapshot),
            fresh_at: now(),
            now: now(),
            problem: None,
            width,
            rows: Some(rows),
            activity: Some(&activity),
        },
        &View {
            tab,
            cursor: 0,
            notice: None,
        },
        None,
        &|room| (1..=room.min(3)).map(|n| format!("log line {n}")).collect(),
    )
    .rows
    .iter()
    .map(|row| {
        row.iter()
            .map(|part| part.text())
            .collect::<String>()
            .trim_end()
            .to_string()
    })
    .collect()
}

#[test]
fn the_log_tab_draws_below_the_minimum_size() {
    let rows = tab_screen(&busy(), Tab::Log, 80, 9);
    assert!(rows.iter().any(|row| row == "log line 1"), "{rows:#?}");
    let rows = tab_screen(&busy(), Tab::Overview, 80, 9);
    assert!(rows[0].starts_with("too small"), "{rows:#?}");
}

#[test]
fn a_narrow_tab_bar_names_only_the_open_tab() {
    for (tab, name) in [(Tab::Overview, "[1 Overview]"), (Tab::Log, "[6 Log]")] {
        let rows = tab_screen(&busy(), tab, 40, 24);
        assert!(rows[1].contains(name), "{}", rows[1]);
        assert!(
            rows[1].ends_with('6') || rows[1].ends_with(name),
            "{}",
            rows[1]
        );
    }
    let wide = tab_screen(&busy(), Tab::Log, 120, 24);
    assert!(wide[1].contains("2 Threads 3"), "{}", wide[1]);
}

#[test]
fn each_tab_draws_its_view_full_width_under_the_tab_bar() {
    for (tab, name) in [
        (Tab::Overview, "overview"),
        (Tab::Threads, "threads"),
        (Tab::Prs, "prs"),
        (Tab::Loops, "loops"),
        (Tab::Activity, "activity"),
        (Tab::Log, "log"),
    ] {
        let rows = tab_screen(&busy(), tab, 120, 24);
        golden(
            &format!("tab-{name}-120x24.txt"),
            &format!("{}\n", rows.join("\n")),
        );
        assert_eq!(rows.len(), 24);
        assert!(rows[0].starts_with(" fleet control · "), "{rows:?}");
        let open = format!("[{} ", Tab::ALL.iter().position(|t| *t == tab).unwrap() + 1);
        assert!(rows[1].contains(&open), "{}", rows[1]);
        assert!(
            rows[2].starts_with('╭') && rows[22].starts_with('╰'),
            "{rows:#?}"
        );
        let keys = match tab {
            Tab::Threads => {
                " 1-6 tabs · j/k move · enter inspect · o open PR · i inbox · r refresh · q quit"
            }
            _ if tab.listed() => {
                " 1-6 tabs · j/k move · o open PR · enter decide · i inbox · r refresh · q quit"
            }
            _ => " 1-6 tabs · enter decide · i inbox · r refresh · q quit",
        };
        assert_eq!(rows[23], keys);
    }
    let overview = tab_screen(&busy(), Tab::Overview, 80, 24).join("\n");
    assert!(
        !overview.contains("─ Loops ") && !overview.contains("─ Activity"),
        "{overview}"
    );
}

#[test]
fn digits_tab_and_shift_tab_switch_views_and_esc_goes_home() {
    run(async {
        let s = session(120, 24, fetch_with(|| Ok(busy())));
        let bar = |out: &FakeOutput| out.screen().get(1).cloned().unwrap_or_default();
        wait_for(|| bar(&s.out).contains("[1 Overview]"), 2000).await;
        for (key, open) in [
            ("4", "[4 Loops"),
            ("\t", "[5 Activity]"),
            ("\t", "[6 Log]"),
            ("\t", "[1 Overview]"),
            ("\u{1b}[Z", "[6 Log]"),
            ("9", "[6 Log]"),
            ("3", "[3 PRs"),
            ("2", "[2 Threads"),
        ] {
            s.keys.emit(key);
            wait_for(|| bar(&s.out).contains(open), 2000).await;
        }
        s.keys.emit("\u{1b}");
        wait_for(|| bar(&s.out).contains("[1 Overview]"), 2000).await;
        s.running.stop(0);
        assert_restored(&s, 0).await;
    });
}

/// `busy` with an open PR on each work thread and three PRs of the owner.
fn with_prs() -> Value {
    let mut snapshot = busy();
    for item in snapshot["threads"]["items"].as_array_mut().unwrap() {
        let slug = item["slug"].as_str().unwrap().to_string();
        if item["pr"].is_object() {
            item["pr"]["url"] = json!(format!("https://github.com/o/{slug}/pull/1"));
        }
    }
    let row = |repo: &str, number: i64, title: &str, fact: &str| {
        json!({
            "repo": repo, "number": number, "title": title, "fact": fact,
            "url": format!("https://github.com/{repo}/pull/{number}"),
            "since": iso(now() - 90 * MINUTE), "sinceKind": "opened", "thread": null,
        })
    };
    snapshot["prs"] = json!({
        "readAt": iso(now() - MINUTE), "total": 3, "read": 3, "forYou": 1,
        "groups": [
            {"forYou": 1, "key": "feedback", "title": "Feedback", "count": 1,
             "items": [row("o/fleet", 301, "Cockpit tabs", "changes requested")]},
            {"key": "merge", "title": "Ready to merge", "count": 2,
             "items": [row("o/fleet", 299, "Journal panel", "approved"),
                       row("o/etabli", 40, "Plan archive", "approved")]},
        ],
    });
    snapshot
}

/// `tab` with its cursor at `cursor`, as drawn at `width` x `rows`.
fn view_of(snapshot: &Value, tab: Tab, cursor: usize, (width, rows): (usize, usize)) -> Picture {
    let snapshot = snap(snapshot);
    control_screen(
        &Look {
            snapshot: Some(&snapshot),
            fresh_at: now(),
            now: now(),
            problem: None,
            width,
            rows: Some(rows),
            activity: None,
        },
        &View {
            tab,
            cursor,
            notice: None,
        },
        None,
        &|_| Vec::new(),
    )
}

fn texts(rows: &[Vec<Part>]) -> Vec<String> {
    rows.iter()
        .map(|row| {
            row.iter()
                .map(Part::text)
                .collect::<String>()
                .trim_end()
                .to_string()
        })
        .collect()
}

/// The row the cursor lights, without its frame.
fn lit(rows: &[String]) -> String {
    rows.iter()
        .find(|row| inner(row).starts_with('›'))
        .map(|row| inner(row).to_string())
        .unwrap_or_default()
}

#[test]
fn the_prs_tab_lists_the_open_prs_by_next_action() {
    let rows = tab_screen(&with_prs(), Tab::Prs, 120, 24);
    golden(
        "tab-prs-loaded-120x24.txt",
        &format!("{}\n", rows.join("\n")),
    );
    assert!(rows[1].contains("[3 PRs 3]"), "{}", rows[1]);
    assert!(rows[2].contains("─ PRs 3 · 1 for you "), "{}", rows[2]);
    assert!(
        lit(&rows).starts_with("› Feedback       o/fleet#301  changes requested"),
        "{rows:#?}"
    );
    let mut unread = busy();
    unread["prs"] = Value::Null;
    let rows = tab_screen(&unread, Tab::Prs, 120, 24);
    assert_eq!(inner(&rows[3]), "no PR read yet", "{rows:#?}");
    let rows = tab_screen(&busy(), Tab::Prs, 120, 24);
    assert_eq!(inner(&rows[3]), "PRs need a newer daemon", "{rows:#?}");
}

#[test]
fn a_cursor_window_follows_the_selected_row_and_clamps_to_the_list() {
    let picture = view_of(&loaded(), Tab::Threads, 20, (80, 24));
    let rows = texts(&picture.rows);
    assert_eq!(picture.cursor, Some(20));
    assert!(lit(&rows).contains("work-20"), "{rows:#?}");
    assert!(inner(&rows[3]).starts_with("↑"), "{rows:#?}");
    assert!(
        rows.iter().any(|row| inner(row).starts_with("+")),
        "{rows:#?}"
    );
    let picture = view_of(&loaded(), Tab::Threads, 999, (80, 24));
    let rows = texts(&picture.rows);
    let last = picture.cursor.expect("a cursor");
    assert!(lit(&rows).contains("work-"), "{rows:#?}");
    assert!(
        !rows.iter().any(|row| inner(row).starts_with("+")),
        "{rows:#?}"
    );
    assert_eq!(
        view_of(&loaded(), Tab::Threads, last + 1, (80, 24)).cursor,
        Some(last)
    );
    assert_eq!(view_of(&loaded(), Tab::Overview, 3, (80, 24)).cursor, None);
}

#[test]
fn j_k_and_the_arrows_move_the_cursor_of_each_list_tab() {
    run(async {
        let s = session(120, 24, fetch_with(|| Ok(with_prs())));
        let screen = |s: &Session| s.out.screen();
        wait_for(|| header_of(&s.out).contains("live"), 2000).await;
        s.keys.emit("2");
        wait_for(|| lit(&screen(&s)).contains("login"), 2000).await;
        s.keys.emit("j");
        wait_for(|| lit(&screen(&s)).contains("search"), 2000).await;
        s.keys.emit("j");
        wait_for(|| lit(&screen(&s)).contains("billing"), 2000).await;
        // Past the end the draw clamps, so one step up is the row above.
        s.keys.emit("jjj");
        s.keys.emit("\u{1b}[A");
        wait_for(|| lit(&screen(&s)).contains("search"), 2000).await;
        s.keys.emit("\u{1b}[B");
        wait_for(|| lit(&screen(&s)).contains("billing"), 2000).await;
        s.keys.emit("3");
        wait_for(|| lit(&screen(&s)).contains("#301"), 2000).await;
        s.keys.emit("jk");
        s.keys.emit("j");
        wait_for(|| lit(&screen(&s)).contains("#299"), 2000).await;
        s.keys.emit("2");
        wait_for(|| lit(&screen(&s)).contains("billing"), 2000).await;
        s.running.stop(0);
        assert_restored(&s, 0).await;
    });
}

#[test]
fn o_opens_the_selected_rows_pr_and_says_so_in_the_footer() {
    run(async {
        let s = session(120, 24, fetch_with(|| Ok(with_prs())));
        let footer = |s: &Session| s.out.screen().last().cloned().unwrap_or_default();
        wait_for(|| header_of(&s.out).contains("live"), 2000).await;
        s.keys.emit("o");
        tokio::time::sleep(Duration::from_millis(60)).await;
        assert!(s.opened.borrow().is_empty(), "o does nothing on Overview");
        s.keys.emit("2");
        s.keys.emit("jj");
        s.keys.emit("o");
        let billing = "https://github.com/o/billing/pull/1";
        wait_for(|| footer(&s).contains(&format!("opened {billing}")), 2000).await;
        s.keys.emit("3");
        s.keys.emit("o");
        wait_for(|| s.opened.borrow().len() == 2, 2000).await;
        s.keys.emit("4");
        s.keys.emit("o");
        wait_for(|| s.opened.borrow().len() == 3, 2000).await;
        assert_eq!(
            *s.opened.borrow(),
            [billing, "https://github.com/o/fleet/pull/301", billing]
        );
        // The notice goes after 5 s.
        s.clock.set(now() + 5_001);
        wait_for(|| !footer(&s).contains("opened"), 2000).await;
        s.running.stop(0);
        assert_restored(&s, 0).await;
    });
}

#[test]
fn o_opens_nothing_but_a_web_url() {
    for (url, said) in [
        (Value::Null, "no PR on this row"),
        (json!("file:///etc/passwd"), "not a web URL"),
        (json!("javascript:alert(1)"), "not a web URL"),
        (
            json!("https://github.com/o/r/pull/1\u{1b}[2J"),
            "not a web URL",
        ),
        (
            json!("https://github.com/o/r/pull/1\u{202e}"),
            "not a web URL",
        ),
    ] {
        run(async {
            let mut snapshot = with_prs();
            snapshot["prs"]["groups"][0]["items"][0]["url"] = url.clone();
            if url.is_null() {
                snapshot["prs"] = Value::Null;
            }
            let s = session(120, 24, fetch_with(move || Ok(snapshot.clone())));
            wait_for(|| header_of(&s.out).contains("live"), 2000).await;
            s.keys.emit("3");
            s.keys.emit("o");
            wait_for(
                || s.out.screen().last().is_some_and(|row| row.contains(said)),
                2000,
            )
            .await;
            assert!(s.opened.borrow().is_empty(), "{url}");
            s.running.stop(0);
            assert_restored(&s, 0).await;
        });
    }
}

#[test]
fn an_incident_row_opens_its_pr_only_while_it_is_the_threads_pr() {
    for (pr, said) in [
        ("#14", "no PR on this row"),
        ("o/billing#1", "opened https://github.com/o/billing/pull/1"),
    ] {
        run(async {
            let mut snapshot = with_prs();
            snapshot["threads"]["items"][1]["ciHistory"][0]["pr"] = json!(pr);
            let s = session(120, 24, fetch_with(move || Ok(snapshot.clone())));
            wait_for(|| header_of(&s.out).contains("live"), 2000).await;
            s.keys.emit("4");
            for _ in 0..3 {
                s.keys.emit("j");
            }
            wait_for(|| lit(&s.out.screen()).contains("incident billing"), 2000).await;
            s.keys.emit("o");
            wait_for(
                || s.out.screen().last().is_some_and(|row| row.contains(said)),
                2000,
            )
            .await;
            s.running.stop(0);
            assert_restored(&s, 0).await;
        });
    }
}

#[test]
fn o_says_opening_until_the_opener_exits() {
    run(async {
        let (exit, exited) = tokio::sync::oneshot::channel::<Result<(), String>>();
        let exited = Rc::new(RefCell::new(Some(exited)));
        let s = session_full(
            Rc::new(Cell::new(now())),
            120,
            24,
            (fetch_with(|| Ok(with_prs())), 40),
            (series_with(|| Ok(fixed_series())), 60_000),
            None,
            20,
            &|options| {
                let exited = Rc::clone(&exited);
                options.open = Some(Rc::new(move |_| {
                    let exited = exited.borrow_mut().take().expect("one open");
                    Box::pin(async move { exited.await.expect("exit sent") })
                }))
            },
        );
        let footer = |s: &Session| s.out.screen().last().cloned().unwrap_or_default();
        wait_for(|| header_of(&s.out).contains("live"), 2000).await;
        s.keys.emit("3");
        s.keys.emit("o");
        wait_for(
            || footer(&s).contains("opening https://github.com/o/fleet/pull/301"),
            2000,
        )
        .await;
        exit.send(Err("xdg-open: exit status: 3".to_string()))
            .expect("open waits");
        wait_for(
            || footer(&s).contains("open failed: xdg-open: exit status: 3"),
            2000,
        )
        .await;
        s.running.stop(0);
        assert_restored(&s, 0).await;
    });
}

#[test]
fn a_late_opener_does_not_overwrite_a_newer_open() {
    run(async {
        let (first, first_exit) = tokio::sync::oneshot::channel::<Result<(), String>>();
        let exits = Rc::new(RefCell::new(vec![Some(first_exit)]));
        let s = session_full(
            Rc::new(Cell::new(now())),
            120,
            24,
            (fetch_with(|| Ok(with_prs())), 40),
            (series_with(|| Ok(fixed_series())), 60_000),
            None,
            20,
            &|options| {
                let exits = Rc::clone(&exits);
                options.open = Some(Rc::new(move |_| match exits.borrow_mut().pop().flatten() {
                    Some(exit) => Box::pin(async move { exit.await.expect("exit sent") }),
                    None => Box::pin(async { Ok(()) }),
                }))
            },
        );
        let footer = |s: &Session| s.out.screen().last().cloned().unwrap_or_default();
        wait_for(|| header_of(&s.out).contains("live"), 2000).await;
        s.keys.emit("3");
        s.keys.emit("o");
        wait_for(
            || footer(&s).contains("opening https://github.com/o/fleet/pull/301"),
            2000,
        )
        .await;
        s.keys.emit("j");
        s.keys.emit("o");
        let newer = "opened https://github.com/o/fleet/pull/299";
        wait_for(|| footer(&s).contains(newer), 2000).await;
        first
            .send(Err("xdg-open: exit status: 3".to_string()))
            .expect("open waits");
        tokio::time::sleep(Duration::from_millis(60)).await;
        assert!(footer(&s).contains(newer), "{}", footer(&s));
        s.running.stop(0);
        assert_restored(&s, 0).await;
    });
}

#[test]
fn a_long_pr_repo_is_cut_before_its_number() {
    run(async {
        let mut snapshot = with_prs();
        snapshot["prs"]["groups"][0]["items"][0]["repo"] =
            json!("acme/customer-identity-platform-service");
        let s = session(120, 24, fetch_with(move || Ok(snapshot.clone())));
        wait_for(|| header_of(&s.out).contains("live"), 2000).await;
        s.keys.emit("3");
        wait_for(|| lit(&s.out.screen()).contains("…#301"), 2000).await;
        s.running.stop(0);
        assert_restored(&s, 0).await;
    });
}

#[test]
fn the_prs_columns_fit_the_minimum_width_and_keep_the_numbers() {
    let mut snapshot = with_prs();
    let mut twin = snapshot["prs"]["groups"][0]["items"][0].clone();
    twin["number"] = json!(302);
    snapshot["prs"]["groups"][0]["items"]
        .as_array_mut()
        .unwrap()
        .push(twin);
    snapshot["prs"]["groups"]
        .as_array_mut()
        .unwrap()
        .push(json!(
            {"key": "drafts", "title": "Drafts and running checks", "count": 0, "items": []}
        ));
    let rows = texts(&view_of(&snapshot, Tab::Prs, 0, (40, 12)).rows);
    for number in ["#301", "#302", "#299", "#40"] {
        assert!(
            rows.iter().any(|row| row.contains(number)),
            "{number}: {rows:#?}"
        );
    }
}

#[test]
fn a_failed_open_says_why_and_the_desk_keeps_its_keys() {
    run(async {
        let s = session_full(
            Rc::new(Cell::new(now())),
            120,
            24,
            (fetch_with(|| Ok(with_prs())), 40),
            (series_with(|| Ok(fixed_series())), 60_000),
            None,
            20,
            &|options| {
                options.open = Some(Rc::new(|_| {
                    Box::pin(async { Err("no browser".to_string()) })
                }))
            },
        );
        wait_for(|| header_of(&s.out).contains("live"), 2000).await;
        s.keys.emit("3");
        s.keys.emit("o");
        wait_for(
            || {
                s.out
                    .screen()
                    .last()
                    .is_some_and(|row| row.contains("open failed: no browser"))
            },
            2000,
        )
        .await;
        s.running.stop(0);
        assert_restored(&s, 0).await;
    });
    run(async {
        let s = session(120, 24, fetch_with(|| Ok(with_prs())));
        wait_for(|| header_of(&s.out).contains("live"), 2000).await;
        s.keys.emit("2");
        s.keys.emit("i");
        wait_for(|| shown(&s.out, "Inbox · Questions waiting for you"), 2000).await;
        s.keys.emit("o");
        s.keys.emit("j");
        tokio::time::sleep(Duration::from_millis(60)).await;
        assert!(s.opened.borrow().is_empty());
        s.running.stop(0);
        assert_restored(&s, 0).await;
    });
}

#[test]
fn the_header_and_footer_are_bars_in_truecolor() {
    run(async {
        let s = session_full(
            Rc::new(Cell::new(now())),
            80,
            24,
            (fetch_with(|| Ok(busy())), 40),
            (series_with(|| Ok(fixed_series())), 60_000),
            None,
            20,
            &|options| {
                options.color = true;
                options.truecolor = true;
            },
        );
        wait_for(|| header_of(&s.out).contains("live"), 2000).await;
        let text = s.out.text();
        assert!(
            text.contains("48;2;20;20;20"),
            "the panel background is drawn"
        );
        s.running.stop(0);
        assert_restored(&s, 0).await;
    });
    for tab in [Tab::Threads, Tab::Log] {
        let rows = tab_screen(&busy(), tab, 80, 24);
        assert!(rows[23].starts_with(" 1-6 tabs · "), "{}", rows[23]);
        assert_eq!(rows[23].contains("j/k move"), tab.listed());
    }
}

#[test]
fn the_three_notes_of_the_tabs_pr_hold() {
    // (a) Below the minimum size the log keeps its lines and the footer.
    let rows = tab_screen(&busy(), Tab::Log, 80, 4);
    assert_eq!(
        rows,
        [
            "log line 1",
            "log line 2",
            "log line 3",
            " 1-6 tabs · enter decide · i inbox · r refresh · q quit"
        ]
    );
    // (b) The Loops count stays red on its own open tab.
    let picture = view_of(&busy(), Tab::Loops, 0, (120, 24));
    assert!(
        picture.rows[1].contains(&Part::Tone(Tone::Red, " 4".to_string())),
        "{:?}",
        picture.rows[1]
    );
    // (c) A panel left without a row is not drawn and gives its title row
    // back: at 80x10 the bare Threads title goes and Failing shows both runs.
    let mut two = busy();
    let mut payroll = two["threads"]["items"][1].clone();
    payroll["id"] = json!("t9");
    payroll["slug"] = json!("payroll");
    two["threads"]["items"]
        .as_array_mut()
        .unwrap()
        .push(payroll);
    let rows = tab_screen(&two, Tab::Overview, 80, 10);
    assert!(
        rows.iter().any(|row| row.contains("─ Failing 2 ")),
        "{rows:#?}"
    );
    assert!(
        rows.iter().any(|row| inner(row) == "payroll failed"),
        "{rows:#?}"
    );
    assert!(
        !rows.iter().any(|row| row.contains("─ Threads")),
        "{rows:#?}"
    );
}

fn moded(mode: Value) -> Value {
    let mut snapshot = busy();
    snapshot["mode"] = mode;
    snapshot
}

fn mode_session(mode: Value, reply: Result<Value, String>) -> (Session, Sent) {
    let sent: Sent = Rc::default();
    let log = Rc::clone(&sent);
    let call = call_with(move |method, params| {
        log.borrow_mut().push((method.to_string(), params.clone()));
        reply.clone()
    });
    let snapshot = moded(mode);
    let s = session_with(
        Rc::new(Cell::new(now())),
        200,
        24,
        fetch_with(move || Ok(snapshot.clone())),
        60_000,
        Some(call),
    );
    (s, sent)
}

fn two_modes() -> Value {
    json!({
        "mode": "entreprise", "pending": false, "modes": ["entreprise", "perso"],
        "modeError": null, "stale": 1, "moves": { "perso": 2 },
    })
}

#[test]
fn shows_the_mode_its_pending_restart_its_hold_and_what_still_moves() {
    run(async {
        let (s, _) = mode_session(two_modes(), Ok(json!({})));
        wait_for(|| header_of(&s.out).contains(" · live"), 2000).await;
        let header = header_of(&s.out);
        assert!(header.contains("mode entreprise"), "{header}");
        assert!(header.contains("1 to move"), "{header}");
        assert!(!header.contains("pending"), "{header}");
        s.keys.emit("\x03");
        assert_restored(&s, 0).await;
        let held = json!({
            "mode": null, "pending": true, "modes": ["perso"],
            "modeError": "mode perso: profiles.chief: unknown kind", "stale": 0, "moves": {},
        });
        let (s, _) = mode_session(held, Ok(json!({})));
        wait_for(|| header_of(&s.out).contains(" · live"), 2000).await;
        let header = header_of(&s.out);
        assert!(header.contains("mode base"), "{header}");
        assert!(header.contains("mode pending restart"), "{header}");
        assert!(
            header.contains("mode held: mode perso: profiles.chief"),
            "{header}"
        );
        assert!(!header.contains("to move"), "{header}");
        s.keys.emit("\x03");
        assert_restored(&s, 0).await;
        // The last mode removed from `fleet.toml` still shows why it is held.
        let orphan = json!({
            "mode": null, "pending": false, "modes": [],
            "modeError": "\"perso\" is not a mode", "stale": 0, "moves": {},
        });
        let (s, _) = mode_session(orphan, Ok(json!({})));
        wait_for(|| header_of(&s.out).contains(" · live"), 2000).await;
        let header = header_of(&s.out);
        assert!(
            header.contains("mode held: \"perso\" is not a mode"),
            "{header}"
        );
        s.keys.emit("\x03");
        assert_restored(&s, 0).await;
    });
}

#[test]
fn m_arms_the_next_mode_and_y_sends_mode_set_with_its_name() {
    run(async {
        let (s, sent) = mode_session(
            two_modes(),
            Ok(json!({ "mode": "perso", "status": "restarting" })),
        );
        wait_for(|| header_of(&s.out).contains(" · live"), 2000).await;
        s.keys.emit("m");
        wait_for(
            || last_row(&s.out).contains("switch to mode perso: 2 open session(s) move"),
            2000,
        )
        .await;
        assert!(calls(&sent).is_empty());
        s.keys.emit("y");
        wait_for(
            || last_row(&s.out).contains("mode perso: the daemon restarts"),
            2000,
        )
        .await;
        assert_eq!(
            calls(&sent),
            vec![(
                "mode-set".to_string(),
                json!({ "name": "perso", "from": "entreprise" })
            )]
        );
        s.keys.emit("\x03");
        assert_restored(&s, 0).await;
    });
}

#[test]
fn y_refuses_an_armed_switch_once_another_mode_runs() {
    run(async {
        let sent: Sent = Rc::default();
        let log = Rc::clone(&sent);
        let call = call_with(move |method, params| {
            log.borrow_mut().push((method.to_string(), params.clone()));
            Ok(json!({ "mode": "perso", "status": "restarting" }))
        });
        let shown = Rc::new(std::cell::RefCell::new(moded(two_modes())));
        let fetched = Rc::clone(&shown);
        let s = session_with(
            Rc::new(Cell::new(now())),
            200,
            24,
            fetch_with(move || Ok(fetched.borrow().clone())),
            50,
            Some(call),
        );
        wait_for(|| header_of(&s.out).contains("mode entreprise"), 2000).await;
        s.keys.emit("m");
        wait_for(|| last_row(&s.out).contains("switch to mode perso"), 2000).await;
        let mut other = two_modes();
        other["mode"] = json!("perso");
        *shown.borrow_mut() = moded(other);
        wait_for(|| header_of(&s.out).contains("mode perso"), 2000).await;
        s.keys.emit("y");
        wait_for(
            || last_row(&s.out).contains("the running mode changed: press m again"),
            2000,
        )
        .await;
        assert!(calls(&sent).is_empty());
        s.keys.emit("\x03");
        assert_restored(&s, 0).await;
    });
}

#[test]
fn another_key_cancels_an_armed_switch_and_no_modes_says_so() {
    run(async {
        let (s, sent) = mode_session(two_modes(), Ok(json!({})));
        wait_for(|| header_of(&s.out).contains(" · live"), 2000).await;
        s.keys.emit("m");
        wait_for(|| last_row(&s.out).contains("switch to mode perso"), 2000).await;
        s.keys.emit("n");
        wait_for(|| last_row(&s.out).contains("mode switch cancelled"), 2000).await;
        s.keys.emit("y");
        assert!(calls(&sent).is_empty());
        s.keys.emit("\x03");
        assert_restored(&s, 0).await;
        let none = json!({
            "mode": null, "pending": false, "modes": [], "modeError": null, "stale": 0, "moves": {},
        });
        let (s, sent) = mode_session(none, Ok(json!({})));
        wait_for(|| header_of(&s.out).contains(" · live"), 2000).await;
        assert!(!header_of(&s.out).contains("mode"), "{}", header_of(&s.out));
        s.keys.emit("m");
        wait_for(
            || last_row(&s.out).contains("no modes: fleet.toml has no [modes]"),
            2000,
        )
        .await;
        s.keys.emit("y");
        assert!(calls(&sent).is_empty());
        s.keys.emit("\x03");
        assert_restored(&s, 0).await;
    });
}

#[test]
fn shows_the_owner_terminal_refusal_of_a_switch_from_a_fleet_pane() {
    run(async {
        let refusal = "owner-terminal action refused: caller descends from fleet session s1; run it from a terminal outside fleet panes".to_string();
        let (s, sent) = mode_session(two_modes(), Err(refusal));
        wait_for(|| header_of(&s.out).contains(" · live"), 2000).await;
        s.keys.emit("m");
        wait_for(|| last_row(&s.out).contains("switch to mode perso"), 2000).await;
        s.keys.emit("y");
        wait_for(|| last_row(&s.out).contains("mode-set: owner-terminal action refused: caller descends from fleet session s1"), 2000).await;
        assert_eq!(calls(&sent).len(), 1);
        s.keys.emit("\x03");
        assert_restored(&s, 0).await;
    });
}

async fn wait_for_screen(out: &FakeOutput, text: &str) {
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    while !shown(out, text) {
        assert!(
            std::time::Instant::now() <= deadline,
            "missing {text:?} on screen: {:#?}",
            out.screen()
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[test]
fn inspects_the_selected_family_and_returns_to_its_row_across_resize() {
    run(async {
        let mut snapshot = busy();
        let threads = snapshot["threads"]["items"].as_array_mut().unwrap();
        threads[0]["note"] = json!("Checking the login migration");
        threads[0]["noteAt"] = json!(iso(now() - MINUTE));
        threads[0]["checks"] = json!("passed");
        threads[0]["review"] = json!("pending");
        threads.push(thread("child", "login-tests", json!({
            "parent": "t1",
            "progress": progress(&["progress", "review"], Value::Null),
            "nextActor": { "actor": "ci", "label": "CI", "reason": "Tests running", "at": null },
            "activity": { "tool": "Bash", "running": true, "at": iso(now()), "stalled": false },
        })));
        let page = json!({
            "epoch": "A", "next": 2, "skipped": 0, "reset": false, "events": [
                {"seq": 1, "at": iso(now()), "kind": "ci", "thread": "t1", "text": "Login checks passed"},
                {"seq": 2, "at": iso(now()), "kind": "relay", "thread": "child", "text": "Child started review"},
            ],
        });
        let s = session_full(
            Rc::new(Cell::new(now())),
            120,
            24,
            (fetch_with(move || Ok(snapshot.clone())), 60_000),
            (series_with(|| Ok(fixed_series())), 60_000),
            None,
            20,
            &|options| {
                let page = page.clone();
                options.timeline = Some(Rc::new(move |_socket, params| {
                    let value = if params["after"].is_null() {
                        page.clone()
                    } else {
                        json!({"epoch": "A", "next": 2, "skipped": 0, "reset": false, "events": []})
                    };
                    Box::pin(async move { Ok(value) })
                }));
            },
        );
        wait_for(|| header_of(&s.out).contains("live"), 2000).await;
        s.keys.emit("2");
        wait_for_screen(&s.out, "Login checks passed").await;
        assert!(shown(&s.out, "Next · You · Answer the question"));
        assert!(shown(&s.out, "CI · passed   Review · pending"));
        assert!(shown(&s.out, "Checking the login migration"));
        assert!(!shown(&s.out, "Child started review"));
        s.out.columns.set(Some(80));
        s.out.resize();
        assert!(!shown(&s.out, "Login checks passed"), "narrow list");
        s.keys.emit("\r");
        wait_for_screen(&s.out, "Login checks passed").await;
        s.keys.emit("]");
        wait_for_screen(&s.out, "Child started review").await;
        assert!(shown(&s.out, "Next · CI · Tests running"));
        assert!(shown(&s.out, "Last observed tool"));
        assert!(!shown(&s.out, "Login checks passed"));
        assert!(shown(&s.out, "Recorded stages"));
        s.out.rows.set(Some(10));
        s.out.resize();
        assert!(
            shown(&s.out, "Child started review"),
            "{:#?}",
            s.out.screen()
        );
        s.out.rows.set(Some(24));
        s.out.resize();
        s.keys.emit("\x1b");
        wait_for(|| lit(&s.out.screen()).contains("login"), 2000).await;
        s.keys.emit("\r");
        wait_for_screen(&s.out, "Child started review").await;
        s.keys.emit("\x03");
        assert_restored(&s, 0).await;
    });
}

fn inbox_session() -> (Session, Sent) {
    let question = question_item(json!([
        {"key": "k-first", "label": "Keep main"},
        {"key": "k-second", "label": "Use review branch"}
    ]));
    let item = with(
        &question,
        json!({ "question": with(&question["question"], json!({
            "recommended": "k-second"
        }))}),
    );
    let sent: Sent = Rc::default();
    let recorded = Rc::clone(&sent);
    let call = call_with(move |method, params| {
        recorded.borrow_mut().push((method.into(), params.clone()));
        match method {
            "item" => Ok(item.clone()),
            "answer-question" => Ok(json!({
                "id": "Q1", "status": "answered",
                "answer": {"key": params["key"], "text": params["text"], "at": iso(now())}
            })),
            _ => panic!("unexpected method {method}"),
        }
    });
    let fetch_log = Rc::clone(&sent);
    let fetched = fetch_with(move || {
        let mut snapshot = busy();
        if !written(&fetch_log).is_empty() {
            snapshot["needsYou"]["questions"]["items"] = json!([]);
        }
        Ok(snapshot)
    });
    (
        session_with(
            Rc::new(Cell::new(now())),
            80,
            24,
            fetched,
            60_000,
            Some(call),
        ),
        sent,
    )
}

#[test]
fn inbox_selects_an_option_and_shows_the_accepted_reply_on_the_same_thread() {
    run(async {
        let (s, sent) = inbox_session();
        wait_for(|| header_of(&s.out).contains("live"), 2000).await;
        s.keys.emit("i");
        wait_for_screen(&s.out, "Inbox · Questions waiting for you").await;
        assert!(!shown(&s.out, "deploy"), "Inbox lists only questions");
        s.keys.emit("\r");
        wait_for_screen(&s.out, "recommended k-second").await;
        s.keys.emit("\x14");
        wait_for_screen(&s.out, "Next · You · Answer the question").await;
        s.keys.emit("a");
        wait_for_screen(&s.out, "› 1. k-first").await;
        s.keys.emit("\x1b[B");
        wait_for_screen(&s.out, "› 2. k-second").await;
        s.keys.emit("\r");
        wait_for_screen(&s.out, "Use review branch)? y confirms").await;
        assert!(written(&sent).is_empty());
        s.keys.emit("y");
        wait_for_screen(&s.out, "answer k-second  Use review branch").await;
        assert_eq!(
            written(&sent),
            vec![(
                "answer-question".into(),
                json!({"id":"Q1", "key":"k-second", "seen":"S1"})
            )]
        );
        s.keys.emit("\x1b");
        wait_for_screen(&s.out, "esc threads").await;
        s.keys.emit("i");
        wait_for_screen(&s.out, "You · Use review branch").await;
        assert!(shown(&s.out, "No questions waiting for you"));
        s.keys.emit("\x03");
        assert_restored(&s, 0).await;
    });
}

#[test]
fn inbox_keeps_explicit_free_text_even_when_it_matches_an_option_key() {
    run(async {
        let (s, sent) = inbox_session();
        wait_for(|| header_of(&s.out).contains("live"), 2000).await;
        s.keys.emit("i");
        s.keys.emit("\r");
        wait_for_screen(&s.out, "› 1. k-first").await;
        s.keys.emit("2");
        wait_for_screen(&s.out, "› 2. k-second").await;
        s.keys.emit("\x1b[B");
        wait_for_screen(&s.out, "› Write a reply").await;
        s.keys.emit("\r");
        wait_for_screen(&s.out, "tab choices").await;
        s.keys.emit("k-first");
        s.keys.emit("\r");
        wait_for_screen(&s.out, "with text \"k-first\"").await;
        assert!(written(&sent).is_empty());
        s.keys.emit("y");
        wait_for_screen(&s.out, "answer \"k-first\" at").await;
        assert_eq!(
            written(&sent),
            vec![(
                "answer-question".into(),
                json!({"id":"Q1", "text":"k-first", "seen":"S1"})
            )]
        );
        s.keys.emit("\x03");
        assert_restored(&s, 0).await;
    });
}

#[test]
fn inbox_thread_link_keeps_the_asking_member_when_the_terminal_is_too_small() {
    run(async {
        let mut snapshot = busy();
        snapshot["threads"]["items"]
            .as_array_mut()
            .unwrap()
            .push(thread("child", "login-tests", json!({"parent": "t1"})));
        snapshot["needsYou"]["questions"]["items"]
            .as_array_mut()
            .unwrap()
            .push(question("Q2", "child", "Which tests?"));
        let item = with(
            &question_item(json!([])),
            json!({
                "question": with(&question("Q2", "child", "Which tests?"), json!({"seen": "S2"})),
            }),
        );
        let (call, sent) = recorded(item);
        let s = session_with(
            Rc::new(Cell::new(now())),
            80,
            24,
            fetch_with(move || Ok(snapshot.clone())),
            60_000,
            Some(call),
        );
        wait_for(|| header_of(&s.out).contains("live"), 2000).await;
        s.keys.emit("i");
        s.keys.emit("j");
        s.keys.emit("\r");
        wait_for_screen(&s.out, "question Q2 · from child · open").await;
        s.out.rows.set(Some(8));
        s.out.resize();
        s.keys.emit("\x14");
        wait_for_screen(&s.out, "too small").await;
        s.keys.emit("\r");
        s.keys.emit("[");
        s.keys.emit("a");
        assert_eq!(
            sent.borrow().as_slice(),
            [("item".into(), json!({"id": "Q2"}))]
        );
        s.out.rows.set(Some(24));
        s.out.resize();
        wait_for_screen(&s.out, "login-tests  2/2").await;
        s.keys.emit("a");
        wait_for_screen(&s.out, "question Q2 · from child · open").await;
        assert_eq!(
            sent.borrow().as_slice(),
            [
                ("item".into(), json!({"id": "Q2"})),
                ("item".into(), json!({"id": "Q2"}))
            ]
        );
        s.keys.emit("\x03");
        assert_restored(&s, 0).await;
    });
}

#[test]
fn the_inspector_shows_the_newest_timestamped_observation() {
    for (note_at, tool_at, expected) in [
        (
            Some(now() - MINUTE),
            Some(now()),
            "Last observed tool · 12:00 · Bash",
        ),
        (
            Some(now() - MINUTE),
            Some(now() - 2 * MINUTE),
            "Agent note · 11:59 · Latest note",
        ),
        (
            Some(now() - MINUTE),
            None,
            "Last observed tool · 12:00 · Bash",
        ),
        (None, Some(now()), "Last observed tool · 12:00 · Bash"),
    ] {
        let mut snapshot = busy();
        let thread = &mut snapshot["threads"]["items"][0];
        thread["note"] = json!("Latest note");
        thread["noteAt"] = json!(note_at.map(iso));
        thread["activity"] = json!({
            "tool": "Bash",
            "running": true,
            "at": iso(now()),
            "toolAt": tool_at.map(iso),
            "stalled": false,
        });
        let rows = tab_screen(&snapshot, Tab::Threads, 120, 24);
        assert!(rows.iter().any(|row| row.contains(expected)), "{rows:#?}");
    }
}

#[test]
fn inbox_keeps_its_thread_hint_visible_when_paging_a_long_text_question() {
    run(async {
        let mut item = question_item(json!([]));
        item["question"]["text"] = json!(
            (1..=160)
                .map(|number| format!("part {number:03}"))
                .collect::<Vec<_>>()
                .join("\n")
        );
        let call = call_with(move |method, params| match method {
            "item" => Ok(item.clone()),
            "answer-question" => Ok(json!({
                "id": "Q1", "status": "answered",
                "answer": {"text": params["text"], "at": iso(now())}
            })),
            _ => panic!("unexpected method {method}"),
        });
        let s = session_with(
            Rc::new(Cell::new(now())),
            40,
            10,
            fetch_with(|| Ok(busy())),
            60_000,
            Some(call),
        );
        wait_for(|| header_of(&s.out).contains("live"), 2000).await;
        s.keys.emit("i");
        s.keys.emit("\r");
        wait_for_screen(&s.out, "question Q1 · from").await;
        for _ in 0..40 {
            s.keys.emit("\x1b[6~");
        }
        wait_for_screen(&s.out, "part 160").await;
        let rows = s.out.screen();
        assert!(
            rows.iter().any(|row| row.contains("ctrl-t inspect thread")),
            "{rows:#?}"
        );
        assert!(
            rows.iter().all(|row| row.chars().count() <= 40),
            "{rows:#?}"
        );
        s.keys.emit("\x1b[5~");
        assert!(
            !shown(&s.out, "part 160"),
            "page up returns to the previous part"
        );
        s.keys.emit("Use this");
        s.keys.emit("\r");
        wait_for_screen(&s.out, "y confirms").await;
        s.keys.emit("y");
        wait_for_screen(&s.out, "answered Q1").await;
        assert!(
            shown(&s.out, "answer \"Use this\" at"),
            "{:#?}",
            s.out.screen()
        );
        s.keys.emit("\x03");
        assert_restored(&s, 0).await;
    });
}

#[test]
fn log_tail_crosses_blocks_and_invalidates_on_height_and_rotation() {
    use fleet::control::log::tail;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("log");
    let line = "x".repeat(4200);
    std::fs::write(&path, format!("old\n{line}\nend\n")).unwrap();
    assert_eq!(tail(&path, 1), ["end"]);
    assert_eq!(tail(&path, 2), [line, "end".to_string()]);
    std::fs::rename(&path, dir.path().join("old")).unwrap();
    std::fs::write(&path, "new\nlast").unwrap();
    assert_eq!(tail(&path, 2), ["new", "last"]);
    let mut file = std::fs::File::open(&path).unwrap();
    // The length observed before a concurrent truncation.
    assert_eq!(
        fleet::control::log::tail_of(&mut file, 9000, 2).unwrap(),
        ["new", "last"]
    );
}
