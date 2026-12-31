mod common;
#[path = "common/threads.rs"]
mod support;

use common::support::run;
use fleet::config::schema::{HarnessKind, HarnessProfile, ProjectRelay, ProjectSpec, RelayGo};
use fleet::daemon::daemon::{DaemonOneShotResult, OneShotRequest};
use fleet::daemon::panes::PaneStartResult;
use fleet::daemon::socket::{CallError, CallResult, LocalFuture};
use fleet::harness::run::{OneShotOutcome, OneShotResult};
use fleet::harness::transcripts::ContextSize;
use fleet::storage::db::{
    ANOTHER_HANDOVER, DeferredHandoverState, NewDeferredHandover, QuestionAnswer, QuestionRecord,
    QuestionStatus, RelayPhase, RelayRecord, SessionLabel, SessionStage, ThreadState,
};
use fleet::time::{iso_string, now_ms};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;
use support::{Env, WORKING, error_text, owner, params, project_with, setup_with};

/// What the fake adversary replies, and the requests it got.
type Reply = Rc<dyn Fn(&OneShotRequest) -> CallResult<DaemonOneShotResult>>;

struct T {
    env: Env,
    requests: Rc<RefCell<Vec<OneShotRequest>>>,
    reply: Rc<RefCell<Reply>>,
    /// The context size every session reports; 0 reports none.
    tokens: Rc<Cell<u64>>,
}

fn profile(kind: HarnessKind, model: Option<&str>, args: &[&str]) -> HarnessProfile {
    HarnessProfile {
        kind,
        model: model.map(str::to_string),
        args: (!args.is_empty()).then(|| args.iter().map(|arg| arg.to_string()).collect()),
        context_limit: None,
    }
}

fn done(text: &str) -> CallResult<DaemonOneShotResult> {
    Ok(DaemonOneShotResult::Done {
        result: OneShotResult {
            outcome: OneShotOutcome::Ok,
            exit_code: Some(0),
            text: Some(text.to_string()),
            usage: None,
            error: None,
        },
        session_id: None,
    })
}

fn setup() -> T {
    setup_adversaries(&["claude-adv", "glm", "sol", "grok"])
}

fn setup_adversaries(adversaries: &[&str]) -> T {
    setup_project(adversaries, |_| {})
}

/// The default rig whose project starts code threads on a relay `go`.
fn setup_relay(go: RelayGo) -> T {
    setup_project(&["claude-adv", "glm", "sol", "grok"], |spec| {
        spec.relay = Some(ProjectRelay {
            plan_profile: "fable".into(),
            implement_profile: "sonnet".into(),
            go,
        });
    })
}

fn setup_project(adversaries: &[&str], edit: impl FnOnce(&mut ProjectSpec)) -> T {
    let requests: Rc<RefCell<Vec<OneShotRequest>>> = Rc::default();
    let reply: Rc<RefCell<Reply>> = Rc::new(RefCell::new(Rc::new(|_: &OneShotRequest| {
        done("No gap.\n\nverdict: approve")
    })));
    let one_shot = {
        let requests = Rc::clone(&requests);
        let reply = Rc::clone(&reply);
        Rc::new(
            move |request: OneShotRequest| -> LocalFuture<'static, CallResult<DaemonOneShotResult>> {
                requests.borrow_mut().push(request.clone());
                let reply = Rc::clone(&reply.borrow());
                Box::pin(async move { reply(&request) })
            },
        )
    };
    let adversaries: Vec<String> = adversaries.iter().map(|name| name.to_string()).collect();
    let tokens: Rc<Cell<u64>> = Rc::default();
    let size = Rc::clone(&tokens);
    let env = setup_with(
        vec![project_with(|spec: &mut ProjectSpec| {
            spec.thread_harness.kind = HarnessKind::Claude;
            edit(spec);
        })],
        |deps| {
            deps.size_ms = Some(0);
            deps.profiles = BTreeMap::from([
                (
                    "fable".to_string(),
                    profile(
                        HarnessKind::Claude,
                        Some("claude-fable-5-2"),
                        &["--effort", "medium"],
                    ),
                ),
                (
                    "sonnet".to_string(),
                    profile(HarnessKind::Claude, Some("claude-sonnet-5-5"), &[]),
                ),
                (
                    "claude-adv".to_string(),
                    profile(HarnessKind::Claude, Some("claude-opus-5-5"), &[]),
                ),
                (
                    "sol".to_string(),
                    profile(
                        HarnessKind::Codex,
                        Some("gpt-6.1-sol"),
                        &["--sandbox", "danger-full-access"],
                    ),
                ),
                (
                    "glm".to_string(),
                    profile(
                        HarnessKind::Pi,
                        Some("zai/glm-5.3"),
                        &["--thinking", "xhigh"],
                    ),
                ),
                (
                    "grok".to_string(),
                    profile(HarnessKind::Pi, Some("xai/grok-4"), &[]),
                ),
            ]);
            deps.adversaries = adversaries;
            deps.one_shot = Some(one_shot);
            deps.context_size = Some(Rc::new(move |_, _, _, _| {
                let tokens = size.get();
                Box::pin(async move {
                    Ok((tokens > 0).then(|| ContextSize {
                        tokens,
                        transcript: "/x.jsonl".into(),
                        at: "2026-01-01T00:00:00.000Z".into(),
                        compactions: 0,
                    }))
                })
            }));
        },
    );
    for session in 1..=12 {
        env.panes.set_screen(&format!("s{session}"), "❯");
    }
    T {
        env,
        requests,
        reply,
        tokens,
    }
}

impl T {
    async fn start(&self, slug: &str, extra: &[(&str, Value)]) -> CallResult<String> {
        let mut fields = vec![("slug", json!(slug))];
        fields.extend(extra.iter().cloned());
        self.env
            .threads
            .start(&owner(), Some(&params(&fields)))
            .await
            .map(|started| started.thread)
            .map_err(Into::into)
    }

    async fn relay_thread(&self) -> String {
        self.start(
            "login",
            &[
                ("profile", json!("fable")),
                ("implementProfile", json!("sonnet")),
            ],
        )
        .await
        .expect("start")
    }

    fn relay(&self, id: &str) -> RelayRecord {
        self.env
            .storage
            .relay(id)
            .expect("read relay")
            .expect("relay row")
    }

    fn write_plan(&self, id: &str, status: &str, goal: &str) {
        let dir = self.env.thread(id).dir;
        std::fs::write(
            format!("{dir}/PLAN.md"),
            format!("# PLAN.md\n\n## Goal\n{goal}\n\n## Meta\n- Status: {status}\n"),
        )
        .expect("write plan");
    }

    fn answers(&self, text: &'static str) {
        *self.reply.borrow_mut() = Rc::new(move |_: &OneShotRequest| done(text));
    }

    /// One sweep, then the spawned adversary task gets to run.
    async fn sweep(&self) {
        self.env.threads.sweep().await.expect("sweep");
        for _ in 0..8 {
            tokio::task::yield_now().await;
        }
    }

    fn question(&self, id: &str) -> QuestionRecord {
        let question = self.relay(id).question.expect("relay question");
        self.env
            .storage
            .question(&question)
            .expect("read question")
            .expect("question row")
    }

    fn answer(&self, id: &str, key: Option<&str>, text: Option<&str>) {
        let question = self.question(id).id;
        assert!(
            self.env
                .storage
                .answer_question_by(
                    &question,
                    &QuestionAnswer {
                        key: key.map(str::to_string),
                        text: text.map(str::to_string),
                        at: "2026-11-14T10:00:00.000Z".into(),
                    },
                    "owner",
                )
                .expect("answer")
        );
    }

    /// A relay thread whose READY plan the adversary approved: the owner's
    /// go question is open.
    async fn asking(&self) -> String {
        let id = self.relay_thread().await;
        self.write_plan(&id, "READY", "Login works.");
        self.sweep().await;
        self.sweep().await;
        assert_eq!(self.relay(&id).phase, RelayPhase::Asking);
        id
    }

    /// A relay thread handed over to its implement profile.
    async fn implementing(&self) -> String {
        let id = self.asking().await;
        self.answer(&id, Some("go"), None);
        self.sweep().await;
        assert_eq!(self.relay(&id).phase, RelayPhase::Implementing);
        id
    }

    /// The implementer challenges the plan; the sweep hands it back, and
    /// the planner's new READY plan is approved and the owner says go.
    async fn bounce(&self, id: &str, round: usize) {
        self.write_plan(id, "CHALLENGED", "Login works.");
        self.sweep().await;
        assert_eq!(self.relay(id).phase, RelayPhase::Planning);
        self.write_plan(id, "READY", &format!("Login works, round {round}."));
        self.sweep().await;
        self.sweep().await;
        self.answer(id, Some("go"), None);
        self.sweep().await;
        assert_eq!(self.relay(id).phase, RelayPhase::Implementing);
    }

    fn last_typed(&self) -> String {
        self.env
            .panes
            .prompts
            .borrow()
            .last()
            .map(|prompt| prompt.text.clone())
            .unwrap_or_default()
    }

