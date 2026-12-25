//! Port of `test/decisions.test.ts`.
//!
//! Differences: the daemon's fake herdr gets `FAKE_HERDR_DIR` from a wrapper
//! script (a test cannot set the process environment), and the board is
//! driven with the `BoardInput` and `BoardOutput` doubles of `tests/common`.

#[path = "common/board_io.rs"]
mod board_io;
mod common;
#[path = "common/platform.rs"]
mod platform;

use board_io::{FakeInput, FakeOutput, fake_input, fake_output};
use common::database::open_storage;
use common::support::{Setup, call, run};
use common::{FleetFixture, agent_file, files, inert_effect, temp_dir, write_fleet};
use fleet::board::run::{CallFn, call_daemon, gated};
use fleet::config::schema::{HarnessKind, HarnessProfile};
use fleet::control::run::{ControlOptions, RunningControl, start_control};
use fleet::daemon::board::board_item;
use fleet::daemon::daemon::{DaemonOneShotResult, OneShotRequest, start_daemon};
use fleet::daemon::panes::{PaneRequest, PaneStartResult};
use fleet::storage::db::{
    EffectEnd, EffectFields, NewProposal, NewQuestion, ProposalStatus, QuestionFrom,
    QuestionOption, RunEnd, SessionEnd, SessionOutcome, Storage,
};
use fleet::time::{iso_string, now_ms, parse_ms};
use fleet::tools::registry::{ToolEntry, ToolRegistry};
use platform::{fake_herdr, install_fake_harness, node_path, wait_for};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;
use tempfile::TempDir;
use tokio::sync::oneshot;

const MINUTE: i64 = 60_000;
const LIST: &str = "enter decide · j/k move · q back";

fn now() -> i64 {
    parse_ms("2026-10-17T10:00:00.000Z").expect("valid date")
}

fn iso(ms: i64) -> String {
    iso_string(ms)
}

fn proposal(id: &str, base: i64) -> NewProposal {
    NewProposal {
        id: id.to_string(),
        agent: "alpha".into(),
        project: None,
        chain: id.to_string(),
        digest: id.to_string(),
        session_id: "seed".into(),
        tool: "fake.post".into(),
        args: json!({ "body": format!("post {id}") }),
        summary: format!("post {id}"),
        preconditions: Vec::new(),
        status: ProposalStatus::Pending,
        created_at: iso(base - MINUTE),
        expires_at: iso(base + 30 * MINUTE),
        decision: None,
    }
}

fn question(id: &str, created_at: String) -> NewQuestion {
    NewQuestion {
        id: id.to_string(),
        from: QuestionFrom::Agent("alpha".into()),
        project: None,
        chain: id.to_string(),
        digest: id.to_string(),
        session_id: Some("seed".into()),
        text: "which one?".into(),
        options: vec![
            QuestionOption {
                key: "1a".into(),
                label: "the first".into(),
            },
            QuestionOption {
                key: "2".into(),
                label: "the second".into(),
            },
        ],
        created_at,
    }
}

fn seed(storage: &Storage, base: i64) -> i64 {
    let (run, _) = storage.begin_run(1).expect("begin run");
    storage
        .begin_session("seed", run.id, "claude", None, Some("alpha"), None, None)
        .expect("begin session");
    storage
        .end_session(
            "seed",
            &SessionEnd {
                outcome: SessionOutcome::Ok,
                exit_code: Some(0),
                tokens: None,
            },
        )
        .expect("end session");
    storage
        .record_proposal(&proposal("P1", base))
        .expect("record");
    storage
        .record_proposal(&NewProposal {
            tool: "fleet.remember".into(),
            args: json!({ "scope": "agent", "owner": "alpha", "text": "be brief" }),
            ..proposal("M1", base)
        })
        .expect("record");
    storage
        .record_proposal(&NewProposal {
            expires_at: iso(base - MINUTE),
            ..proposal("OLD", base)
        })
        .expect("record");
    storage
        .record_question(&question("Q1", iso(base - MINUTE)))
        .expect("record question");
    storage
        .escalate_question("Q1", "which one?", None, &iso(base))
        .expect("escalate");
    run.id
}

fn registry() -> Rc<ToolRegistry> {
    let mut registry: ToolRegistry = HashMap::new();
    registry.insert(
        "fake.post".to_string(),
        ToolEntry::Effect(Rc::new(inert_effect("fake.post", true))),
    );
    Rc::new(registry)
}

fn data_dir_of(setup: &Setup) -> PathBuf {
    let dir = setup.data_dir();
    std::fs::create_dir_all(&dir).expect("create data dir");
    std::fs::set_permissions(&dir, std::os::unix::fs::PermissionsExt::from_mode(0o700))
        .expect("chmod data dir");
    dir
}

fn failed(error: &dyn std::fmt::Display) -> String {
    error.to_string()
}

// it: returns a whole proposal or question by id after expiring, and refuses an unknown id or other params
#[test]
fn returns_a_whole_proposal_or_question_by_id() {
    let dir = temp_dir();
    let storage = open_storage(dir.path().join("fleet.sqlite")).expect("open");
    seed(&storage, now());
    let at = || now();
    let item = |params: Value| board_item(&storage, Some(&params), Some(&at));
    let first = item(json!({ "id": "P1" })).expect("item");
    assert_eq!(first["kind"], json!("proposal"));
    assert_eq!(first["proposal"]["id"], json!("P1"));
    assert_eq!(first["proposal"]["tool"], json!("fake.post"));
    assert_eq!(first["proposal"]["args"], json!({ "body": "post P1" }));
    assert_eq!(first["proposal"]["preconditions"], json!([]));
    assert_eq!(first["proposal"]["status"], json!("pending"));
    assert_eq!(first["proposal"]["attempts"], json!(0));
    let remember = item(json!({ "id": "M1" })).expect("item");
    assert_eq!(remember["kind"], json!("proposal"));
    assert_eq!(remember["proposal"]["tool"], json!("fleet.remember"));
    assert_eq!(remember["proposal"]["args"]["text"], json!("be brief"));
    let old = item(json!({ "id": "OLD" })).expect("item");
    assert_eq!(old["proposal"]["status"], json!("expired"));
    let asked = item(json!({ "id": "Q1" })).expect("item");
    assert_eq!(asked["kind"], json!("question"));
    assert_eq!(asked["question"]["id"], json!("Q1"));
    assert_eq!(asked["question"]["text"], json!("which one?"));
    assert_eq!(asked["question"]["status"], json!("open"));
    assert_eq!(
        failed(&item(json!({ "id": "NOPE" })).expect_err("unknown")),
        "unknown item NOPE"
    );
    assert_eq!(
        failed(&item(json!({ "id": "P1", "more": 1 })).expect_err("extra")),
        "item takes only an id"
    );
    assert_eq!(
        failed(&item(json!({ "id": 1 })).expect_err("number")),
        "id must be a string"
    );
    assert_eq!(
        failed(&item(json!("P1")).expect_err("string")),
        "params must be an object"
    );
    let live = board_item(&storage, Some(&json!({ "id": "P1" })), None).expect("item");
    assert_eq!(live["kind"], json!("proposal"));
}

// it: answers the owner through the daemon and refuses a fleet session
#[test]
fn answers_the_owner_through_the_daemon_and_refuses_a_fleet_session() {
    run(async {
        let (reply, session_id) = item_from_a_one_shot("harness:\n  kind: claude").await;
        assert_eq!(
            reply,
            json!({
                "ok": false,
                "code": "forbidden",
                "error": format!(
                    "owner action refused: caller descends from fleet session {session_id}; run it from a terminal outside fleet panes"
                ),
            })
        );
    });
}

// it: refuses owner-wide dashboard details to a delegated specialist
#[test]
fn refuses_dashboard_details_to_a_specialists_one_shot() {
    run(async {
        let (reply, session_id) = item_from_a_one_shot(
            "harness:\n  kind: claude\nallow: [\"Bash(fleet status:*)\"]\nspecialist:\n  routing: Backend work",
        )
        .await;
        assert_eq!(
            reply,
            json!({
                "ok": false,
                "code": "refused",
                "error": "item refused: only the owner or chief-of-staff reads dashboard details",
            }),
            "{session_id}"
        );
    });
}