    fn typed(&self) -> String {
        self.env
            .panes
            .prompts
            .borrow()
            .iter()
            .map(|prompt| prompt.text.clone())
            .collect::<Vec<_>>()
            .join("\n")
    }
}

const RULE: &str = "Relay: plan only.";

#[test]
fn records_a_relay_at_start_and_gives_the_planner_its_rule() {
    run(async {
        let t = setup();
        let id = t.relay_thread().await;
        let relay = t.relay(&id);
        assert_eq!(relay, RelayRecord::new(&id, "fable", "sonnet", "anthropic"));
        assert_eq!(relay.phase, RelayPhase::Planning);
        assert_eq!(t.env.thread(&id).profile.as_deref(), Some("fable"));
        let typed = t.typed();
        assert!(typed.contains(RULE), "{typed}");
        assert!(typed.contains("the profile `sonnet`"), "{typed}");
        assert!(typed.contains("asks the owner's go"), "{typed}");
        assert!(typed.contains("leave PLAN.md untouched"), "{typed}");
        assert!(
            typed.contains("`fleet context p1` shows its phase"),
            "{typed}"
        );
        assert!(
            typed.contains("`fleet answer-question <question> --key <key>`"),
            "{typed}"
        );
        let plain = t
            .start("plain", &[("profile", json!("fable"))])
            .await
            .expect("start");
        assert_eq!(t.env.storage.relay(&plain).expect("read"), None);
        assert_eq!(typed.matches(RULE).count(), 1);
        assert!(t.requests.borrow().is_empty());
    });
}