/// Calls `item Q1` through the daemon from a one-shot of an agent with
/// `frontmatter`; the reply and the one-shot's session id.
async fn item_from_a_one_shot(frontmatter: &str) -> (Value, String) {
    {
        let harness = install_fake_harness(temp_dir().path());
        let held_harness = TempDir::new_in("/tmp").expect("dir");
        let harness = {
            let kept = install_fake_harness(held_harness.path());
            drop(harness);
            kept
        };
        let setup = Setup::with_fleet(write_fleet(FleetFixture {
            toml: Some(format!(
                "timezone = \"Europe/Paris\"\n[binaries]\nnode = \"{}\"\nherdr = \"{}\"\nclaude = \"{}\"\n",
                node_path().display(),
                harness.display(),
                harness.display()
            )),
            agents: files(&[("alpha.md", &agent_file(frontmatter, "reply done"))]),
            projects: None,
        }));
        let data = data_dir_of(&setup);
        {
            let storage = open_storage(data.join("fleet.sqlite")).expect("open");
            let run_id = seed(&storage, now_ms());
            storage.end_run(run_id, RunEnd::Clean).expect("end run");
            storage.close().expect("close");
        }
        let mut options = setup.options();
        options.registry = Some(registry());
        let daemon = start_daemon(options).await.expect("start");
        let reply = call(
            &setup.socket(),
            json!({ "method": "item", "params": { "id": "Q1" } }),
        )
        .await;
        assert_eq!(reply["ok"], json!(true));
        assert_eq!(reply["result"]["kind"], json!("question"));
        let script = r#"const s=require("node:net").connect(process.env.FLEET_SOCKET);s.end(JSON.stringify({method:"item",params:{id:"Q1"}})+"\n");s.on("data",(d)=>process.stdout.write(d));"#;
        let cwd = temp_dir();
        let shot = daemon
            .run_one_shot(OneShotRequest {
                label: Default::default(),
                ask: None,
                harness: HarnessProfile {
                    kind: HarnessKind::Claude,
                    model: None,
                    args: None,
                    context_limit: None,
                },
                prompt: format!(
                    "run {}",
                    json!([[node_path().to_string_lossy(), "-e", script]])
                ),
                cwd: cwd.path().to_string_lossy().into_owned(),
                timeout_ms: 60_000,
                agent: Some("alpha".into()),
                chain: None,
                stack: None,
            })
            .await
            .expect("one shot");
        let DaemonOneShotResult::Done { result, session_id } = shot else {
            panic!("paused");
        };
        let text = result
            .text
            .filter(|text| !text.is_empty())
            .expect("no output");
        let ran: Vec<Value> = serde_json::from_str(&text).expect("json output");
        let stdout = ran[0]["stdout"].as_str().expect("stdout");
        let reply = serde_json::from_str::<Value>(stdout).expect("reply");
        drop(held_harness);
        daemon.stop().await.expect("stop");
        (reply, session_id.expect("session id"))
    }
}

struct Booted {
    setup: Setup,
    daemon: fleet::daemon::daemon::Daemon,
    fake: platform::FakeHerdr,
    _wrapper: TempDir,
    _harness: TempDir,
}

fn herdr_wrapper(fake: &platform::FakeHerdr) -> TempDir {
    let dir = temp_dir();
    let path = dir.path().join("herdr");
    std::fs::write(
        &path,
        format!(
            "#!/bin/sh\nFAKE_HERDR_DIR='{}' exec '{}' \"$@\"\n",
            fake.dir.display(),
            fake.binary.display()
        ),
    )
    .expect("write wrapper");
    std::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o755))
        .expect("chmod wrapper");
    dir
}

async fn boot(extra: impl FnOnce(&Storage, i64)) -> Booted {
    let fake = fake_herdr();
    let wrapper = herdr_wrapper(&fake);
    let harness_dir = temp_dir();
    let harness = install_fake_harness(harness_dir.path());
    let setup = Setup::with_fleet(write_fleet(FleetFixture {
        toml: Some(format!(
            "timezone = \"Europe/Paris\"\n[binaries]\nnode = \"{}\"\nherdr = \"{}\"\nclaude = \"{}\"\n",
            node_path().display(),
            wrapper.path().join("herdr").display(),
            harness.display()
        )),
        agents: files(&[(
            "alpha.md",
            &agent_file("harness:\n  kind: claude", "reply done"),
        )]),
        projects: None,
    }));
    let data = data_dir_of(&setup);
    let base = now_ms();
    {
        let storage = open_storage(data.join("fleet.sqlite")).expect("open");
        let run_id = seed(&storage, base);
        storage
            .record_proposal(&NewProposal {
                status: ProposalStatus::Approved,
                ..proposal("U1", base)
            })
            .expect("record");
        storage.begin_effect("U1").expect("begin effect");
        storage
            .end_effect(
                "U1",
                EffectEnd::Unknown,
                &EffectFields {
                    external_ref: None,
                    failure: None,
                },
                &iso(base),
            )
            .expect("end effect");
        storage
            .record_question(&question("Q2", iso(base - MINUTE)))
            .expect("record question");
        storage
            .escalate_question("Q2", "which one?", None, &iso(base))
            .expect("escalate");
        extra(&storage, base);
        let pending: Vec<String> = ["P1", "M1", "OLD", "U1", "EXP", "LONG"]
            .iter()
            .map(|id| id.to_string())
            .collect();
        storage
            .mark_decider(&[], &pending, &[], &iso(base))
            .expect("mark decider");
        storage.end_run(run_id, RunEnd::Clean).expect("end run");
        storage.close().expect("close");
    }
    let mut options = setup.options();
    options.registry = Some(registry());
    let daemon = start_daemon(options).await.expect("start");
    Booted {
        setup,
        daemon,
        fake,
        _wrapper: wrapper,
        _harness: harness_dir,
    }
}

struct Ui {
    board: RunningControl,
    keys: Rc<FakeInput>,
    out: Rc<FakeOutput>,
}

#[derive(Default)]
struct Open {
    columns: Option<usize>,
    rows: Option<usize>,
    call: Option<CallFn>,
}

async fn open(socket: &std::path::Path, options: Open) -> Ui {
    let keys = fake_input();
    let out = fake_output(
        Some(options.columns.unwrap_or(160)),
        Some(options.rows.unwrap_or(60)),
    );
    let board = start_control(ControlOptions {
        socket: socket.to_path_buf(),
        fetch: None,
        call: options.call.map(gated),
        input: keys.clone(),
        output: out.clone(),
        on: Rc::new(|_, _| {}),
        now: None,
        repaint_ms: Some(50),
        fetch_every_ms: Some(60_000),
        timeline: None,
        timeline_every_ms: None,
        log_path: None,
        series: None,
        series_every_ms: None,
        open: None,
        color: false,
        truecolor: false,
    });
    wait_for(
        || {
            out.screen()[0].trim_start().starts_with("fleet control ·")
                && out.screen()[0].contains(" · live")
        },
        5000,
    )
    .await;
    keys.emit("\r");
    wait_for(|| out.screen().last().is_some_and(|row| row == LIST), 5000).await;
    Ui { board, keys, out }
}

impl Ui {
    fn screen(&self) -> Vec<String> {
        self.out.screen()
    }

    fn last(&self) -> String {
        self.screen().last().cloned().unwrap_or_default()
    }

    fn at(&self, back: usize) -> String {
        let screen = self.screen();
        screen
            .len()
            .checked_sub(back)
            .map(|index| screen[index].clone())
            .unwrap_or_default()
    }

    fn press(&self, sequence: &[&str]) {
        for key in sequence {
            self.keys.emit(key);
        }
    }

    fn select(&self, text: &str) {
        for _ in 0..20 {
            self.keys.emit("k");
        }
        for _ in 0..20 {
            if self
                .screen()
                .iter()
                .any(|line| line.starts_with("> ") && line.contains(text))
            {
                return;
            }
            self.keys.emit("j");
        }
        panic!("no entry {text}: {:#?}", self.screen());
    }

    async fn settled(&self, status: &str, gone: &str) {
        self.wait(|ui| ui.last() == status && !ui.screen().iter().any(|line| line.contains(gone)))
            .await;
    }

    async fn left(&self, status: &str, text: &str, count: usize) {
        self.wait(|ui| {
            ui.last() == status
                && ui
                    .screen()
                    .iter()
                    .filter(|line| line.contains(text))
                    .count()
                    == count
        })
        .await;
    }