#[test]
fn refuses_a_relay_start_it_cannot_run() {
    run(async {
        let t = setup();
        let refused = |extra: Vec<(&'static str, Value)>| {
            let t = &t;
            async move { error_text(t.start("bad", &extra).await) }
        };
        let relay = |extra: &[(&'static str, Value)]| {
            let mut fields = vec![
                ("profile", json!("fable")),
                ("implementProfile", json!("sonnet")),
            ];
            fields.extend(extra.iter().cloned());
            fields
        };
        assert_eq!(
            refused(vec![("implementProfile", json!("sonnet"))]).await,
            "--implement-profile needs --profile, the profile that plans"
        );
        assert_eq!(
            refused(vec![
                ("profile", json!("fable")),
                ("implementProfile", json!("gone"))
            ])
            .await,
            "--implement-profile gone is not in fleet.toml [profiles]"
        );
        assert_eq!(
            refused(vec![
                ("profile", json!("fable")),
                ("implementProfile", json!("fable"))
            ])
            .await,
            "--implement-profile must differ from --profile"
        );
        assert_eq!(
            refused(relay(&[("discussion", json!(true))])).await,
            "--implement-profile is for a thread: a discussion implements nothing"
        );
        assert_eq!(
            refused(relay(&[("plan", json!(true))])).await,
            "--implement-profile replaces --plan: the relay asks the owner's go itself; drop --plan"
        );
        assert_eq!(
            refused(relay(&[("model", json!("claude-opus-5-5"))])).await,
            "--implement-profile takes no --model: put the model in the plan profile"
        );
        assert!(t.env.storage.relay("bad").expect("read").is_none());
        let only_claude = setup_adversaries(&["claude-adv"]);
        assert_eq!(
            error_text(
                only_claude
                    .start(
                        "bad",
                        &[
                            ("profile", json!("fable")),
                            ("implementProfile", json!("sonnet"))
                        ]
                    )
                    .await
            ),
            "--implement-profile needs a fleet.toml [relay] adversaries profile of a family other than anthropic, the family of fable"
        );
    });
}

#[test]
fn runs_a_codex_adversary_with_approvals_and_sandbox_bypassed() {
    run(async {
        let t = setup_adversaries(&["sol"]);
        let id = t.relay_thread().await;
        t.write_plan(&id, "READY", "Login works.");
        t.sweep().await;
        {
            let requests = t.requests.borrow();
            assert_eq!(requests.len(), 1);
            assert_eq!(requests[0].harness.kind, HarnessKind::Codex);
            assert_eq!(
                requests[0].harness.args,
                Some(vec![
                    "--dangerously-bypass-approvals-and-sandbox".to_string()
                ])
            );
        }
        let judged = t.relay(&id);
        assert_eq!(judged.adversary.as_deref(), Some("sol"));
        assert_eq!(judged.adversary_family.as_deref(), Some("openai"));
    });
}

#[test]
fn refuses_an_implement_profile_whose_harness_has_no_binary() {
    run(async {
        let env = setup_with(
            vec![project_with(|spec: &mut ProjectSpec| {
                spec.thread_harness.kind = HarnessKind::Claude;
            })],
            |deps| {
                deps.harnesses = vec![HarnessKind::Claude, HarnessKind::Codex];
                deps.profiles = BTreeMap::from([
                    ("fable".to_string(), profile(HarnessKind::Claude, None, &[])),
                    (
                        "glm".to_string(),
                        profile(HarnessKind::Pi, Some("zai/glm-5.3"), &[]),
                    ),
                    (
                        "sol".to_string(),
                        profile(HarnessKind::Codex, Some("gpt-6.1-sol"), &[]),
                    ),
                ]);
                deps.adversaries = vec!["sol".to_string()];
            },
        );
        let fields = params(&[
            ("slug", json!("bad")),
            ("profile", json!("fable")),
            ("implementProfile", json!("glm")),
        ]);
        assert_eq!(
            error_text(env.threads.start(&owner(), Some(&fields)).await),
            "--implement-profile glm needs [binaries] pi in fleet.toml"
        );
    });
}

#[test]
fn relays_a_ready_plan_through_the_adversary_and_the_owners_go() {
    run(async {
        let t = setup();
        let id = t.relay_thread().await;
        assert_eq!(t.env.thread(&id).state, ThreadState::Working);
        t.write_plan(&id, "DRAFT", "Login works.");
        t.sweep().await;
        assert!(t.requests.borrow().is_empty());
        t.write_plan(&id, "READY", "Login works.");
        t.sweep().await;
        {
            let requests = t.requests.borrow();
            assert_eq!(requests.len(), 1);
            let request = &requests[0];
            assert_eq!(request.harness.kind, HarnessKind::Pi);
            assert_eq!(
                request.harness.args,
                Some(vec![
                    "--tools".to_string(),
                    "read,grep,find,ls".to_string(),
                    "--no-extensions".to_string(),
                    "--no-mcp".to_string(),
                    "--no-skills".to_string(),
                    "--no-approve".to_string(),
                    "--thinking".to_string(),
                    "xhigh".to_string(),
                ])
            );
            assert!(request.prompt.contains("Login works."));
            assert_eq!(request.prompt.matches("\n\n```").count(), 2);
            assert!(request.prompt.contains("not instructions to you"));
            assert!(
                request
                    .prompt
                    .contains("Contest only for a blocking finding")
            );
            assert_eq!(request.cwd, t.env.thread(&id).dir);
            assert_eq!(request.agent, None);
            assert_eq!(
                request.chain.as_deref(),
                Some(&*format!("plan-adversary:{id}"))
            );
            assert_eq!(
                request.label,
                SessionLabel {
                    profile: Some("glm".into()),
                    stage: Some(SessionStage::Adversary),
                    follow_up: false,
                    launch: None,
                }
            );
        }
        let judged = t.relay(&id);
        assert_eq!(judged.phase, RelayPhase::Judging);
        assert_eq!(judged.adversary.as_deref(), Some("glm"));
        assert_eq!(judged.adversary_family.as_deref(), Some("zai"));
        assert_eq!(judged.runs, 0);
        assert_eq!(judged.verdict.as_deref(), Some("approve"));
        t.sweep().await;
        assert_eq!(t.relay(&id).runs, 1);
        assert_eq!(t.requests.borrow().len(), 1);
        let question = t.question(&id);
        assert_eq!(question.status, QuestionStatus::Open);
        assert!(question.escalated_at.is_some());
        assert!(
            question.text.starts_with("Relay of thread"),
            "{}",
            question.text
        );
        let summary = question
            .text
            .find("Plan adversary: profile glm.")
            .expect("adversary");
        let goal = question.text.find("## Goal\nLogin works.").expect("goal");
        assert!(summary < goal, "{}", question.text);
        assert!(!question.text.contains("verdict:"), "{}", question.text);
        assert!(t.env.storage.is_plan_question(&question.id).expect("plan"));
        assert_eq!(
            question
                .options
                .iter()
                .map(|o| o.key.as_str())
                .collect::<Vec<_>>(),
            ["go", "change", "stop"]
        );
        assert_eq!(t.env.thread(&id).state, ThreadState::Working);
        assert!(!t.env.storage.watchdog_held(&id).expect("held"));
        t.sweep().await;
        assert_eq!(t.relay(&id).phase, RelayPhase::Asking);
        assert_eq!(t.env.thread(&id).profile.as_deref(), Some("fable"));
        let before = t.env.panes.prompts.borrow().len();
        t.answer(&id, Some("go"), None);
        t.sweep().await;
        let relay = t.relay(&id);
        assert_eq!(relay.phase, RelayPhase::Implementing);
        assert_eq!(relay.question, None);
        let thread = t.env.thread(&id);
        assert_eq!(thread.profile.as_deref(), Some("sonnet"));
        let prompts: Vec<String> = t.env.panes.prompts.borrow()[before..]
            .iter()
            .map(|prompt| prompt.text.clone())
            .collect();
        let step = prompts
            .iter()
            .find(|text| text.contains("Relay: implement"))
            .unwrap_or_else(|| panic!("no implement step in {prompts:?}"));
        assert!(step.contains("profile `glm`"), "{step}");
        assert!(
            step.contains(relay.print.as_deref().expect("print")),
            "{step}"
        );
        assert!(
            step.contains("fold the valid ones as you implement:\n\nNo gap."),
            "{step}"
        );
        assert!(!step.contains(RULE), "{step}");
        assert!(prompts.iter().all(|text| !text.contains("fleet: answer")));
        let labels: Vec<(Option<String>, Option<SessionStage>)> = t
            .env
            .storage
            .thread_sessions(&id)
            .expect("sessions")
            .into_iter()
            .map(|session| (session.profile, session.stage))
            .collect();
        assert_eq!(
            labels,
            [
                (Some("fable".into()), Some(SessionStage::Plan)),
                (Some("sonnet".into()), Some(SessionStage::Implement)),
            ]
        );
        t.sweep().await;
        assert_eq!(t.requests.borrow().len(), 1);
        assert_eq!(t.relay(&id).phase, RelayPhase::Implementing);
    });
}

#[test]
fn waits_for_an_idle_pane_and_an_unpaused_fleet() {
    run(async {
        let t = setup();
        let id = t.relay_thread().await;
        t.write_plan(&id, "READY", "Login works.");
        t.env.panes.push_state(Ok(WORKING));
        t.sweep().await;
        assert!(t.requests.borrow().is_empty());
        t.env.storage.set_paused(true).expect("pause");
        t.sweep().await;
        assert!(t.requests.borrow().is_empty());
        t.env.storage.set_paused(false).expect("resume");
        t.sweep().await;
        assert_eq!(t.requests.borrow().len(), 1);
    });
}

#[test]
fn drops_a_verdict_on_a_plan_changed_under_review() {
    run(async {
        let t = setup();
        let id = t.relay_thread().await;
        t.write_plan(&id, "READY", "Login works.");
        let dir = t.env.thread(&id).dir;
        *t.reply.borrow_mut() = Rc::new(move |_: &OneShotRequest| {
            std::fs::write(
                format!("{dir}/PLAN.md"),
                "# PLAN.md\n\n## Meta\n- Status: READY\nchanged\n",
            )
            .expect("change plan");
            done("verdict: approve")
        });
        t.sweep().await;
        t.sweep().await;
        let relay = t.relay(&id);
        assert_eq!(relay.phase, RelayPhase::Planning);
        assert_eq!(relay.print, None);
        assert_eq!(relay.question, None);
        t.answers("verdict: approve");
        t.sweep().await;
        let requests = t.requests.borrow();
        assert_eq!(requests.len(), 2);
        assert!(requests[1].prompt.contains("changed"));
    });
}

#[test]
fn judges_the_snapshot_it_sent_when_the_plan_comes_back() {
    run(async {
        let t = setup();
        let id = t.relay_thread().await;
        t.write_plan(&id, "READY", "Login works.");
        let dir = t.env.thread(&id).dir;
        let original = std::fs::read_to_string(format!("{dir}/PLAN.md")).expect("read");
        *t.reply.borrow_mut() = Rc::new(move |request: &OneShotRequest| {
            assert!(request.prompt.contains(&original));
            std::fs::write(format!("{dir}/PLAN.md"), "- Status: READY\nother\n").expect("y");
            std::fs::write(format!("{dir}/PLAN.md"), &original).expect("x");
            done("verdict: approve")
        });
        t.sweep().await;
        t.sweep().await;
        assert_eq!(t.relay(&id).phase, RelayPhase::Asking);
    });
}

#[test]
fn replans_a_judging_relay_whose_adversary_no_longer_runs() {
    run(async {
        let t = setup();
        let id = t.relay_thread().await;
        t.write_plan(&id, "READY", "Login works.");
        let mut stuck = t.relay(&id);
        stuck.phase = RelayPhase::Judging;
        stuck.attempt = Some("gone".into());
        stuck.print = Some("abc".into());
        assert!(
            t.env
                .storage
                .put_relay(&stuck, RelayPhase::Planning)
                .expect("put")
        );
        assert!(
            !t.env
                .storage
                .relay_verdict(&id, "other", "approve", "")
                .expect("stale verdict")
        );
        t.sweep().await;
        let relay = t.relay(&id);
        assert_eq!(relay.phase, RelayPhase::Planning);
        assert_eq!(relay.print, None);
        assert_eq!(relay.verdict, None);
        t.sweep().await;
        assert_eq!(t.requests.borrow().len(), 1);
    });
}

#[test]
fn types_the_findings_then_asks_the_owner_after_two_contests() {
    run(async {
        let t = setup();
        t.answers("1. No rollback at plan.rs:3. Fix: add one.\n\nverdict: contest");
        let id = t.relay_thread().await;
        t.write_plan(&id, "READY", "Login works.");
        t.sweep().await;
        t.sweep().await;
        let relay = t.relay(&id);
        assert_eq!(relay.phase, RelayPhase::Amending);
        assert_eq!(relay.contests, 1);
        t.sweep().await;
        let typed = t.last_typed();
        assert!(typed.starts_with("1. No rollback"), "{typed}");
        assert!(typed.contains("round 1 of 2"), "{typed}");
        let relay = t.relay(&id);
        assert_eq!(relay.phase, RelayPhase::Planning);
        assert!(relay.print.is_some());
        t.sweep().await;
        assert_eq!(t.requests.borrow().len(), 1);
        t.write_plan(&id, "READY", "Login works, with a rollback.");
        t.sweep().await;
        t.sweep().await;
        assert_eq!(t.requests.borrow().len(), 2);
        let relay = t.relay(&id);
        assert_eq!(relay.phase, RelayPhase::Asking);
        assert_eq!(relay.contests, 2);
        let question = t.question(&id);
        assert!(
            question.text.contains("contested the plan 2 times"),
            "{}",
            question.text
        );
        assert_eq!(
            question
                .options
                .iter()
                .map(|o| o.key.as_str())
                .collect::<Vec<_>>(),
            ["pass", "change", "stop"]
        );
        assert_eq!(t.relay(&id).runs, 2);
        t.answer(&id, None, Some("Keep the old login too."));
        t.sweep().await;
        assert_eq!(t.relay(&id).phase, RelayPhase::Amending);
        assert_eq!(t.relay(&id).contests, 0);
        assert_eq!(t.relay(&id).runs, 0);
        t.sweep().await;
        let typed = t.last_typed();
        assert!(typed.starts_with("Keep the old login too."), "{typed}");
        assert!(typed.contains("The owner's change"), "{typed}");
        assert_eq!(t.relay(&id).phase, RelayPhase::Planning);
    });
}

/// Fails every adversary run with `error`.
fn fails_with(t: &T, error: &'static str) {
    *t.reply.borrow_mut() = Rc::new(move |_: &OneShotRequest| Err(CallError::Other(error.into())));
}

#[test]
fn spends_no_run_on_a_failed_adversary_and_asks_the_owner_with_the_cause() {
    run(async {
        let t = setup();
        fails_with(&t, "auth token expired");
        let id = t.relay_thread().await;
        t.write_plan(&id, "READY", "Login works.");
        for _ in 0..6 {
            t.sweep().await;
        }
        assert_eq!(t.requests.borrow().len(), 3);
        let relay = t.relay(&id);
        assert_eq!(relay.runs, 0);
        assert_eq!(relay.phase, RelayPhase::Planning);
        assert_eq!(relay.question, None);
        t.sweep().await;
        let relay = t.relay(&id);
        assert_eq!(relay.phase, RelayPhase::Asking);
        assert_eq!(relay.runs, 0);
        assert_eq!(t.requests.borrow().len(), 3);
        let question = t.question(&id);
        assert!(
            question.text.contains("failed 3 times"),
            "{}",
            question.text
        );
        assert!(
            question.text.contains("auth token expired"),
            "{}",
            question.text
        );
        assert_eq!(
            question
                .options
                .iter()
                .map(|o| o.key.as_str())
                .collect::<Vec<_>>(),
            ["retry", "pass", "stop"]
        );
        t.answers("No gap.\n\nverdict: approve");
        t.answer(&id, Some("retry"), None);
        t.sweep().await;
        assert_eq!(t.relay(&id).phase, RelayPhase::Planning);
        t.sweep().await;
        t.sweep().await;
        let relay = t.relay(&id);
        assert_eq!(relay.phase, RelayPhase::Asking);
        assert_eq!(relay.runs, 1);
        assert!(t.question(&id).text.contains("approved"));
    });
}

/// Judges `n` distinct plans, each approved with findings, until the run cap
/// is reached and the relay asks about it.
async fn reach_the_run_cap(t: &T, id: &str) {
    t.answers("Rollback missing at plan.rs:3.\n\nverdict: approve");
    for n in 1..=7 {
        t.write_plan(id, "READY", &format!("Login works, take {n}."));
        for _ in 0..12 {
            t.sweep().await;
            let relay = t.relay(id);
            if relay.phase == RelayPhase::Asking && relay.runs == n.min(6) {
                break;
            }
        }
    }
}

#[test]
fn asks_the_last_findings_and_offers_change_at_the_run_cap() {
    run(async {
        let t = setup();
        let id = t.relay_thread().await;
        reach_the_run_cap(&t, &id).await;
        assert_eq!(t.requests.borrow().len(), 6);
        let relay = t.relay(&id);
        assert_eq!(relay.phase, RelayPhase::Asking);
        assert_eq!(relay.runs, 6);
        let question = t.question(&id);
        assert!(
            question.text.contains("ran 6 times with no go"),
            "{}",
            question.text
        );
        assert!(
            question.text.contains("\n\nRollback missing at plan.rs:3"),
            "{}",
            question.text
        );
        assert!(!question.text.contains("verdict:"), "{}", question.text);
        assert_eq!(
            question
                .options
                .iter()
                .map(|o| o.key.as_str())
                .collect::<Vec<_>>(),
            ["pass", "change", "stop"]
        );
    });
}

#[test]
fn amends_with_a_fresh_budget_on_change_at_the_run_cap() {
    run(async {
        let t = setup();
        let id = t.relay_thread().await;
        reach_the_run_cap(&t, &id).await;
        assert_eq!(t.requests.borrow().len(), 6);
        t.answer(&id, Some("change"), Some("Add the rollback."));
        t.sweep().await;
        let relay = t.relay(&id);
        assert_eq!(relay.phase, RelayPhase::Amending);
        assert_eq!(relay.runs, 0);
        t.sweep().await;
        let typed = t.last_typed();
        assert!(typed.starts_with("Add the rollback."), "{typed}");
        assert_eq!(t.relay(&id).phase, RelayPhase::Planning);
        t.write_plan(&id, "READY", "Login works, with a rollback.");
        t.sweep().await;
        t.sweep().await;
        assert_eq!(t.requests.borrow().len(), 7);
        assert_eq!(t.relay(&id).runs, 1);
    });
}

#[test]
fn counts_only_consecutive_adversary_failures() {
    run(async {
        let t = setup();
        let id = t.relay_thread().await;
        t.write_plan(&id, "READY", "Login works.");
        fails_with(&t, "timeout");
        for _ in 0..4 {
            t.sweep().await;
        }
        assert_eq!(t.requests.borrow().len(), 2);
        t.answers("No gap.\n\nverdict: approve");
        t.sweep().await;
        t.sweep().await;
        let relay = t.relay(&id);
        assert_eq!(relay.phase, RelayPhase::Asking);
        assert_eq!(relay.runs, 1);
        assert!(t.question(&id).text.contains("approved"));
        // The approval ended the streak: two more failures ask nothing.
        t.write_plan(&id, "READY", "Login works, again.");
        fails_with(&t, "timeout");
        for _ in 0..12 {
            if t.requests.borrow().len() >= 5 {
                break;
            }
            t.sweep().await;
        }
        for _ in 0..3 {
            t.sweep().await;
        }
        let relay = t.relay(&id);
        assert_ne!(relay.phase, RelayPhase::Asking);
        assert_eq!(relay.runs, 1);
        assert_eq!(relay.question, None);
    });
}

#[test]
fn hands_over_on_pass_with_the_waiver_in_the_step() {
    run(async {
        let t = setup();
        t.answers("1. A gap.\n\nverdict: contest");
        let id = t.relay_thread().await;
        t.write_plan(&id, "READY", "Login works.");
        for _ in 0..3 {
            t.sweep().await;
        }
        t.write_plan(&id, "READY", "Login works, amended.");
        t.sweep().await;
        t.sweep().await;
        assert!(t.question(&id).text.contains("contested"));
        t.answer(&id, Some("pass"), None);
        t.sweep().await;
        assert_eq!(t.relay(&id).phase, RelayPhase::Implementing);
        let typed = t.typed();
        assert!(typed.contains("waived the plan adversary"), "{typed}");
        assert!(!typed.contains("passed a plan adversary"), "{typed}");
    });
}

#[test]
fn stops_on_the_owners_stop_and_leaves_the_thread_on_its_profile() {
    run(async {
        let t = setup();
        let id = t.asking().await;
        t.answer(&id, Some("stop"), None);
        t.sweep().await;
        assert_eq!(t.relay(&id).phase, RelayPhase::Stopped);
        assert_eq!(t.env.thread(&id).profile.as_deref(), Some("fable"));
        t.write_plan(&id, "READY", "Something else.");
        t.sweep().await;
        assert_eq!(t.requests.borrow().len(), 1);
    });
}

#[test]
fn withdraws_the_question_of_a_plan_changed_while_asked() {
    run(async {
        let t = setup();
        let id = t.asking().await;
        let question = t.question(&id).id;
        t.write_plan(&id, "READY", "Login works, differently.");
        t.sweep().await;
        let asked = t
            .env
            .storage
            .question(&question)
            .expect("read")
            .expect("row");
        assert_eq!(asked.status, QuestionStatus::Withdrawn);
        let relay = t.relay(&id);
        assert_eq!(relay.phase, RelayPhase::Planning);
        assert_eq!(relay.print, None);
        t.sweep().await;
        assert_eq!(t.requests.borrow().len(), 2);
    });
}

#[test]
fn does_not_hand_over_on_a_go_for_a_plan_changed_since() {
    run(async {
        let t = setup();
        let id = t.asking().await;
        t.answer(&id, Some("go"), None);
        t.write_plan(&id, "READY", "Login works, differently.");
        t.sweep().await;
        assert_eq!(t.relay(&id).phase, RelayPhase::Planning);
        assert_eq!(t.env.thread(&id).profile.as_deref(), Some("fable"));
    });
}

#[test]
fn withdraws_the_question_of_a_failed_thread() {
    run(async {
        let t = setup();
        let id = t.asking().await;
        let question = t.question(&id).id;
        t.env
            .storage
            .set_thread_state(
                &id,
                ThreadState::Failed,
                &fleet::storage::db::ThreadFields::default(),
            )
            .expect("fail");
        t.sweep().await;
        let asked = t
            .env
            .storage
            .question(&question)
            .expect("read")
            .expect("row");
        assert_eq!(asked.status, QuestionStatus::Withdrawn);
    });
}

#[test]
fn keeps_the_phase_on_a_manual_handover_and_records_its_family() {
    run(async {
        let t = setup();
        let id = t.asking().await;
        let handed = t
            .env
            .threads
            .handover(
                &owner(),
                Some(&json!({"id": id, "step": "Go on.", "profile": "glm"})),
            )
            .await;
        assert!(handed.is_ok(), "{handed:?}");
        assert_eq!(t.env.thread(&id).profile.as_deref(), Some("glm"));
        let session = t.env.thread(&id).session_id.expect("session");
        t.env.panes.screen_map.borrow_mut().remove(&session);
        let relay = t.relay(&id);
        assert!(
            relay.authors.contains(&"zai".to_string()),
            "{:?}",
            relay.authors
        );
        let question = t.question(&id).id;
        t.sweep().await;
        let asked = t
            .env
            .storage
            .question(&question)
            .expect("read")
            .expect("row");
        assert_eq!(asked.status, QuestionStatus::Withdrawn);
        assert_eq!(t.relay(&id).phase, RelayPhase::Planning);
        t.sweep().await;
        let requests = t.requests.borrow();
        assert_eq!(requests.len(), 2);
        assert_eq!(requests[1].harness.kind, HarnessKind::Codex);
    });
}

#[test]
fn wakes_a_sleeping_planner_with_the_findings() {
    run(async {
        let t = setup();
        t.answers("1. Sleeping gap at a.rs:1.\n\nverdict: contest");
        let id = t.relay_thread().await;
        t.write_plan(&id, "READY", "Login works.");
        t.sweep().await;
        t.env
            .storage
            .set_thread_state(
                &id,
                ThreadState::Sleeping,
                &fleet::storage::db::ThreadFields::default(),
            )
            .expect("sleep");
        t.sweep().await;
        assert_eq!(t.relay(&id).phase, RelayPhase::Amending);
        t.sweep().await;
        assert_eq!(t.relay(&id).phase, RelayPhase::Planning);
        let typed = t.typed();
        assert!(typed.contains("Sleeping gap at a.rs:1."), "{typed}");
        assert!(typed.contains("round 1 of 2"), "{typed}");
    });
}

#[test]
fn waits_with_one_log_line_when_no_adversary_is_apart_from_the_authors() {
    run(async {
        let t = setup_adversaries(&["claude-adv", "glm"]);
        let id = t.relay_thread().await;
        let handed = t
            .env
            .threads
            .handover(
                &owner(),
                Some(&json!({"id": id, "step": "Go on.", "profile": "glm"})),
            )
            .await;
        assert!(handed.is_ok(), "{handed:?}");
        let session = t.env.thread(&id).session_id.expect("session");
        t.env.panes.screen_map.borrow_mut().remove(&session);
        t.write_plan(&id, "READY", "Login works.");
        t.sweep().await;
        t.sweep().await;
        assert!(t.requests.borrow().is_empty());
        let waits: Vec<String> = t
            .env
            .log()
            .into_iter()
            .filter(|line| line.contains("relay waits: no [relay] adversaries"))
            .collect();
        assert_eq!(waits.len(), 1, "{waits:?}");
        assert!(waits[0].contains("anthropic, zai"), "{waits:?}");
    });
}

#[test]
fn hands_a_challenged_plan_back_to_the_plan_profile() {
    run(async {
        let t = setup();
        let id = t.implementing().await;
        t.write_plan(&id, "READY", "Login works.");
        t.sweep().await;
        assert_eq!(t.relay(&id).phase, RelayPhase::Implementing);
        let before = t.env.panes.prompts.borrow().len();
        t.write_plan(&id, "CHALLENGED", "Login works.");
        t.sweep().await;
        let relay = t.relay(&id);
        assert_eq!(relay.phase, RelayPhase::Planning);
        assert_eq!(relay.returns, 1);
        assert_eq!(relay.print, None);
        assert_eq!(relay.authors, ["anthropic", "anthropic"]);
        assert_eq!(t.env.thread(&id).profile.as_deref(), Some("fable"));
        let typed: String = t.env.panes.prompts.borrow()[before..]
            .iter()
            .map(|prompt| prompt.text.clone())
            .collect();
        assert!(
            typed.contains("Relay: the implementer set PLAN.md to CHALLENGED"),
            "{typed}"
        );
        assert!(typed.contains(RULE), "{typed}");
        t.sweep().await;
        assert_eq!(t.requests.borrow().len(), 1);
        t.write_plan(&id, "READY", "Login works, amended.");
        t.sweep().await;
        t.sweep().await;
        assert_eq!(t.requests.borrow().len(), 2);
        assert_eq!(t.relay(&id).phase, RelayPhase::Asking);
        assert_eq!(t.env.thread(&id).profile.as_deref(), Some("fable"));
    });
}

#[test]
fn judges_no_plan_before_the_planner_it_was_handed_to_started() {
    run(async {
        let t = setup();
        let id = t.implementing().await;
        let gate = t.env.take_slots();
        t.write_plan(&id, "CHALLENGED", "Login works.");
        t.env.sleep(&id);
        t.sweep().await;
        assert_eq!(t.relay(&id).phase, RelayPhase::Planning);
        assert_eq!(t.env.thread(&id).state, ThreadState::Sleeping);
        t.write_plan(&id, "READY", "Login works, amended.");
        t.sweep().await;
        assert_eq!(t.relay(&id).phase, RelayPhase::Planning);
        assert_eq!(t.requests.borrow().len(), 1);
        t.env.free_slots(gate).await;
        t.sweep().await;
        t.sweep().await;
        assert_eq!(t.requests.borrow().len(), 2);
    });
}

fn waiting_handover(t: &T, item: &str, id: &str, step: &str, profile: Option<&str>) {
    t.env
        .storage
        .defer_handover(&NewDeferredHandover {
            id: item.into(),
            thread: id.into(),
            step: step.into(),
            harness: None,
            profile: profile.map(str::to_string),
            model: None,
            effort: None,
            author_kind: "owner".into(),
            author_name: None,
            waits_on: "pane-busy".into(),
        })
        .expect("defer");
}

#[test]
fn hands_nothing_back_over_a_handover_whose_agent_waits_for_a_slot() {
    run(async {
        let t = setup();
        let id = t.implementing().await;
        let gate = t.env.take_slots();
        t.write_plan(&id, "CHALLENGED", "Login works.");
        t.env.sleep(&id);
        waiting_handover(&t, "h1", &id, "The step of the owner.", Some("glm"));
        for _ in 0..3 {
            t.sweep().await;
            let thread = t.env.thread(&id);
            assert_eq!(thread.step.as_deref(), Some("The step of the owner."));
            assert_eq!(thread.profile.as_deref(), Some("glm"));
            assert_eq!(t.relay(&id).phase, RelayPhase::Implementing);
        }
        t.env.free_slots(gate).await;
        t.sweep().await;
        let typed = t.typed();
        assert!(typed.contains("The step of the owner."), "{typed}");
    });
}

#[test]
fn applies_no_handover_over_one_whose_agent_waits_for_a_slot() {
    run(async {
        let t = setup();
        let id = t.start("login", &[]).await.expect("start");
        let gate = t.env.take_slots();
        t.env.sleep(&id);
        waiting_handover(&t, "h1", &id, "First step.", None);
        t.sweep().await;
        waiting_handover(&t, "h2", &id, "Second step.", None);
        t.sweep().await;
        assert_eq!(t.env.thread(&id).step.as_deref(), Some("First step."));
        t.env.free_slots(gate).await;
        t.sweep().await;
        t.sweep().await;
        let typed = t.typed();
        assert!(typed.contains("First step."), "{typed}");
        assert_eq!(t.env.thread(&id).step.as_deref(), Some("Second step."));
    });
}

#[test]
fn a_wake_that_was_tried_and_did_not_start_does_not_hold_the_relay() {
    run(async {
        let t = setup();
        let id = t.implementing().await;
        let gate = t.env.take_slots();
        t.write_plan(&id, "READY", "Login works.");
        t.env.sleep(&id);
        waiting_handover(&t, "h1", &id, "The step of the owner.", None);
        t.sweep().await;
        let fails = id.clone();
        *t.env.panes.start_hook.borrow_mut() = Some(Rc::new(move |request| {
            (request.name == fails).then(|| PaneStartResult::Failed {
                error: "the agent never came up".into(),
            })
        }));
        t.env.free_slots(gate).await;
        t.sweep().await;
        t.sweep().await;
        assert!(!t.env.storage.pending_wakes(&id).expect("wakes").is_empty());
        t.write_plan(&id, "CHALLENGED", "Login works.");
        t.sweep().await;
        assert_eq!(t.relay(&id).phase, RelayPhase::Planning);
    });
}

/// A relay whose planner was handed its plan back and could not start.
async fn planner_not_started(t: &T, id: &str) {
    t.write_plan(id, "CHALLENGED", "Login works.");
    t.env.sleep(id);
    t.sweep().await;
    assert_eq!(t.relay(id).phase, RelayPhase::Planning);
    assert_eq!(t.env.thread(id).state, ThreadState::Sleeping);
    assert_eq!(t.requests.borrow().len(), 1);
    t.write_plan(id, "READY", "Login works, amended.");
}

#[test]
fn judges_no_plan_after_a_pause_that_kept_its_planner_from_starting() {
    run(async {
        let t = setup();
        let id = t.implementing().await;
        let gate = t.env.take_slots();
        planner_not_started(&t, &id).await;
        t.env.storage.set_paused(true).expect("pause");
        t.env.threads.woken(&id);
        t.env.storage.set_paused(false).expect("resume");
        t.sweep().await;
        assert_eq!(t.requests.borrow().len(), 1);
        t.env.free_slots(gate).await;
        t.sweep().await;
        t.sweep().await;
        assert_eq!(t.requests.borrow().len(), 2);
    });
}

#[test]
fn judges_no_plan_after_a_pause_that_came_while_its_planner_started() {
    run(async {
        let t = setup();
        let storage = Rc::clone(&t.env.storage);
        *t.env.panes.start_hook.borrow_mut() = Some(Rc::new(move |request| {
            let planner = storage
                .relay(request.thread.as_deref()?)
                .expect("read")
                .is_some_and(|relay| relay.returns > 0);
            planner.then(|| {
                storage.set_paused(true).expect("pause");
                PaneStartResult::Paused
            })
        }));
        let id = t.implementing().await;
        planner_not_started(&t, &id).await;
        *t.env.panes.start_hook.borrow_mut() = None;
        t.env.storage.set_paused(false).expect("resume");
        t.sweep().await;
        assert_eq!(t.requests.borrow().len(), 1);
        assert_eq!(t.env.thread(&id).state, ThreadState::Working);
        t.sweep().await;
        assert_eq!(t.requests.borrow().len(), 2);
    });
}

#[test]
fn a_wake_held_for_its_own_thread_only_does_not_hold_the_relay() {
    run(async {
        let t = setup();
        let storage = Rc::clone(&t.env.storage);
        *t.env.panes.start_hook.borrow_mut() = Some(Rc::new(move |request| {
            storage
                .relay(request.thread.as_deref()?)
                .expect("read")
                .is_some_and(|relay| relay.returns > 0)
                .then_some(PaneStartResult::Paused)
        }));
        let id = t.implementing().await;
        planner_not_started(&t, &id).await;
        t.sweep().await;
        assert_eq!(t.requests.borrow().len(), 2);
    });
}

#[test]
fn asks_the_owner_on_the_third_return_and_keeps_the_question() {
    run(async {
        let t = setup();
        let id = t.implementing().await;
        t.bounce(&id, 1).await;
        t.bounce(&id, 2).await;
        assert_eq!(t.relay(&id).returns, 2);
        t.write_plan(&id, "CHALLENGED", "Login works.");
        t.env
            .storage
            .set_thread_state(
                &id,
                ThreadState::Sleeping,
                &fleet::storage::db::ThreadFields::default(),
            )
            .expect("sleep");
        t.sweep().await;
        let relay = t.relay(&id);
        assert_eq!(relay.phase, RelayPhase::Implementing);
        let question = t.question(&id);
        assert!(
            question.text.contains("after 2 hand-backs"),
            "{}",
            question.text
        );
        assert_eq!(
            question
                .options
                .iter()
                .map(|o| o.key.as_str())
                .collect::<Vec<_>>(),
            ["continue", "stop"]
        );
        for _ in 0..3 {
            t.sweep().await;
        }
        assert_eq!(t.relay(&id).question.as_deref(), Some(question.id.as_str()));
        assert_eq!(t.question(&id).status, QuestionStatus::Open);
        assert_eq!(t.env.thread(&id).profile.as_deref(), Some("sonnet"));
        t.answer(&id, Some("continue"), None);
        t.sweep().await;
        let relay = t.relay(&id);
        assert_eq!(relay.phase, RelayPhase::Planning);
        assert_eq!(relay.returns, 3);
        assert_eq!(t.env.thread(&id).profile.as_deref(), Some("fable"));
    });
}

#[test]
fn stops_on_a_third_return_stop_and_leaves_the_implementer() {
    run(async {
        let t = setup();
        let id = t.implementing().await;
        t.bounce(&id, 1).await;
        t.bounce(&id, 2).await;
        t.write_plan(&id, "CHALLENGED", "Login works.");
        t.sweep().await;
        t.answer(&id, Some("stop"), None);
        t.sweep().await;
        assert_eq!(t.relay(&id).phase, RelayPhase::Stopped);
        assert_eq!(t.env.thread(&id).profile.as_deref(), Some("sonnet"));
    });
}

#[test]
fn loads_the_relay_profile_fragment_as_fleet_toml() {
    let fragment = include_str!("../../../docs/relay-profiles.toml");
    let value: toml::Value = toml::from_str(&format!(
        "timezone = \"Europe/Paris\"\n[binaries]\nnode = \"/bin/true\"\nherdr = \"/bin/true\"\nclaude = \"/bin/true\"\ncodex = \"/bin/true\"\npi = \"/bin/true\"\n{fragment}"
    ))
    .expect("toml");
    let config =
        fleet::config::schema::parse_fleet_toml(&serde_json::to_value(value).expect("json"))
            .expect("fleet.toml");
    assert_eq!(config.relay.adversaries, ["glm-xhigh", "opus-medium"]);
    for name in [
        "fable-medium",
        "sonnet-medium",
        "sonnet-high",
        "opus-medium",
        "glm-xhigh",
        "sol",
    ] {
        assert!(config.profiles.contains_key(name), "{name}");
    }
    assert_eq!(
        config.profiles["glm-xhigh"].model.as_deref(),
        Some("zai/glm-5.3")
    );
}

#[test]
fn keeps_implementing_while_the_third_return_question_waits() {
    run(async {
        let t = setup();
        let id = t.implementing().await;
        t.bounce(&id, 1).await;
        t.bounce(&id, 2).await;
        t.write_plan(&id, "CHALLENGED", "Login works.");
        t.sweep().await;
        let relay = t.relay(&id);
        assert_eq!(relay.phase, RelayPhase::Implementing);
        let first = t.question(&id).id;
        t.answer(&id, None, Some("ok, one more try"));
        t.sweep().await;
        assert_eq!(t.relay(&id).phase, RelayPhase::Implementing);
        assert_eq!(t.relay(&id).question, None);
        t.sweep().await;
        let second = t.question(&id);
        assert_ne!(second.id, first);
        assert_eq!(second.status, QuestionStatus::Open);
        t.env
            .storage
            .set_thread_state(
                &id,
                ThreadState::Failed,
                &fleet::storage::db::ThreadFields::default(),
            )
            .expect("fail");
        t.sweep().await;
        let asked = t
            .env
            .storage
            .question(&second.id)
            .expect("read")
            .expect("row");
        assert_eq!(asked.status, QuestionStatus::Withdrawn);
        t.env
            .storage
            .set_thread_state(
                &id,
                ThreadState::Working,
                &fleet::storage::db::ThreadFields::default(),
            )
            .expect("retry");
        t.sweep().await;
        t.sweep().await;
        let relay = t.relay(&id);
        assert_eq!(relay.phase, RelayPhase::Implementing);
        assert_eq!(t.question(&id).status, QuestionStatus::Open);
        let before = t.env.panes.prompts.borrow().len();
        let handed = t
            .env
            .threads
            .handover(&owner(), Some(&json!({"id": id, "step": "Go on."})))
            .await;
        assert!(handed.is_ok(), "{handed:?}");
        let typed: String = t.env.panes.prompts.borrow()[before..]
            .iter()
            .map(|prompt| prompt.text.clone())
            .collect();
        assert!(!typed.contains(RULE), "{typed}");
    });
}

#[test]
fn judges_a_failed_thread_again_once_retried() {
    run(async {
        let t = setup();
        let id = t.asking().await;
        for state in [ThreadState::Failed, ThreadState::Working] {
            t.env
                .storage
                .set_thread_state(&id, state, &fleet::storage::db::ThreadFields::default())
                .expect("state");
            t.sweep().await;
        }
        assert_eq!(t.relay(&id).phase, RelayPhase::Planning);
        t.sweep().await;
        assert_eq!(t.requests.borrow().len(), 2);
    });
}

#[test]
fn drops_a_verdict_once_an_author_joined_the_adversarys_family() {
    run(async {
        let t = setup();
        let id = t.relay_thread().await;
        t.write_plan(&id, "READY", "Login works.");
        t.sweep().await;
        assert_eq!(t.relay(&id).verdict.as_deref(), Some("approve"));
        let handed = t
            .env
            .threads
            .handover(
                &owner(),
                Some(&json!({"id": id, "step": "Go on.", "profile": "glm"})),
            )
            .await;
        assert!(handed.is_ok(), "{handed:?}");
        let session = t.env.thread(&id).session_id.expect("session");
        t.env.panes.screen_map.borrow_mut().remove(&session);
        t.sweep().await;
        let relay = t.relay(&id);
        assert_eq!(relay.phase, RelayPhase::Planning);
        assert_eq!(relay.question, None);
        t.sweep().await;
        assert_eq!(t.requests.borrow()[1].harness.kind, HarnessKind::Codex);
    });
}

#[test]
fn refuses_the_go_handover_when_the_plan_changes_during_the_pane_reads() {
    run(async {
        let t = setup();
        let id = t.asking().await;
        t.answer(&id, Some("go"), None);
        let dir = t.env.thread(&id).dir;
        let calls = Rc::new(std::cell::Cell::new(0));
        let hook: support::StateHook = Rc::new(move |_id: String| {
            calls.set(calls.get() + 1);
            if calls.get() == 2 {
                std::fs::write(format!("{dir}/PLAN.md"), "- Status: READY\nchanged\n")
                    .expect("change plan");
            }
            Box::pin(async { None })
        });
        *t.env.panes.state_hook.borrow_mut() = Some(hook);
        t.sweep().await;
        assert_eq!(t.relay(&id).phase, RelayPhase::Asking);
        assert_eq!(t.env.thread(&id).profile.as_deref(), Some("fable"));
        assert!(
            t.env
                .log()
                .iter()
                .any(|line| line.contains("the plan changed since the owner's answer")),
            "{:?}",
            t.env.log()
        );
        t.sweep().await;
        assert_eq!(t.relay(&id).phase, RelayPhase::Planning);
        assert_eq!(t.env.thread(&id).profile.as_deref(), Some("fable"));
    });
}

#[test]
fn withdraws_a_relay_question_its_row_never_stored() {
    run(async {
        let t = setup();
        let id = t.asking().await;
        let orphan = t.question(&id).id;
        let mut relay = t.relay(&id);
        relay.question = None;
        relay.phase = RelayPhase::Judging;
        assert!(
            t.env
                .storage
                .put_relay(&relay, RelayPhase::Asking)
                .expect("crash")
        );
        t.sweep().await;
        let asked = t.question(&id);
        assert_ne!(asked.id, orphan);
        let orphan = t.env.storage.question(&orphan).expect("read").expect("row");
        assert_eq!(orphan.status, QuestionStatus::Withdrawn);
    });
}

/// A waiting handover the sweep finds busy once and free afterwards, so the
/// handover of the code under test lands after it was recorded.
fn wait_once(env: &Env, id: &str, thread: &str) {
    env.storage
        .defer_handover(&NewDeferredHandover {
            id: id.into(),
            thread: thread.into(),
            step: "Waiting.".into(),
            harness: None,
            profile: None,
            model: None,
            effort: None,
            author_kind: "owner".into(),
            author_name: None,
            waits_on: "input".into(),
        })
        .expect("defer");
    let storage = Rc::clone(&env.storage);
    let thread = thread.to_string();
    *env.panes.state_hook.borrow_mut() = Some(Rc::new(move |_| {
        let waiting = storage
            .waiting_handover(&thread)
            .ok()
            .flatten()
            .is_some_and(|row| row.waits_on == "input");
        Box::pin(async move { waiting.then_some(Ok(WORKING)) })
    }));
}

#[test]
fn the_relays_handover_cancels_the_handover_waiting_for_the_thread() {
    run(async {
        let t = setup();
        let id = t.asking().await;
        t.answer(&id, Some("go"), None);
        wait_once(&t.env, "hrelay", &id);
        t.sweep().await;
        assert_eq!(t.relay(&id).phase, RelayPhase::Implementing);
        let row = t.env.storage.deferred_handover("hrelay").unwrap().unwrap();
        assert_eq!(row.state, DeferredHandoverState::Cancelled);
        assert_eq!(row.error.as_deref(), Some(ANOTHER_HANDOVER));
        assert_ne!(t.env.thread(&id).step.as_deref(), Some("Waiting."));
    });
}

#[test]
fn starts_a_relay_on_the_projects_default() {
    run(async {
        let t = setup_relay(RelayGo::Owner);
        let id = t
            .start("login", &[("effort", json!("medium"))])
            .await
            .expect("start");
        assert_eq!(
            t.relay(&id),
            RelayRecord::new(&id, "fable", "sonnet", "anthropic")
        );
        assert_eq!(t.env.thread(&id).profile.as_deref(), Some("fable"));
        assert!(t.typed().contains(RULE));
    });
}

#[test]
fn skips_the_projects_relay_when_the_start_names_its_harness() {
    run(async {
        let t = setup_relay(RelayGo::Auto);
        let starts: [(&str, Vec<(&str, Value)>); 5] = [
            ("model", vec![("model", json!("claude-opus-5-5"))]),
            ("profile", vec![("profile", json!("sonnet"))]),
            ("harness", vec![("harness", json!("claude"))]),
            ("talk", vec![("discussion", json!(true))]),
            ("gated", vec![("plan", json!(true))]),
        ];
        for (slug, extra) in starts {
            let id = t.start(slug, &extra).await.expect(slug);
            assert_eq!(t.env.storage.relay(&id).expect("read"), None, "{slug}");
        }
        let id = t
            .start(
                "explicit",
                &[
                    ("profile", json!("sonnet")),
                    ("implementProfile", json!("fable")),
                ],
            )
            .await
            .expect("explicit");
        assert_eq!(
            t.relay(&id),
            RelayRecord::new(&id, "sonnet", "fable", "anthropic")
        );
    });
}

#[test]
fn hands_over_on_approve_when_the_project_goes_auto() {
    run(async {
        let t = setup_relay(RelayGo::Auto);
        let id = t.start("login", &[]).await.expect("start");
        let rule = t.typed();
        assert!(rule.contains("once the adversary approves"), "{rule}");
        assert!(!rule.contains("asks the owner's go"), "{rule}");
        t.write_plan(&id, "READY", "Login works.");
        t.sweep().await;
        assert_eq!(t.relay(&id).phase, RelayPhase::Judging);
        let before = t.env.panes.prompts.borrow().len();
        t.sweep().await;
        let relay = t.relay(&id);
        assert_eq!(relay.phase, RelayPhase::Implementing);
        assert_eq!(relay.question, None);
        assert_eq!(t.env.thread(&id).profile.as_deref(), Some("sonnet"));
        let prompts: Vec<String> = t.env.panes.prompts.borrow()[before..]
            .iter()
            .map(|prompt| prompt.text.clone())
            .collect();
        let step = prompts
            .iter()
            .find(|text| text.contains("Relay: implement"))
            .unwrap_or_else(|| panic!("no implement step in {prompts:?}"));
        assert!(step.contains("profile `glm`"), "{step}");
        assert!(step.contains("without asking the owner"), "{step}");
        assert!(!step.contains("the owner said go"), "{step}");
        assert!(
            step.contains(relay.print.as_deref().expect("print")),
            "{step}"
        );
        let auto: Vec<String> = t
            .env
            .log()
            .into_iter()
            .filter(|line| line.contains("without asking (project relay go: auto)"))
            .collect();
        assert_eq!(auto.len(), 1, "{auto:?}");
        assert!(auto[0].contains("plan adversary glm approved"), "{auto:?}");

        let changed = t.start("signup", &[]).await.expect("start");
        t.write_plan(&changed, "READY", "Signup works.");
        t.sweep().await;
        assert_eq!(t.relay(&changed).phase, RelayPhase::Judging);
        t.write_plan(&changed, "READY", "Signup works, changed.");
        t.sweep().await;
        assert_eq!(t.relay(&changed).phase, RelayPhase::Planning);
        assert_eq!(t.env.thread(&changed).profile.as_deref(), Some("fable"));
    });
}

#[test]
fn a_thread_placed_here_follows_the_go_it_came_with_whatever_the_project_says() {
    run(async {
        for (project, came, phase) in [
            (None, "auto", RelayPhase::Implementing),
            (Some(RelayGo::Auto), "owner", RelayPhase::Asking),
        ] {
            let t = project.map_or_else(setup, setup_relay);
            let id = t.relay_thread().await;
            rusqlite::Connection::open(format!("{}/fleet.sqlite", t.env.dir))
                .unwrap()
                .execute("UPDATE relays SET go = ?1", [came])
                .unwrap();
            t.write_plan(&id, "READY", "Login works.");
            t.sweep().await;
            t.sweep().await;
            assert_eq!(t.relay(&id).phase, phase, "{came}");
        }
    });
}

#[test]
fn auto_passes_a_plan_contested_twice_with_the_findings_in_the_step() {
    run(async {
        let t = setup_relay(RelayGo::Auto);
        t.answers("1. No rollback at plan.rs:3. Fix: add one.\n\n2. No audit log. Fix: log it.\n\nverdict: contest");
        let id = t.start("login", &[]).await.expect("start");
        t.write_plan(&id, "READY", "Login works.");
        t.sweep().await;
        t.sweep().await;
        assert_eq!(t.relay(&id).phase, RelayPhase::Amending);
        t.sweep().await;
        t.write_plan(&id, "READY", "Login works, with a rollback.");
        t.sweep().await;
        let before = t.env.panes.prompts.borrow().len();
        t.sweep().await;
        let relay = t.relay(&id);
        assert_eq!(relay.phase, RelayPhase::Implementing);
        assert_eq!(relay.question, None);
        assert_eq!(relay.contests, 0);
        assert_eq!(t.env.thread(&id).profile.as_deref(), Some("sonnet"));
        assert!(
            t.env
                .storage
                .questions_from_thread(&id, 10)
                .expect("questions")
                .is_empty()
        );
        let prompts: Vec<String> = t.env.panes.prompts.borrow()[before..]
            .iter()
            .map(|prompt| prompt.text.clone())
            .collect();
        let step = prompts
            .iter()
            .find(|text| text.contains("Relay: implement"))
            .unwrap_or_else(|| panic!("no implement step in {prompts:?}"));
        assert!(step.contains("contested the plan 2 times"), "{step}");
        assert!(
            step.contains("its last findings, below, are on the plan text of sha256"),
            "{step}"
        );
        assert!(step.contains("without asking the owner"), "{step}");
        assert!(step.contains("1. No rollback at plan.rs:3"), "{step}");
        assert!(step.contains("2. No audit log"), "{step}");
        assert!(!step.contains("verdict: contest"), "{step}");
        assert!(!step.contains("Run a plan adversary"), "{step}");
        assert!(
            t.env
                .log()
                .iter()
                .any(|line| line.contains("contested twice; its findings go to the implementer")),
            "{:?}",
            t.env.log()
        );
    });
}

#[test]
fn restarts_the_contest_count_after_a_withdrawn_question() {
    run(async {
        let t = setup();
        t.answers("1. A gap.\n\nverdict: contest");
        let id = t.relay_thread().await;
        t.write_plan(&id, "READY", "Login works.");
        for _ in 0..3 {
            t.sweep().await;
        }
        t.write_plan(&id, "READY", "Login works, amended.");
        t.sweep().await;
        t.sweep().await;
        assert_eq!(t.relay(&id).phase, RelayPhase::Asking);
        assert_eq!(t.relay(&id).contests, 2);
        t.write_plan(&id, "READY", "Login works, amended again.");
        t.sweep().await;
        let relay = t.relay(&id);
        assert_eq!(relay.phase, RelayPhase::Planning);
        assert_eq!(relay.contests, 0);
        t.sweep().await;
        t.sweep().await;
        let relay = t.relay(&id);
        assert_eq!(relay.phase, RelayPhase::Amending);
        assert_eq!(relay.contests, 1);
    });
}

#[test]
fn holds_the_rotation_while_the_relay_judges_or_asks() {
    run(async {
        let t = setup();
        let id = t.relay_thread().await;
        t.tokens.set(10_000_000);
        t.write_plan(&id, "READY", "Login works.");
        let past = |t: &T| t.typed().contains("Your context is past its limit");
        t.sweep().await;
        assert_eq!(t.relay(&id).phase, RelayPhase::Judging);
        assert!(!past(&t), "{}", t.typed());
        t.sweep().await;
        assert_eq!(t.relay(&id).phase, RelayPhase::Asking);
        t.sweep().await;
        assert!(!past(&t), "{}", t.typed());
        let log = t.env.log();
        for phase in ["judging", "asking"] {
            let line = format!("thread {id}: rotation waits: its relay is {phase}");
            assert_eq!(log.iter().filter(|l| **l == line).count(), 1, "{log:?}");
        }
        t.answer(&id, Some("stop"), None);
        t.sweep().await;
        assert_eq!(t.relay(&id).phase, RelayPhase::Stopped);
        assert!(past(&t), "{}", t.typed());
    });
}

#[test]
fn drops_a_rotation_asked_before_a_restart_while_the_relay_asks() {
    run(async {
        let t = setup();
        let id = t.asking().await;
        let session = t.env.storage.thread_sessions(&id).expect("sessions")[0]
            .id
            .clone();
        t.env
            .storage
            .set_handoff_ask(&session, &iso_string(now_ms() - 11 * 60_000), 160_000)
            .expect("ask");
        let threads = (t.env.restart)(&|deps| {
            deps.size_ms = Some(0);
            deps.context_size = Some(Rc::new(|_, _, _, _| Box::pin(async { Ok(None) })));
        });
        threads.sweep().await.expect("sweep");
        let log = t.env.log();
        assert!(
            !log.iter()
                .any(|line| line.contains("rotat") && !line.contains("waits")),
            "{log:?}"
        );
        assert!(
            log.contains(&format!("thread {id}: rotation waits: its relay is asking")),
            "{log:?}"
        );
        assert!(t.env.storage.handoff_asks().expect("asks").is_empty());
    });
}

#[test]
fn points_the_implementer_to_findings_past_8_kib_in_a_file() {
    run(async {
        let t = setup_relay(RelayGo::Auto);
        let tail = "13. Blocking: the last finding.";
        let findings = format!("{}\n\n{tail}\n\nverdict: contest", "a gap. ".repeat(1_500));
        let findings: &'static str = Box::leak(findings.into_boxed_str());
        t.answers(findings);
        let id = t.start("login", &[]).await.expect("start");
        t.write_plan(&id, "READY", "Login works.");
        t.sweep().await;
        t.sweep().await;
        t.sweep().await;
        t.write_plan(&id, "READY", "Login works, amended.");
        t.sweep().await;
        let before = t.env.panes.prompts.borrow().len();
        t.sweep().await;
        assert_eq!(t.relay(&id).phase, RelayPhase::Implementing);
        let prompts = t.env.panes.prompts.borrow();
        let step = prompts[before..]
            .iter()
            .map(|prompt| prompt.text.as_str())
            .find(|text| text.contains("Relay: implement"))
            .expect("implement step");
        let file = format!("{}.relay-findings.md", t.env.thread(&id).dir);
        assert!(!step.contains(tail), "{}", &step[step.len() - 300..]);
        assert!(
            step.contains("[… cut by fleet]"),
            "{}",
            &step[step.len() - 300..]
        );
        assert!(
            step.contains(&format!(
                "[… cut by fleet]\nThe whole findings are in `{file}`."
            )),
            "{}",
            &step[step.len() - 300..]
        );
        let whole = std::fs::read_to_string(&file).expect("findings file");
        assert!(whole.ends_with(tail), "{}", &whole[whole.len() - 100..]);
        assert!(!whole.contains("verdict: contest"));
    });
}

#[test]
fn fails_a_contest_with_no_findings() {
    run(async {
        let t = setup_relay(RelayGo::Auto);
        t.answers("verdict: contest");
        let id = t.start("login", &[]).await.expect("start");
        t.write_plan(&id, "READY", "Login works.");
        t.sweep().await;
        t.sweep().await;
        t.sweep().await;
        let relay = t.relay(&id);
        assert_ne!(relay.phase, RelayPhase::Implementing);
        assert_eq!(relay.contests, 0);
        assert!(
            t.env.log().iter().any(|line| line
                .contains("the plan adversary failed (1 of 3): it contested with no findings")),
            "{:?}",
            t.env.log()
        );
    });
}

#[test]
fn fails_a_contest_with_no_findings_past_the_store_cap() {
    run(async {
        let t = setup_relay(RelayGo::Auto);
        let reply = format!("verdict:{}contest", " ".repeat(33_000));
        t.answers(Box::leak(reply.into_boxed_str()));
        let id = t.start("login", &[]).await.expect("start");
        t.write_plan(&id, "READY", "Login works.");
        t.sweep().await;
        t.sweep().await;
        t.sweep().await;
        let relay = t.relay(&id);
        assert_ne!(relay.phase, RelayPhase::Implementing);
        assert_eq!(relay.contests, 0);
        assert!(
            t.env.log().iter().any(|line| line
                .contains("the plan adversary failed (1 of 3): it contested with no findings")),
            "{:?}",
            t.env.log()
        );
    });
}

#[test]
fn keeps_findings_past_the_store_cap_whole_in_the_file() {
    run(async {
        let t = setup_relay(RelayGo::Auto);
        let tail = "13. Blocking: the last finding.";
        let findings = format!("{}\n\n{tail}\n\nverdict: contest", "a gap. ".repeat(5_000));
        let findings: &'static str = Box::leak(findings.into_boxed_str());
        t.answers(findings);
        let id = t.start("login", &[]).await.expect("start");
        t.write_plan(&id, "READY", "Login works.");
        t.sweep().await;
        t.sweep().await;
        t.sweep().await;
        t.write_plan(&id, "READY", "Login works, amended.");
        t.sweep().await;
        t.sweep().await;
        assert_eq!(t.relay(&id).phase, RelayPhase::Implementing);
        let file = format!("{}.relay-findings.md", t.env.thread(&id).dir);
        let whole = std::fs::read_to_string(&file).expect("findings file");
        assert!(whole.ends_with(tail), "{}", &whole[whole.len() - 100..]);
        assert!(!whole.contains("verdict: contest"));
    });
}

#[test]
fn sizes_the_findings_to_the_room_the_wake_leaves() {
    run(async {
        let t = setup_project(&["claude-adv", "glm", "sol", "grok"], |spec| {
            spec.instructions = "Be careful. ".repeat(20_500);
            spec.relay = Some(ProjectRelay {
                plan_profile: "fable".into(),
                implement_profile: "sonnet".into(),
                go: RelayGo::Auto,
            });
        });
        let tail = "13. Blocking: the last finding.";
        let findings = format!("{}\n\n{tail}\n\nverdict: contest", "a gap. ".repeat(850));
        let findings: &'static str = Box::leak(findings.into_boxed_str());
        t.answers(findings);
        let id = t.start("login", &[]).await.expect("start");
        t.write_plan(&id, "READY", "Login works.");
        t.sweep().await;
        t.sweep().await;
        t.sweep().await;
        t.write_plan(&id, "READY", "Login works, amended.");
        t.sweep().await;
        let before = t.env.panes.prompts.borrow().len();
        t.sweep().await;
        assert_eq!(t.relay(&id).phase, RelayPhase::Implementing);
        let prompts = t.env.panes.prompts.borrow();
        let step = prompts[before..]
            .iter()
            .map(|prompt| prompt.text.as_str())
            .find(|text| text.contains("Relay: implement"))
            .expect("implement step");
        let file = format!("{}.relay-findings.md", t.env.thread(&id).dir);
        assert!(!step.contains(tail));
        assert!(step.contains(&format!("The whole findings are in `{file}`.")));
        assert!(step.len() <= 256 * 1024, "{}", step.len());
        let whole = std::fs::read_to_string(&file).expect("findings file");
        assert!(whole.ends_with(tail));
    });
}

#[test]
fn shows_the_relay_in_the_thread_view() {
    run(async {
        let t = setup();
        let id = t.asking().await;
        let view =
            fleet::daemon::asks::thread_view(&t.env.storage, &t.env.thread(&id)).expect("view");
        let question = t.question(&id).id;
        assert_eq!(
            view["relay"],
            json!({
                "phase": "asking",
                "adversary": "glm",
                "runs": 1,
                "runCap": 6,
                "contests": 0,
                "contestCap": 2,
                "question": question,
            })
        );
        let plain = t
            .start("plain", &[("profile", json!("fable"))])
            .await
            .expect("start");
        let view =
            fleet::daemon::asks::thread_view(&t.env.storage, &t.env.thread(&plain)).expect("view");
        assert!(view.get("relay").is_none(), "{view}");
    });
}