    async fn header(&self, text: &str) {
        self.wait(|ui| ui.screen()[0] == text).await;
    }

    /// Waits 5 s for `condition`, then fails with the screen.
    async fn wait(&self, condition: impl Fn(&Ui) -> bool) {
        let deadline = std::time::Instant::now() + Duration::from_millis(5000);
        while !condition(self) {
            assert!(
                std::time::Instant::now() <= deadline,
                "condition not met in time: {:#?}",
                self.screen()
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    /// Back on the You list, after the Escape wait.
    async fn listed(&self) {
        self.wait(|ui| ui.last() == LIST).await;
    }
}

async fn item(socket: &std::path::Path, id: &str) -> Value {
    let reply = call(socket, json!({ "method": "item", "params": { "id": id } })).await;
    reply["result"].clone()
}

// it: approves, rejects with a reason, settles an unknown effect, and answers by key and by a confirmed text
#[test]
fn approves_rejects_settles_and_answers() {
    run(async {
        let booted = boot(|_, _| {}).await;
        let socket = booted.setup.socket();
        let ui = open(&socket, Open::default()).await;

        ui.select("proposal P1 ");
        ui.press(&["\r"]);
        ui.header("proposal P1 · fake.post · pending").await;
        assert_eq!(
            ui.last(),
            "a approve · x reject · ↑/↓/space/G scroll · esc back"
        );
        ui.press(&["a"]);
        assert_eq!(
            ui.last(),
            "approve fake.post P1 with these arguments? y confirms, any other key cancels"
        );
        ui.press(&["y"]);
        ui.settled("approved P1", "proposal P1 ").await;
        let approved = item(&socket, "P1").await;
        assert_eq!(approved["proposal"]["decision"]["via"], json!("board"));
        assert!(
            ["approved", "executing", "done", "failed"]
                .contains(&approved["proposal"]["status"].as_str().unwrap_or(""))
        );

        ui.select("proposal M1 ");
        ui.press(&["\r"]);
        ui.header("proposal M1 · fleet.remember · pending").await;
        ui.press(&["x"]);
        assert_eq!(
            ui.last(),
            "reject: w wrong · u unneeded · s style · o other · esc cancel"
        );
        ui.press(&["s"]);
        assert!(
            ui.last().starts_with("reject M1 as style? y confirms"),
            "{}",
            ui.last()
        );
        ui.press(&["y"]);
        ui.settled("rejected M1 (style)", "proposal M1 ").await;
        let rejected = item(&socket, "M1").await;
        assert_eq!(rejected["proposal"]["status"], json!("rejected"));
        assert_eq!(rejected["proposal"]["decision"]["via"], json!("board"));
        assert_eq!(rejected["proposal"]["decision"]["reason"], json!("style"));

        ui.select("unknown  U1 ");
        ui.press(&["\r"]);
        ui.header("proposal U1 · fake.post · unknown").await;
        ui.press(&["f"]);
        assert!(
            ui.last().starts_with("settle U1 as failed? y confirms"),
            "{}",
            ui.last()
        );
        ui.press(&["y"]);
        ui.settled("settled U1 failed", "unknown  U1 ").await;
        assert_eq!(
            item(&socket, "U1").await["proposal"]["status"],
            json!("failed")
        );

        ui.select("question Q1 ");
        ui.press(&["\r"]);
        ui.header("question Q1 · from alpha · open").await;
        assert_eq!(ui.at(2), "answer:");
        ui.press(&["2", "\r"]);
        assert_eq!(ui.last(), "answer Q1 with 2 (the second)? y confirms");
        ui.press(&["y"]);
        ui.left("answered Q1", "question Q", 1).await;
        let answered = item(&socket, "Q1").await;
        assert_eq!(answered["question"]["status"], json!("answered"));
        assert_eq!(answered["question"]["answer"]["key"], json!("2"));

        ui.select("question Q2 ");
        ui.press(&["\r"]);
        ui.header("question Q2 · from alpha · open").await;
        ui.press(&["maybe", "\r"]);
        assert_eq!(
            ui.last(),
            "answer Q2 with text \"maybe\" (5 characters, not an option)? y confirms · v view"
        );
        ui.press(&["y"]);
        ui.left("answered Q2", "question Q", 0).await;
        let texted = item(&socket, "Q2").await;
        assert_eq!(texted["question"]["status"], json!("answered"));
        assert_eq!(texted["question"]["answer"]["text"], json!("maybe"));
        ui.board.stop(0);
        booted.daemon.stop().await.expect("stop");
    });
}

// it: jumps to a blocked pane, refuses to approve a proposal that expired on screen, and takes no second call behind a held reply
#[test]
fn jumps_to_a_blocked_pane_and_refuses_an_expired_proposal() {
    run(async {
        let booted = boot(|_, _| {}).await;
        let cwd = temp_dir();
        let started = booted
            .daemon
            .start_pane_session(PaneRequest {
                label: Default::default(),
                name: "ex".into(),
                harness: HarnessProfile {
                    kind: HarnessKind::Claude,
                    model: Some("m1".into()),
                    args: Some(Vec::new()),
                    context_limit: None,
                },
                cwd: cwd.path().to_string_lossy().into_owned(),
                timeout_ms: None,
                agent: None,
                thread: None,
            })
            .await
            .expect("start pane");
        let PaneStartResult::Started { session_id } = started else {
            panic!("no pane session");
        };
        booted
            .daemon
            .prompt_pane_session(&session_id, "block", 5000, true)
            .await
            .expect("prompt");
        let (release, held) = oneshot::channel::<()>();
        let held = Rc::new(RefCell::new(Some(held)));
        let sent: Rc<RefCell<Vec<String>>> = Rc::default();
        let holding = Rc::new(Cell::new(false));
        let counted = Rc::clone(&sent);
        let waiting = Rc::clone(&holding);
        let call: CallFn = Rc::new(move |socket, method, params| {
            counted.borrow_mut().push(method.to_string());
            let socket = socket.to_path_buf();
            let method = method.to_string();
            let params = params.clone();
            let hold = if waiting.get() && method == "item" {
                held.borrow_mut().take()
            } else {
                None
            };
            Box::pin(async move {
                if let Some(hold) = hold {
                    let _ = hold.await;
                }
                call_daemon(&socket, &method, &params).await
            })
        });
        let ui = open(
            &booted.setup.socket(),
            Open {
                call: Some(call),
                ..Open::default()
            },
        )
        .await;
        let blocked = regex::Regex::new(r"^(> | {2})blocked +\S+ · ex").expect("valid pattern");
        // A slow pane read can miss the first board's 500 ms deadline.
        // This fixture disables the normal periodic refresh for a minute.
        let listed = |ui: &Ui| ui.screen().iter().any(|line| blocked.is_match(line));
        if !listed(&ui) {
            ui.press(&["r"]);
            ui.wait(listed).await;
        }

        ui.select("blocked ");
        ui.press(&["\r"]);
        ui.wait(|ui| ui.last() == "focused ex").await;
        assert_eq!(booted.fake.focused().len(), 1);

        let at = now_ms();
        let expiry = at + 6000;
        {
            let storage =
                open_storage(data_dir_of(&booted.setup).join("fleet.sqlite")).expect("open");
            storage
                .record_proposal(&NewProposal {
                    expires_at: iso(expiry),
                    ..proposal("EXP", at)
                })
                .expect("record");
            storage
                .mark_decider(&[], &["EXP".to_string()], &[], &iso(at))
                .expect("mark decider");
            storage.close().expect("close");
        }
        ui.press(&["r"]);
        wait_for(
            || {
                ui.screen()
                    .iter()
                    .any(|line| line.contains("proposal EXP "))
            },
            5000,
        )
        .await;
        ui.select("proposal EXP ");
        ui.press(&["\r"]);
        ui.header("proposal EXP · fake.post · pending").await;
        wait_for(|| now_ms() > expiry + 100, 15_000).await;
        ui.press(&["a", "y"]);
        wait_for(
            || ui.last() == "fleet control: proposal EXP is expired",
            5000,
        )
        .await;
        assert_eq!(ui.screen()[0], "proposal EXP · fake.post · pending");
        ui.press(&["\u{1b}"]);
        ui.listed().await;
        ui.press(&["r"]);
        wait_for(
            || {
                !ui.screen()
                    .iter()
                    .any(|line| line.contains("proposal EXP "))
            },
            5000,
        )
        .await;

        holding.set(true);
        ui.select("question Q1 ");
        let before = sent.borrow().len();
        ui.press(&["\r"]);
        assert_eq!(ui.last(), "waiting for the daemon…");
        ui.press(&["j", "\r", "q", "a"]);
        assert_eq!(ui.last(), "waiting for the daemon…");
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(sent.borrow()[before..].to_vec(), ["item"]);
        let _ = release.send(());
        ui.header("question Q1 · from alpha · open").await;
        assert_eq!(ui.at(2), "answer:");
        ui.press(&["\u{1b}"]);
        ui.listed().await;
        assert!(
            ui.screen()
                .iter()
                .find(|line| line.starts_with("> "))
                .is_some_and(|line| line.contains("question Q1 "))
        );
        ui.board.stop(0);
        booted.daemon.stop().await.expect("stop");
    });
}

// it: falls back to 80 columns and 24 rows when the terminal reports zero, and gates approval on every line of a long effect
#[test]
fn falls_back_to_the_given_width_and_24_rows() {
    run(async {
        let booted = boot(|storage, base| {
            storage
                .record_proposal(&NewProposal {
                    args: json!({ "body": "x".repeat(4000) }),
                    ..proposal("LONG", base)
                })
                .expect("record");
        })
        .await;
        let ui = open(
            &booted.setup.socket(),
            Open {
                columns: Some(0),
                rows: Some(0),
                ..Open::default()
            },
        )
        .await;
        let narrow = |ui: &Ui| ui.screen().iter().all(|line| line.chars().count() <= 80);
        assert!(narrow(&ui));
        ui.select("proposal LONG ");
        ui.press(&["\r"]);
        ui.wait(|ui| ui.screen()[0].starts_with("proposal LONG"))
            .await;
        assert_eq!(ui.screen().len(), 24);
        assert!(narrow(&ui));
        let range = regex::Regex::new(r"^lines 1-22 of (\d+)$").expect("valid pattern");
        let total: usize = range
            .captures(&ui.at(2))
            .and_then(|found| found[1].parse().ok())
            .expect("total");
        assert!(total > 44, "{total}");
        let unread = |count: usize| {
            format!("scroll through the whole effect before approving: {count} lines not shown")
        };
        ui.press(&["a"]);
        assert_eq!(ui.last(), unread(total - 22));
        ui.press(&["G", "a"]);
        assert_eq!(ui.last(), unread(total - 44));
        let mut ups = vec!["\u{1b}[A"; total - 44];
        ups.push("a");
        ui.press(&ups);
        let screen = ui.screen();
        assert_eq!(
            screen[screen.len() - 2..].to_vec(),
            vec![
                format!("lines 23-44 of {total}"),
                "approve fake.post LONG with these arguments? y confirms, any other key cancels"
                    .to_string(),
            ]
        );
        ui.press(&["n", "\u{1b}"]);
        ui.listed().await;
        ui.board.stop(0);
        booted.daemon.stop().await.expect("stop");
    });
}

#[test]
fn inbox_displays_the_reply_returned_by_the_daemon() {
    run(async {
        let booted = boot(|_, _| {}).await;
        let socket = booted.setup.socket();
        let ui = open(&socket, Open::default()).await;
        ui.press(&["q", "i"]);
        ui.wait(|ui| ui.screen()[0].contains("Inbox")).await;
        ui.select("question Q1 ");
        ui.press(&["\r"]);
        ui.wait(|ui| ui.screen().iter().any(|line| line.contains("› 1.")))
            .await;
        ui.press(&["2", "\r"]);
        assert_eq!(
            item(&socket, "Q1").await["question"]["status"],
            json!("open")
        );
        ui.press(&["y"]);
        ui.wait(|ui| {
            ui.screen()
                .iter()
                .any(|line| line.contains("answer 2  the second at"))
        })
        .await;
        let answered = item(&socket, "Q1").await;
        assert_eq!(answered["question"]["status"], json!("answered"));
        assert_eq!(answered["question"]["answer"]["key"], json!("2"));
        ui.board.stop(0);
        booted.daemon.stop().await.expect("stop");
    });
}
