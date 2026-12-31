mod common;
#[path = "common/threads.rs"]
mod support;

use common::support::run;
use fleet::config::schema::{FleetSpec, HarnessKind, ProjectSpec};
use fleet::daemon::asks::{AsksOptions, create_asks};
use fleet::daemon::exchange::INTERLOCUTOR;
use fleet::daemon::panes::{MAX_PANE_PROMPT_BYTES, PanePromptResult, PaneStartResult, PaneStatus};
use fleet::daemon::socket::CallError;
use fleet::daemon::tasks::{Done, spawn_eager};
use fleet::daemon::threads::{HANDOVER_PARAMS, HandoverReply, ThreadHandoverResult, note_path};
use fleet::peer::caller::Caller;
use fleet::runtime::AgentStatus;
use fleet::storage::db::{
    ANOTHER_HANDOVER, DEFERRED_HANDOVER_TTL_MS, DeferredHandoverState, Handover,
    NewDeferredHandover, NewQuestion, NewWake, PaneFields, QuestionAnswer, QuestionFrom,
    SessionOutcome, ThreadFields, ThreadState, WakeRuleName,
};
use fleet::time::{iso_string, now_ms, skew_clock};
use serde_json::{Value, json};
use std::rc::Rc;
use std::time::Duration;
use support::{
    Env, IDLE, PI_EDITOR, WORKING, as_session, owner, params, project_with, setup, setup_with,
};

fn claude_project() -> ProjectSpec {
    project_with(|spec: &mut ProjectSpec| {
        spec.thread_harness.kind = HarnessKind::Claude;
        spec.thread_harness.args = Some(vec!["--project-arg".into()]);
    })
}

fn other_project() -> ProjectSpec {
    project_with(|spec: &mut ProjectSpec| spec.slug = "p2".into())
}

async fn coordinated(env: &Env, worker: &[(&str, Value)]) -> (String, String) {
    let lead = env
        .threads
        .start(&owner(), Some(&params(&[("slug", json!("lead"))])))
        .await
        .expect("coordinator");
    let mut extra = vec![("slug", json!("part"))];
    extra.extend(worker.iter().cloned());
    let part = env
        .threads
        .start(&as_session("s1"), Some(&params(&extra)))
        .await
        .expect("worker");
    (lead.thread, part.thread)
}

async fn hand_reply(env: &Env, caller: &Caller, value: Value) -> Result<HandoverReply, String> {
    env.threads
        .handover(caller, Some(&value))
        .await
        .map_err(|error| error.message().to_string())
}

async fn hand(env: &Env, caller: &Caller, value: Value) -> Result<ThreadHandoverResult, String> {
    match hand_reply(env, caller, value).await? {
        HandoverReply::Done(done) => Ok(done),
        deferred => Err(format!("deferred: {}", deferred.to_value())),
    }
}

fn kinds(env: &Env) -> Vec<String> {
    env.panes
        .starts
        .borrow()
        .iter()
        .map(|start| start.kind.clone())
        .collect()
}

fn typed_to(env: &Env, session: &str) -> Vec<String> {
    env.panes
        .prompts
        .borrow()
        .iter()
        .filter(|prompt| prompt.id == session)
        .map(|prompt| prompt.text.clone())
        .collect()
}

fn ends(env: &Env) -> Vec<String> {
    env.panes.ends.borrow().clone()
}

fn handover_to_pi() -> Handover {
    Handover {
        harness: Some(HarnessKind::Pi),
        profile: None,
        model: None,
        effort: None,
        step: Some("Implement.".into()),
        from: Some("s2".into()),
        key: "k1".into(),
        event: "handed over to pi".into(),
        primary: None,
    }
}

#[test]
fn starts_a_worker_with_another_harness_than_its_projects() {
    run(async {
        let env = setup(vec![claude_project()]);
        let (_, part) = coordinated(
            &env,
            &[
                ("harness", json!("pi")),
                ("model", json!("zai/glm-5.3")),
                ("effort", json!("high")),
            ],
        )
        .await;
        assert_eq!(env.thread(&part).harness, Some(HarnessKind::Pi));
        assert_eq!(kinds(&env), vec!["claude", "pi"]);
        let profile = env.panes.harnesses.borrow()[1].clone();
        assert_eq!(profile.model.as_deref(), Some("zai/glm-5.3"));
        assert_eq!(
            profile.args,
            Some(vec!["--thinking".to_string(), "high".to_string()])
        );
    });
}

#[test]
fn refuses_an_unknown_harness_and_one_without_a_binary() {
    run(async {
        let env = setup_with(vec![claude_project()], |deps| {
            deps.harnesses = vec![HarnessKind::Claude];
        });
        for (harness, expected) in [
            ("vim", "harness must be one of claude, pi, codex"),
            ("pi", "harness pi needs [binaries] pi in fleet.toml"),
        ] {
            let result = env
                .threads
                .start(&owner(), Some(&params(&[("harness", json!(harness))])))
                .await;
            assert_eq!(
                result
                    .map(|_| ())
                    .map_err(|error| error.message().to_string()),
                Err(expected.to_string())
            );
        }
        assert_eq!(env.storage.live_threads(None, 10).expect("live").total, 0);
    });
}

#[test]
fn lets_a_coordinator_start_a_worker_in_another_project() {
    run(async {
        let env = setup(vec![claude_project(), other_project()]);
        let (lead, part) = coordinated(&env, &[("project", json!("p2"))]).await;
        let worker = env.thread(&part);
        assert_eq!(worker.project, "p2");
        assert_eq!(worker.parent.as_deref(), Some(lead.as_str()));
        let refused = env
            .threads
            .start(&as_session("s2"), Some(&params(&[("slug", json!("more"))])))
            .await
            .map(|_| ())
            .map_err(|error| error.message().to_string());
        assert_eq!(
            refused,
            Err(format!(
                "thread start refused: thread {part} was started by thread {lead} and starts no thread"
            ))
        );
    });
}

/// A keyless fix's discussion drafts its ticket on Claude, where Linear is denied: it
/// starts no thread and is handed to no other harness.
#[test]
fn a_fix_discussion_starts_no_thread_and_stays_on_claude() {
    run(async {
        let env = setup(vec![claude_project()]);
        let fix = env
            .threads
            .start(
                &owner(),
                Some(&params(&[
                    ("slug", json!("ticket-fix-1734567890123456")),
                    ("discussion", json!(true)),
                ])),
            )
            .await
            .expect("fix discussion")
            .thread;
        let refused = env
            .threads
            .start(&as_session("s1"), Some(&params(&[("slug", json!("part"))])))
            .await
            .map(|_| ())
            .map_err(|error| error.message().to_string());
        assert_eq!(
            refused,
            Err(format!(
                "thread start refused: thread {fix} drafts a ticket and starts no thread"
            ))
        );
        env.panes.set_screen("s1", "❯");
        let handed = hand(
            &env,
            &owner(),
            json!({"id": fix, "step": "Draft the ticket.", "harness": "pi"}),
        )
        .await
        .map(|_| ());
        assert_eq!(
            handed,
            Err(format!(
                "thread {fix} drafts a ticket and runs only on Claude"
            ))
        );
        assert_eq!(env.panes.starts.borrow().len(), 1);
    });
}

#[test]
fn hands_a_worker_over_to_pi_in_the_same_folder_with_the_whole_step() {
    run(async {
        let env = setup(vec![claude_project()]);
        let (_, part) = coordinated(&env, &[]).await;
        env.panes.set_screen("s2", "❯");
        let step = format!("Implement the plan.\n{}", "x".repeat(3000));
        let done = hand(
            &env,
            &as_session("s1"),
            json!({"id": part, "step": step, "harness": "pi", "model": "zai/glm-5.3", "effort": "max"}),
        )
        .await
        .expect("handover");
        assert_eq!(done.harness, HarnessKind::Pi);
        assert_eq!(done.session.as_deref(), Some("s3"));
        assert_eq!(ends(&env), vec!["s2"]);
        let starts = env.panes.starts.borrow().clone();
        assert_eq!(starts[2].kind, "pi");
        assert_eq!(starts[2].cwd, starts[1].cwd);
        let typed = typed_to(&env, "s3");
        assert_eq!(typed.len(), 1);
        assert!(typed[0].contains(&step), "{}", typed[0]);
        assert!(typed[0].contains("handed over to pi"), "{}", typed[0]);
        assert!(typed[0].contains("Your handoff note"), "{}", typed[0]);
        let thread = env.thread(&part);
        assert_eq!(thread.harness, Some(HarnessKind::Pi));
        assert_eq!(thread.model.as_deref(), Some("zai/glm-5.3"));
        assert_eq!(thread.effort.as_deref(), Some("max"));
        assert_eq!(thread.step.as_deref(), Some(step.as_str()));
        assert_eq!(thread.handover_from, None);
        assert_eq!(thread.state, ThreadState::Working);
    });
}

#[test]
fn keeps_the_model_and_effort_of_a_worker_handed_over_without_a_harness_or_profile() {
    run(async {
        let env = setup(vec![claude_project()]);
        let (_, part) = coordinated(
            &env,
            &[
                ("model", json!("claude-sonnet-5-5")),
                ("effort", json!("medium")),
            ],
        )
        .await;
        env.panes.set_screen("s2", "❯");
        hand(
            &env,
            &as_session("s1"),
            json!({"id": part, "step": "Next step."}),
        )
        .await
        .expect("handover");
        let thread = env.thread(&part);
        assert_eq!(thread.model.as_deref(), Some("claude-sonnet-5-5"));
        assert_eq!(thread.effort.as_deref(), Some("medium"));
        let launched = env
            .panes
            .harnesses
            .borrow()
            .last()
            .cloned()
            .expect("launch");
        assert_eq!(launched.model.as_deref(), Some("claude-sonnet-5-5"));
        assert!(
            launched
                .args
                .unwrap_or_default()
                .windows(2)
                .any(|pair| pair == ["--effort", "medium"])
        );
        env.panes.set_screen("s3", "❯");
        hand(
            &env,
            &as_session("s1"),
            json!({"id": part, "step": "Again.", "effort": "high"}),
        )
        .await
        .expect("second handover");
        let thread = env.thread(&part);
        assert_eq!(thread.model.as_deref(), Some("claude-sonnet-5-5"));
        assert_eq!(thread.effort.as_deref(), Some("high"));
    });
}

#[test]
fn drops_the_model_and_effort_of_a_worker_handed_over_to_another_harness() {
    run(async {
        let env = setup(vec![claude_project()]);
        let (_, part) = coordinated(
            &env,
            &[
                ("model", json!("claude-sonnet-5-5")),
                ("effort", json!("medium")),
            ],
        )
        .await;
        env.panes.set_screen("s2", "❯");
        hand(
            &env,
            &as_session("s1"),
            json!({"id": part, "step": "Implement.", "harness": "pi"}),
        )
        .await
        .expect("handover");
        let thread = env.thread(&part);
        assert_eq!((thread.model, thread.effort), (None, None));
    });
}

#[test]
fn returns_no_session_when_the_next_pane_does_not_start() {
    run(async {
        let env = setup(vec![claude_project()]);
        let (_, part) = coordinated(&env, &[]).await;
        env.panes.set_screen("s2", "❯");
        *env.panes.start_hook.borrow_mut() = Some(Rc::new(|_| {
            Some(PaneStartResult::Failed {
                error: "herdr refused".into(),
            })
        }));
        let done = hand(
            &env,
            &as_session("s1"),
            json!({"id": part, "step": "Implement.", "harness": "pi"}),
        )
        .await
        .expect("handover");
        assert_eq!(done.session, None);
        assert_eq!(ends(&env), vec!["s2"]);
    });
}

#[test]
fn restarts_a_failed_worker_with_the_harness_and_model_of_the_handover() {
    run(async {
        let env = setup(vec![claude_project()]);
        let (_, part) = coordinated(&env, &[]).await;
        env.panes.set_screen("s2", "❯");
        env.storage
            .set_thread_state(
                &part,
                ThreadState::Failed,
                &ThreadFields {
                    session_id: None,
                    error: Some("cannot start its session after 3 attempts: x".into()),
                },
            )
            .expect("fail");
        let done = hand(
            &env,
            &as_session("s1"),
            json!({"id": part, "step": "Implement.", "harness": "pi", "model": "zai/glm-5.3"}),
        )
        .await
        .expect("handover");
        assert_eq!(done.session.as_deref(), Some("s3"));
        let thread = env.thread(&part);
        assert_eq!(
            (thread.state, thread.error, thread.model.as_deref()),
            (ThreadState::Working, None, Some("zai/glm-5.3"))
        );
    });
}

#[test]
fn refuses_to_restart_a_thread_that_failed_before_its_folder_was_ready() {
    run(async {
        let env = setup(vec![claude_project()]);
        let (_, part) = coordinated(&env, &[]).await;
        env.storage
            .set_thread_state(
                &part,
                ThreadState::Failed,
                &ThreadFields {
                    session_id: None,
                    error: Some("x".into()),
                },
            )
            .expect("fail");
        rusqlite::Connection::open(format!("{}/fleet.sqlite", env.dir))
            .expect("open")
            .execute(
                "UPDATE threads SET prepared_at = NULL WHERE id = ?",
                [&part],
            )
            .expect("unprepare");
        let error = hand(
            &env,
            &as_session("s1"),
            json!({"id": part, "step": "Implement.", "harness": "pi", "model": "zai/glm-5.3"}),
        )
        .await
        .expect_err("refused");
        assert_eq!(
            error.to_string(),
            format!("thread {part} failed before its folder was ready")
        );
        assert_eq!(env.thread(&part).state, ThreadState::Failed);
    });
}

#[test]
fn refuses_a_pi_model_without_its_provider() {
    run(async {
        let env = setup(vec![claude_project()]);
        let (_, part) = coordinated(&env, &[]).await;
        env.panes.set_screen("s2", "❯");
        let error = hand(
            &env,
            &as_session("s1"),
            json!({"id": part, "step": "Implement.", "harness": "pi", "model": "glm-5.3"}),
        )
        .await
        .expect_err("refused");
        assert_eq!(
            error.to_string(),
            "a pi model must name its provider: <provider>/glm-5.3"
        );
        assert_eq!(env.thread(&part).session_id.as_deref(), Some("s2"));
        hand(
            &env,
            &as_session("s1"),
            json!({"id": part, "step": "Implement.", "harness": "pi", "model": "zai/glm-5.3"}),
        )
        .await
        .expect("handover");
        env.panes.set_screen("s3", "❯");
        let inherited = hand(
            &env,
            &as_session("s1"),
            json!({"id": part, "step": "Review.", "model": "glm-5.3"}),
        )
        .await
        .expect_err("refused");
        assert_eq!(
            inherited.to_string(),
            "a pi model must name its provider: <provider>/glm-5.3"
        );
        assert_eq!(env.thread(&part).session_id.as_deref(), Some("s3"));
    });
}

#[test]
fn refuses_a_handover_paused_while_it_reads_the_pane() {
    run(async {
        let env = setup(vec![claude_project()]);
        let (_, part) = coordinated(&env, &[]).await;
        env.panes.set_screen("s2", "❯");
        *env.panes.state_hook.borrow_mut() = Some(Rc::new({
            let storage = Rc::clone(&env.storage);
            move |_id| {
                storage.set_paused(true).expect("pause");
                Box::pin(async { Some(Ok(IDLE)) })
            }
        }));
        let refused = hand(
            &env,
            &as_session("s1"),
            json!({"id": part, "step": "Implement.", "harness": "pi"}),
        )
        .await;
        assert_eq!(refused.err().as_deref(), Some("the fleet is paused"));
        assert_eq!(ends(&env), Vec::<String>::new());
        assert_eq!(env.thread(&part).step, None);
    });
}

#[test]
fn refuses_to_record_a_handover_paused_while_it_reads_a_busy_pane() {
    run(async {
        let env = setup(vec![claude_project()]);
        let (_, part) = coordinated(&env, &[]).await;
        env.panes.set_state("s2", WORKING);
        *env.panes.state_hook.borrow_mut() = Some(Rc::new({
            let storage = Rc::clone(&env.storage);
            move |_id| {
                storage.set_paused(true).expect("pause");
                Box::pin(async { None })
            }
        }));
        let refused = hand_reply(
            &env,
            &as_session("s1"),
            json!({"id": part, "step": "Next.", "harness": "pi"}),
        )
        .await;
        assert_eq!(refused.err().as_deref(), Some("the fleet is paused"));
        assert_eq!(env.storage.waiting_handover(&part).unwrap(), None);
    });
}

#[test]
fn keeps_the_harness_of_a_waiting_handover_when_the_project_default_changes() {
    run(async {
        let env = setup(vec![claude_project()]);
        let (_, part) = coordinated(&env, &[]).await;
        env.panes.set_state("s2", WORKING);
        let reply = hand_reply(
            &env,
            &as_session("s1"),
            json!({"id": part, "step": "Next."}),
        )
        .await
        .expect("deferred")
        .to_value();
        let id = reply["deferred"].as_str().expect("an id").to_string();
        let row = env.storage.waiting_handover(&part).unwrap().expect("a row");
        assert_eq!(row.harness, Some(HarnessKind::Claude));
        let pi_default = project_with(|spec: &mut ProjectSpec| {
            spec.thread_harness.kind = HarnessKind::Pi;
        });
        let env = support::reopened(env, vec![pi_default]);
        env.panes.next.set(2);
        free(&env);
        env.threads.sweep().await.expect("sweep");
        assert_eq!(row_state(&env, &id), DeferredHandoverState::Applied);
        assert_eq!(env.thread(&part).harness, Some(HarnessKind::Claude));
        assert_eq!(kinds(&env), vec!["claude"]);
    });
}

#[test]
fn counts_the_pending_wakes_in_the_bound_of_a_handover() {
    run(async {
        for pending in [0, 4] {
            let env = setup(vec![project_with(|spec: &mut ProjectSpec| {
                spec.thread_harness.kind = HarnessKind::Claude;
                spec.instructions = "z".repeat(MAX_PANE_PROMPT_BYTES - 14 * 1024);
            })]);
            let (_, part) = coordinated(&env, &[]).await;
            env.panes.set_screen("s2", "❯");
            let wakes: Vec<NewWake> = (0..pending)
                .map(|n| NewWake {
                    head: None,
                    key: format!("k{n}"),
                    rule: WakeRuleName::Resumed,
                    event: "r".repeat(8000),
                    cause: None,
                    question_id: None,
                    session_id: None,
                })
                .collect();
            env.storage.record_wakes(&part, &wakes).expect("wakes");
            let result = hand(&env, &as_session("s1"), json!({"id": part, "step": "Go."})).await;
            if pending == 0 {
                assert!(result.is_ok(), "{result:?}");
            } else {
                assert!(
                    result
                        .as_ref()
                        .is_err_and(|error| error.contains("the wake with this step would be")),
                    "{result:?}"
                );
                assert_eq!(ends(&env), Vec::<String>::new());
            }
        }
    });
}

#[test]
fn chains_claude_pi_and_claude_and_a_later_wake_keeps_the_last_step() {
    run(async {
        let env = setup(vec![claude_project()]);
        let (_, part) = coordinated(&env, &[]).await;
        env.panes.set_screen("s2", "❯");
        hand(
            &env,
            &as_session("s1"),
            json!({"id": part, "step": "Implement it.", "harness": "pi"}),
        )
        .await
        .expect("to pi");
        hand(
            &env,
            &as_session("s1"),
            json!({"id": part, "step": "Review the PR.", "harness": "claude"}),
        )
        .await
        .expect("to claude");
        assert_eq!(kinds(&env), vec!["claude", "claude", "pi", "claude"]);
        assert_eq!(env.thread(&part).harness, None);
        let profile = env.panes.harnesses.borrow()[3].clone();
        assert!(
            profile
                .args
                .unwrap_or_default()
                .contains(&"--project-arg".to_string())
        );
        env.end_session("s4", SessionOutcome::Gone);
        env.storage
            .set_thread_state(&part, ThreadState::Sleeping, &ThreadFields::default())
            .expect("sleep");
        env.storage
            .record_wakes(
                &part,
                &[NewWake {
                    head: None,
                    key: "k".into(),
                    rule: WakeRuleName::Resumed,
                    event: "resumed".into(),
                    cause: None,
                    question_id: None,
                    session_id: None,
                }],
            )
            .expect("wake");
        let restarted = (env.restart)(&|_| {});
        restarted.sweep().await.expect("sweep");
        assert_eq!(kinds(&env).last().map(String::as_str), Some("claude"));
        let typed = typed_to(&env, "s5");
        assert_eq!(typed.len(), 1);
        assert!(typed[0].contains("Review the PR."), "{}", typed[0]);
        assert!(!typed[0].contains("Implement it."), "{}", typed[0]);
    });
}

#[test]
fn refuses_handovers_that_are_not_safe_and_changes_nothing() {
    run(async {
        let env = setup(vec![claude_project()]);
        let (lead, part) = coordinated(&env, &[]).await;
        let other = env
            .threads
            .start(&owner(), Some(&params(&[("slug", json!("other"))])))
            .await
            .expect("other coordinator");
        let step = |id: &str| json!({"id": id, "step": "Next.", "harness": "pi"});
        assert_eq!(
            hand(&env, &as_session("s2"), step(&part)).await.err(),
            Some(format!(
                "thread handover refused: only the owner, {INTERLOCUTOR}, a specialist or a coordinator thread hands a thread over"
            ))
        );
        assert_eq!(
            hand(&env, &as_session("s1"), step(&lead)).await.err(),
            Some(format!(
                "thread handover refused: thread {lead} does not hand itself over"
            ))
        );
        let elsewhere = as_session(other.session.as_deref().expect("its session"));
        assert_eq!(
            hand(&env, &elsewhere, step(&part)).await.err(),
            Some(format!(
                "thread handover refused: thread {} coordinates only its own workers",
                other.thread
            ))
        );
        let huge = project_with(|spec: &mut ProjectSpec| {
            spec.thread_harness.kind = HarnessKind::Claude;
            spec.instructions = "z".repeat(140 * 1024);
        });
        let roomy = (env.restart)(&|deps| deps.fleet.projects = vec![huge.clone()].into());
        let oversize = roomy
            .handover(
                &as_session("s1"),
                Some(&json!({"id": part, "step": "y".repeat(128 * 1024)})),
            )
            .await
            .map_err(|error| error.message().to_string());
        assert!(
            oversize
                .as_ref()
                .is_err_and(|error| error.contains("bytes")),
            "{oversize:?}"
        );
        assert_eq!(ends(&env), Vec::<String>::new());
        assert_eq!(env.thread(&part).step, None);
        env.panes.set_state("s2", IDLE);
        env.panes.set_screen("s2", "❯");
        hand(
            &env,
            &as_session("s1"),
            json!({"id": part, "step": "Next."}),
        )
        .await
        .expect("next");
        env.storage
            .set_thread_state(&part, ThreadState::Resolved, &ThreadFields::default())
            .expect("resolve");
        assert_eq!(
            hand(&env, &owner(), step(&part)).await.err(),
            Some(format!("thread {part} is resolved"))
        );
        let thread = env.thread(&part);
        assert_eq!(thread.step.as_deref(), Some("Next."));
        assert_eq!(thread.harness, None);
    });
}

async fn deferred_reply(env: &Env, part: &str, reason: &str) -> String {
    let reply = hand_reply(
        env,
        &as_session("s1"),
        json!({"id": part, "step": "Next.", "harness": "pi", "model": "zai/glm-5.3"}),
    )
    .await
    .expect("deferred")
    .to_value();
    let id = reply["deferred"].as_str().expect("an id").to_string();
    assert_eq!(reply, json!({"deferred": id, "waitsOn": reason}));
    let row = env.storage.waiting_handover(part).unwrap().expect("a row");
    assert_eq!(row.id, id);
    assert_eq!(row.state, DeferredHandoverState::Waiting);
    assert_eq!(row.waits_on, reason);
    assert_eq!(row.step, "Next.");
    assert_eq!(row.harness, Some(HarnessKind::Pi));
    assert_eq!(row.model.as_deref(), Some("zai/glm-5.3"));
    assert_eq!(
        (row.author_kind.as_str(), row.author_name.as_deref()),
        (
            "coordinator",
            env.storage.thread(part).unwrap().unwrap().parent.as_deref()
        )
    );
    assert_eq!(ends(env), Vec::<String>::new());
    assert_eq!(env.thread(part).step, None);
    id
}

#[test]
fn defers_a_handover_while_the_pane_is_not_restful() {
    run(async {
        let env = setup(vec![claude_project()]);
        let (_, part) = coordinated(&env, &[]).await;
        env.panes.set_state("s2", WORKING);
        deferred_reply(&env, &part, "pane-busy").await;
    });
}

#[test]
fn defers_a_handover_while_the_input_box_is_not_empty() {
    run(async {
        let env = setup(vec![claude_project()]);
        let (_, part) = coordinated(&env, &[]).await;
        env.panes.set_state("s2", IDLE);
        env.panes.set_screen("s2", "❯ half a sentence");
        deferred_reply(&env, &part, "input").await;
    });
}

#[test]
fn defers_a_handover_while_background_work_runs() {
    run(async {
        let env = setup(vec![claude_project()]);
        let (_, part) = coordinated(&env, &[]).await;
        env.panes.set_state("s2", IDLE);
        env.panes.set_screen(
            "s2",
            "✻ Worked for 36s · done 3:36 PM · 1 shell still running\n────\n❯\n────",
        );
        deferred_reply(&env, &part, "background").await;
    });
}

fn ask_question(env: &Env, part: &str) -> String {
    env.storage
        .record_question(&NewQuestion {
            id: "q1".into(),
            from: QuestionFrom::Thread(part.to_string()),
            project: Some("p1".into()),
            chain: part.to_string(),
            digest: "d".into(),
            session_id: Some("s2".into()),
            text: "Which way?".into(),
            options: Vec::new(),
            created_at: "2026-10-26T00:00:00.000Z".into(),
        })
        .expect("question")
        .0
        .id
}

#[test]
fn defers_a_handover_while_a_question_is_open() {
    run(async {
        let env = setup(vec![claude_project()]);
        let (_, part) = coordinated(&env, &[]).await;
        env.panes.set_state("s2", IDLE);
        env.panes.set_screen("s2", "❯");
        ask_question(&env, &part);
        deferred_reply(&env, &part, "question").await;
    });
}

#[test]
fn defers_a_handover_while_an_answer_is_not_typed() {
    run(async {
        let env = setup(vec![claude_project()]);
        let (_, part) = coordinated(&env, &[]).await;
        env.panes.set_state("s2", IDLE);
        env.panes.set_screen("s2", "❯");
        let question = ask_question(&env, &part);
        env.storage
            .answer_question(
                &question,
                &QuestionAnswer {
                    key: None,
                    text: Some("Left.".into()),
                    at: "2026-10-26T00:00:01.000Z".into(),
                },
            )
            .expect("answer");
        deferred_reply(&env, &part, "answer").await;
    });
}

#[test]
fn defers_a_handover_while_the_thread_is_in_flight() {
    run(async {
        let env = setup(vec![claude_project()]);
        let (_, part) = coordinated(&env, &[]).await;
        env.panes.set_state("s2", IDLE);
        env.panes.set_screen("s2", "❯");
        let gate = Done::new();
        *env.panes.end_gate.borrow_mut() = Some(gate.clone());
        let threads = Rc::clone(&env.threads);
        let first = {
            let part = part.clone();
            spawn_eager(async move {
                let _ = threads
                    .handover(
                        &as_session("s1"),
                        Some(&json!({"id": part, "step": "First."})),
                    )
                    .await;
            })
        };
        tokio::time::timeout(Duration::from_secs(5), async {
            while ends(&env).is_empty() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("the first step reaches its pane");
        let reply = hand_reply(
            &env,
            &as_session("s1"),
            json!({"id": part, "step": "Next."}),
        )
        .await
        .map(|reply| reply.to_value());
        gate.finish();
        first.wait().await;
        let waiting = env.storage.waiting_handover(&part).unwrap().expect("a row");
        assert_eq!(
            reply,
            Ok(json!({"deferred": waiting.id, "waitsOn": "in-flight"}))
        );
        assert_eq!(waiting.step, "Next.");
    });
}

#[test]
fn refuses_a_second_handover_of_a_thread_that_has_one_waiting_to_those_who_may_hand_it_over() {
    run(async {
        let env = setup(vec![claude_project()]);
        let (lead, part) = coordinated(&env, &[]).await;
        env.panes.set_state("s2", WORKING);
        let id = deferred_reply(&env, &part, "pane-busy").await;
        let again = json!({"id": part, "step": "Again."});
        for caller in [as_session("s1"), owner()] {
            assert_eq!(
                hand(&env, &caller, again.clone()).await.err(),
                Some(format!(
                    "thread {part} already has a handover waiting ({id})"
                ))
            );
        }
        assert_eq!(
            hand(&env, &as_session("s2"), again.clone()).await.err(),
            Some(format!(
                "thread handover refused: only the owner, {INTERLOCUTOR}, a specialist or a coordinator thread hands a thread over"
            ))
        );
        assert_eq!(
            hand(
                &env,
                &as_session("s1"),
                json!({"id": lead, "step": "Again."})
            )
            .await
            .err(),
            Some(format!(
                "thread handover refused: thread {lead} does not hand itself over"
            ))
        );
        assert_eq!(env.storage.waiting_handover(&part).unwrap().unwrap().id, id);
    });
}

async fn hand_while_busy(
    wait_ms: u64,
    release_ms: u64,
    first_resolves: bool,
    unknown_key: bool,
) -> (Env, String, Result<HandoverReply, String>) {
    let env = setup_with(vec![claude_project()], |deps| {
        deps.busy_wait_ms = Some(wait_ms)
    });
    let (_, part) = coordinated(&env, &[]).await;
    env.panes.set_state("s2", IDLE);
    env.panes.set_screen("s2", "❯");
    let gate = Done::new();
    *env.panes.end_gate.borrow_mut() = Some(gate.clone());
    let threads = Rc::clone(&env.threads);
    let first = {
        let part = part.clone();
        spawn_eager(async move {
            if first_resolves {
                let _ = threads.resolve(Some(&json!({ "id": part }))).await;
            } else {
                let _ = threads
                    .handover(
                        &as_session("s1"),
                        Some(&json!({"id": part, "step": "Next."})),
                    )
                    .await;
            }
        })
    };
    tokio::time::timeout(Duration::from_secs(5), async {
        while ends(&env).is_empty() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("first step reaches its pane");
    let release = gate.clone();
    tokio::task::spawn_local(async move {
        tokio::time::sleep(Duration::from_millis(release_ms)).await;
        release.finish();
    });
    let mut next = json!({"id": part, "step": "Then."});
    if unknown_key {
        next["bogus"] = json!(true);
    }
    let bound = Duration::from_millis(if unknown_key { 1_000 } else { 10_000 });
    let second = tokio::time::timeout(bound, async {
        env.threads.when_free(Some(&next), &HANDOVER_PARAMS).await;
        hand_reply(&env, &as_session("s1"), next.clone()).await
    })
    .await
    .expect("bounded wait");
    gate.finish();
    first.wait().await;
    (env, part, second)
}

#[test]
fn waits_for_a_busy_thread_and_hands_it_over_from_its_state_after_the_wait() {
    run(async {
        let (env, part, second) = hand_while_busy(5_000, 200, false, false).await;
        assert!(second.is_ok(), "{second:?}");
        assert_eq!(env.thread(&part).step.as_deref(), Some("Then."));
        let (_, part, second) = hand_while_busy(5_000, 200, true, false).await;
        assert_eq!(second.err(), Some(format!("thread {part} is resolved")));
        let (env, part, second) = hand_while_busy(100, 1_000, false, false).await;
        let waiting = env
            .storage
            .waiting_handover(&part)
            .unwrap()
            .expect("waiting");
        assert_eq!(
            second.map(|reply| reply.to_value()),
            Ok(json!({"deferred": waiting.id, "waitsOn": "in-flight"}))
        );
        assert_eq!(env.thread(&part).step.as_deref(), Some("Next."));
        let (env, part, second) = hand_while_busy(5_000, 3_000, false, true).await;
        assert_eq!(
            second.err().as_deref(),
            Some("thread-handover takes only id, step, harness, profile, model and effort")
        );
        assert_eq!(env.thread(&part).step.as_deref(), Some("Next."));
    });
}

#[test]
fn lets_the_owner_and_the_chief_of_staff_hand_any_thread_over() {
    run(async {
        let env = setup(vec![claude_project()]);
        let (lead, part) = coordinated(&env, &[]).await;
        env.panes.set_screen("s1", "❯");
        env.panes.set_screen("s2", "❯");
        hand(
            &env,
            &owner(),
            json!({"id": lead, "step": "Coordinate on Sonnet.", "model": "claude-sonnet-5-5", "effort": "medium"}),
        )
        .await
        .expect("owner");
        env.storage
            .begin_session(
                "cos",
                env.run_id,
                "claude",
                Some(&PaneFields {
                    agent_name: INTERLOCUTOR.into(),
                    cwd: "/e".into(),
                    thread: None,
                }),
                Some(INTERLOCUTOR),
                None,
                None,
            )
            .expect("exchange");
        hand(
            &env,
            &as_session("cos"),
            json!({"id": part, "step": "Implement.", "harness": "codex"}),
        )
        .await
        .expect("exchange");
        assert_eq!(
            env.thread(&lead).model.as_deref(),
            Some("claude-sonnet-5-5")
        );
        assert_eq!(env.thread(&part).harness, Some(HarnessKind::Codex));
    });
}

#[test]
fn finishes_an_interrupted_handover_on_the_next_sweep() {
    run(async {
        let env = setup(vec![claude_project()]);
        let (_, part) = coordinated(&env, &[]).await;
        let typed_before = typed_to(&env, "s2").len();
        env.storage
            .hand_over(&part, &handover_to_pi())
            .expect("hand over");
        env.panes.push_reply(Ok(PanePromptResult::RuntimeError {
            code: "agent_prompt_failed".into(),
            message: "no".into(),
        }));
        env.threads.sweep().await.expect("sweep");
        assert_eq!(ends(&env), vec!["s2"]);
        assert_eq!(typed_to(&env, "s2").len(), typed_before);
        assert_eq!(kinds(&env).last().map(String::as_str), Some("pi"));
        assert_eq!(env.thread(&part).handover_from, None);
        env.threads.sweep().await.expect("retry");
        assert_eq!(ends(&env), vec!["s2"]);
        assert_eq!(typed_to(&env, "s3").len(), 2);
    });
}

#[test]
fn ends_the_old_pane_of_an_interrupted_handover_before_typing_an_answer() {
    run(async {
        let env = setup(vec![claude_project()]);
        let (_, part) = coordinated(&env, &[]).await;
        let typed_before = typed_to(&env, "s2").len();
        env.storage
            .hand_over(&part, &handover_to_pi())
            .expect("hand over");
        let (question, _) = env
            .storage
            .record_question(&NewQuestion {
                id: "q1".into(),
                from: QuestionFrom::Thread(part.clone()),
                project: Some("p1".into()),
                chain: part.clone(),
                digest: "d".into(),
                session_id: Some("s2".into()),
                text: "Which way?".into(),
                options: Vec::new(),
                created_at: "2026-10-26T00:00:00.000Z".into(),
            })
            .expect("question");
        env.storage
            .answer_question(
                &question.id,
                &QuestionAnswer {
                    key: None,
                    text: Some("Left.".into()),
                    at: "2026-10-26T00:00:01.000Z".into(),
                },
            )
            .expect("answer");
        env.threads.sweep().await.expect("sweep");
        assert_eq!(typed_to(&env, "s2").len(), typed_before);
        assert_eq!(ends(&env), vec!["s2"]);
        let typed = typed_to(&env, "s3").join("\n");
        assert!(typed.contains("Left."), "{typed}");
    });
}

#[test]
fn clears_a_handover_whose_session_already_ended() {
    run(async {
        let env = setup(vec![claude_project()]);
        let (_, part) = coordinated(&env, &[]).await;
        env.storage
            .hand_over(&part, &handover_to_pi())
            .expect("hand over");
        env.end_session("s2", SessionOutcome::Gone);
        env.threads.sweep().await.expect("sweep");
        assert_eq!(ends(&env), Vec::<String>::new());
        assert_eq!(env.thread(&part).handover_from, None);
        assert_eq!(typed_to(&env, "s3").len(), 1);
    });
}

#[test]
fn names_a_worker_of_another_project_by_its_project_and_lists_it_in_the_coordinators_context() {
    run(async {
        let env = setup_with(vec![claude_project(), other_project()], |deps| {
            deps.sleep_after_ms = Some(0);
        });
        let (lead, part) = coordinated(&env, &[("project", json!("p2"))]).await;
        env.panes.set_screen("s1", "❯");
        env.panes.set_state("s1", IDLE);
        env.panes.set_state("s2", IDLE);
        env.threads.sweep().await.expect("sweep");
        let told = typed_to(&env, "s1");
        assert!(
            told.iter().any(|text| text.contains("- p2/part: ")),
            "{told:?}"
        );
        let asks = create_asks(AsksOptions::new(
            Rc::clone(&env.storage),
            FleetSpec {
                timezone: "Europe/Paris".into(),
                agents: Vec::new(),
                projects: vec![claude_project(), other_project()].into(),
            },
        ));
        let lead_session = env.thread(&lead).session_id.expect("session");
        let context = asks
            .context(&as_session(&lead_session), Some(&json!({})))
            .expect("context");
        let workers = context["self"]["workers"].as_array().expect("workers");
        assert_eq!(workers.len(), 1, "{workers:?}");
        assert_eq!(workers[0]["id"], json!(part));
        assert_eq!(workers[0]["project"], json!("p2"));
        assert_eq!(workers[0]["parent"], json!(lead));
    });
}

#[test]
fn relaunches_only_a_failed_thread() {
    run(async {
        let env = setup(vec![claude_project()]);
        let (_, part) = coordinated(&env, &[]).await;
        env.panes.set_screen("s2", "❯");
        assert_eq!(
            env.threads.relaunch(&part, "Fix it.").await,
            Err(format!("Thread {part} is working now."))
        );
        assert_eq!(
            env.threads.relaunch("T-none", "Fix it.").await,
            Err("This thread is gone.".to_string())
        );
        env.storage
            .set_thread_state(&part, ThreadState::Failed, &ThreadFields::default())
            .expect("fail");
        use fleet::storage::db::{AutomationRun, EventChanges, EventKind, NewEvent};
        let event = env
            .storage
            .apply_events(
                &EventChanges {
                    events: vec![NewEvent {
                        kind: EventKind::Thread,
                        subject: part.clone(),
                        body: json!({}),
                        thread: Some(part.clone()),
                    }],
                    ..Default::default()
                },
                "2026-10-01",
            )
            .unwrap()
            .remove(0);
        let held = AutomationRun {
            automation: "retry".into(),
            event: event.clone(),
            subject: part.to_lowercase(),
            action: Some("retry-thread".into()),
            outcome: "reserved".into(),
            created_at: "2026-10-01".into(),
            detail: None,
            settled_at: None,
        };
        assert!(
            env.storage
                .reserve_automation(&held, "", "", 10, 1)
                .unwrap()
        );
        env.storage.recover_automation_runs("2026-10-02").unwrap();
        let refusal = env.threads.relaunch(&part, "Fix it.").await.unwrap_err();
        assert!(refusal.contains(&event));
        let direct = env
            .threads
            .handover_now(&Caller::Owner, Some(&json!({"id":part,"step":"Fix it."})))
            .await
            .unwrap_err();
        assert!(
            matches!(direct, fleet::daemon::socket::CallError::Refused(_)),
            "{direct:?}"
        );
        assert!(direct.message().contains(&event), "{direct:?}");
        assert_eq!(env.thread(&part).state, ThreadState::Failed);
        env.storage
            .acknowledge_automation(&event, "2026-10-02")
            .unwrap();
        env.threads
            .relaunch(&part, "Fix it.")
            .await
            .expect("relaunch");
        assert_eq!(env.thread(&part).state, ThreadState::Working);
    });
}

// it: relaunches a failed orphan worker with the orphan handoff, and a worker of an open coordinator with the coordinator one
#[test]
fn relaunches_a_failed_orphan_worker_with_the_orphan_handoff_not_its_dead_coordinators() {
    run(async {
        let env = setup(vec![claude_project()]);
        let (lead, orphan) = coordinated(&env, &[]).await;
        let neighbor_lead = env
            .threads
            .start(&owner(), Some(&params(&[("slug", json!("lead2"))])))
            .await
            .expect("second coordinator");
        let neighbor_session = neighbor_lead.session.clone().expect("session");
        let neighbor = env
            .threads
            .start(
                &as_session(&neighbor_session),
                Some(&params(&[("slug", json!("part2"))])),
            )
            .await
            .expect("neighbor")
            .thread;
        env.storage
            .set_thread_state(&lead, ThreadState::Resolved, &ThreadFields::default())
            .expect("resolve");
        for id in [&orphan, &neighbor] {
            env.storage
                .set_thread_state(id, ThreadState::Failed, &ThreadFields::default())
                .expect("fail");
            let open = env
                .storage
                .thread_sessions(id)
                .expect("sessions")
                .into_iter()
                .find(|entry| entry.ended_at.is_none())
                .expect("open session")
                .id;
            env.panes.set_screen(&open, "❯");
            env.threads.relaunch(id, "Fix it.").await.expect("relaunch");
        }
        let typed = |id: &str| {
            let session = env
                .storage
                .thread_sessions(id)
                .expect("sessions")
                .into_iter()
                .find(|entry| entry.ended_at.is_none())
                .expect("open session")
                .id;
            typed_to(&env, &session).join("\n")
        };
        let orphaned = typed(&orphan);
        assert!(orphaned.contains("Your coordinator is gone"), "{orphaned}");
        assert!(!orphaned.contains("started you"), "{orphaned}");
        let neighbored = typed(&neighbor);
        assert!(
            neighbored.contains("Coordinator p1/lead2 started you"),
            "{neighbored}"
        );
        assert!(!neighbored.contains("Your coordinator is gone"));
    });
}

#[test]
fn lets_the_owner_and_the_chief_but_no_thread_start_a_thread_on_a_pr() {
    run(async {
        let env = setup(vec![claude_project()]);
        coordinated(&env, &[]).await;
        env.storage
            .begin_session(
                "cos",
                env.run_id,
                "claude",
                Some(&PaneFields {
                    agent_name: INTERLOCUTOR.into(),
                    cwd: "/e".into(),
                    thread: None,
                }),
                Some(INTERLOCUTOR),
                None,
                None,
            )
            .expect("exchange");
        let env = &env;
        let on_pr = |caller| async move {
            env.threads
                .start(
                    &caller,
                    Some(&params(&[("slug", json!("on-pr")), ("pr", json!(7))])),
                )
                .await
                .map(|_| ())
                .map_err(|error| error.message().to_string())
        };
        assert_eq!(
            on_pr(as_session("s1")).await,
            Err("thread start refused: a thread starts no thread on a PR".to_string())
        );
        let past = Err("--pr needs a repo".to_string());
        assert_eq!(on_pr(owner()).await, past);
        assert_eq!(on_pr(as_session("cos")).await, past);
    });
}

fn profiles() -> std::collections::BTreeMap<String, fleet::config::schema::HarnessProfile> {
    std::collections::BTreeMap::from([(
        "pi-glm".to_string(),
        fleet::config::schema::HarnessProfile {
            kind: HarnessKind::Pi,
            model: Some("zai/glm-5.3".into()),
            args: Some(vec![
                "--thinking".into(),
                "high".into(),
                "--profile-arg".into(),
            ]),
            context_limit: None,
        },
    )])
}

// it: starts a worker from a named profile with its kind, model and args, a given model still overriding
#[test]
fn starts_a_worker_from_a_profile_keeping_its_args() {
    run(async {
        let env = setup_with(vec![claude_project()], |deps| deps.profiles = profiles());
        let (_, part) = coordinated(
            &env,
            &[("profile", json!("pi-glm")), ("model", json!("zai/glm-6"))],
        )
        .await;
        let thread = env.thread(&part);
        assert_eq!(thread.harness, Some(HarnessKind::Pi));
        assert_eq!(thread.profile.as_deref(), Some("pi-glm"));
        assert_eq!(kinds(&env), vec!["claude", "pi"]);
        let profile = env.panes.harnesses.borrow()[1].clone();
        assert_eq!(profile.model.as_deref(), Some("zai/glm-6"));
        assert_eq!(
            profile.args,
            Some(vec![
                "--thinking".to_string(),
                "high".to_string(),
                "--profile-arg".to_string()
            ])
        );
    });
}

// it: refuses a profile with a harness, and an unknown profile
#[test]
fn refuses_a_profile_with_a_harness_and_an_unknown_profile() {
    run(async {
        let env = setup_with(vec![claude_project()], |deps| deps.profiles = profiles());
        for (extra, expected) in [
            (
                vec![("profile", json!("pi-glm")), ("harness", json!("pi"))],
                "give --profile or --harness, not both: a profile names its harness",
            ),
            (
                vec![("profile", json!("nope"))],
                "profile nope is not in fleet.toml [profiles]",
            ),
        ] {
            let result = env.threads.start(&owner(), Some(&params(&extra))).await;
            assert_eq!(
                result
                    .map(|_| ())
                    .map_err(|error| error.message().to_string()),
                Err(expected.to_string())
            );
        }
        assert_eq!(env.storage.live_threads(None, 10).expect("live").total, 0);
    });
}

// it: hands a worker over to a profile, keeps it on a handover that names neither, and clears it on --harness
#[test]
fn hands_a_worker_over_to_a_profile_and_clears_it_on_a_bare_harness() {
    run(async {
        let env = setup_with(vec![claude_project()], |deps| deps.profiles = profiles());
        let (_, part) = coordinated(&env, &[]).await;
        env.panes.set_screen("s2", "❯");
        let done = hand(
            &env,
            &as_session("s1"),
            json!({"id": part, "step": "Implement.", "profile": "pi-glm"}),
        )
        .await
        .expect("handover to the profile");
        assert_eq!(done.harness, HarnessKind::Pi);
        assert_eq!(done.profile.as_deref(), Some("pi-glm"));
        assert_eq!(done.to_value()["profile"], json!("pi-glm"));
        assert_eq!(env.thread(&part).profile.as_deref(), Some("pi-glm"));
        let profile = env.panes.harnesses.borrow()[2].clone();
        assert_eq!(profile.kind, HarnessKind::Pi);
        assert_eq!(profile.model.as_deref(), Some("zai/glm-5.3"));
        assert_eq!(
            profile
                .args
                .as_deref()
                .map(|args| args.contains(&"--profile-arg".to_string())),
            Some(true)
        );
        env.panes.set_screen("s3", PI_EDITOR);
        let kept = hand(
            &env,
            &as_session("s1"),
            json!({"id": part, "step": "Review."}),
        )
        .await
        .expect("handover keeping the profile");
        assert_eq!(kept.profile.as_deref(), Some("pi-glm"));
        assert_eq!(env.thread(&part).harness, Some(HarnessKind::Pi));
        env.panes.set_screen("s4", PI_EDITOR);
        let bare = hand(
            &env,
            &as_session("s1"),
            json!({"id": part, "step": "Fix.", "harness": "claude"}),
        )
        .await
        .expect("handover to a bare kind");
        assert_eq!(bare.profile, None);
        assert_eq!(bare.to_value()["profile"], Value::Null);
        assert_eq!(env.thread(&part).profile, None);
        let last = env.panes.harnesses.borrow().last().cloned().expect("last");
        assert_eq!(last.kind, HarnessKind::Claude);
        assert!(
            last.args
                .as_deref()
                .is_some_and(|args| args.contains(&"--project-arg".to_string())),
            "{last:?}"
        );
    });
}

// it: a handover to a profile of the project's own kind stores that kind, so the thread keeps it when the profile goes
#[test]
fn a_handover_to_a_profile_of_the_projects_kind_stores_the_kind() {
    run(async {
        let mut same = profiles();
        same.insert(
            "claude-plain".into(),
            fleet::config::schema::HarnessProfile {
                kind: HarnessKind::Claude,
                model: None,
                args: None,
                context_limit: None,
            },
        );
        let env = setup_with(vec![claude_project()], move |deps| {
            deps.profiles = same.clone()
        });
        let (_, part) = coordinated(&env, &[]).await;
        env.panes.set_screen("s2", "❯");
        hand(
            &env,
            &as_session("s1"),
            json!({"id": part, "step": "Implement.", "profile": "claude-plain"}),
        )
        .await
        .expect("handover");
        assert_eq!(env.thread(&part).harness, Some(HarnessKind::Claude));
    });
}

// it: at start, a thread's kind follows its edited profile, and a removed profile is dropped with a log
#[test]
fn reconciles_a_threads_profile_at_daemon_start() {
    run(async {
        let env = setup_with(vec![claude_project()], |deps| deps.profiles = profiles());
        let (_, part) = coordinated(
            &env,
            &[
                ("profile", json!("pi-glm")),
                ("model", json!("zai/glm-6")),
                ("effort", json!("max")),
            ],
        )
        .await;
        assert_eq!(env.thread(&part).harness, Some(HarnessKind::Pi));
        let _same = (env.restart)(&|deps: &mut fleet::daemon::threads::ThreadDeps| {
            deps.profiles = profiles();
        });
        assert_eq!(env.thread(&part).model.as_deref(), Some("zai/glm-6"));
        // Held on a mode that cannot load: the base profiles are not the
        // thread's, so nothing is reconciled.
        let _held = (env.restart)(&|deps: &mut fleet::daemon::threads::ThreadDeps| {
            deps.storage
                .set_mode_hold(Some("mode \"perso\" cannot load"));
            let mut edited = profiles();
            edited.get_mut("pi-glm").expect("profile").kind = HarnessKind::Claude;
            deps.profiles = edited;
        });
        let thread = env.thread(&part);
        assert_eq!(thread.harness, Some(HarnessKind::Pi));
        assert_eq!(
            (thread.model.as_deref(), thread.effort.as_deref()),
            (Some("zai/glm-6"), Some("max"))
        );
        let _edited = (env.restart)(&|deps: &mut fleet::daemon::threads::ThreadDeps| {
            deps.storage.set_mode_hold(None);
            let mut edited = profiles();
            edited.get_mut("pi-glm").expect("profile").kind = HarnessKind::Claude;
            edited.get_mut("pi-glm").expect("profile").model = None;
            deps.profiles = edited;
        });
        let thread = env.thread(&part);
        assert_eq!(thread.harness, Some(HarnessKind::Claude));
        assert_eq!(thread.profile.as_deref(), Some("pi-glm"));
        assert_eq!((thread.model, thread.effort), (None, None));
        let _removed = (env.restart)(&|_: &mut fleet::daemon::threads::ThreadDeps| {});
        let thread = env.thread(&part);
        assert_eq!(thread.harness, Some(HarnessKind::Claude));
        assert_eq!(thread.profile, None);
        assert!(
            env.log.borrow().iter().any(|line| line
                == &format!(
                    "thread {part}: profile pi-glm is no longer in fleet.toml; it keeps harness claude"
                )),
            "{:?}",
            env.log.borrow()
        );
    });
}

async fn waiting_handover(env: &Env, part: &str) -> String {
    env.panes.set_state("s2", WORKING);
    let id = deferred_reply(env, part, "pane-busy").await;
    free(env);
    id
}

fn free(env: &Env) {
    env.panes.set_state("s2", IDLE);
    env.panes.set_screen("s2", "❯");
    env.panes.set_state("s3", IDLE);
    env.panes.set_screen("s3", "❯");
}

fn insert_waiting(env: &Env, part: &str, kind: &str, name: Option<&str>) -> String {
    env.storage
        .defer_handover(&NewDeferredHandover {
            id: "hdirect".into(),
            thread: part.to_string(),
            step: "Next.".into(),
            harness: None,
            profile: None,
            model: None,
            effort: None,
            author_kind: kind.into(),
            author_name: name.map(str::to_string),
            waits_on: "pane-busy".into(),
        })
        .expect("defer")
        .id
}

fn row_state(env: &Env, id: &str) -> DeferredHandoverState {
    env.storage
        .deferred_handover(id)
        .unwrap()
        .expect("a row")
        .state
}

#[test]
fn applies_a_waiting_handover_at_the_first_sweep_where_the_thread_is_free_and_only_once() {
    run(async {
        let env = setup(vec![claude_project()]);
        let (_, part) = coordinated(&env, &[]).await;
        env.panes.set_state("s2", WORKING);
        let id = deferred_reply(&env, &part, "pane-busy").await;
        env.threads.sweep().await.expect("busy sweep");
        assert_eq!(row_state(&env, &id), DeferredHandoverState::Waiting);
        assert_eq!(ends(&env), Vec::<String>::new());
        free(&env);
        env.threads.sweep().await.expect("free sweep");
        assert_eq!(row_state(&env, &id), DeferredHandoverState::Applied);
        let thread = env.thread(&part);
        assert_eq!(thread.step.as_deref(), Some("Next."));
        assert_eq!(thread.harness, Some(HarnessKind::Pi));
        assert_eq!(thread.model.as_deref(), Some("zai/glm-5.3"));
        assert_eq!(thread.handover_from, None);
        assert_eq!(ends(&env), vec!["s2"]);
        assert_eq!(kinds(&env), vec!["claude", "claude", "pi"]);
        let typed = typed_to(&env, "s3");
        assert!(typed.join("\n").contains("handed over to pi"), "{typed:?}");
        env.threads.sweep().await.expect("second sweep");
        assert_eq!(ends(&env), vec!["s2"]);
        assert_eq!(kinds(&env).len(), 3);
        assert_eq!(typed_to(&env, "s3"), typed);
        assert_eq!(row_state(&env, &id), DeferredHandoverState::Applied);
    });
}

const HC_PI_EMPTY: &str = include_str!("fixtures/hc-pi-empty.txt");
const HC_PI_DRAFT: &str = include_str!("fixtures/hc-pi-draft.txt");

async fn waiting_pi_to_claude(env: &Env, part: &str) -> String {
    env.panes.set_state("s1", WORKING);
    env.panes
        .set_state("s2", PaneStatus::Agent(AgentStatus::Done));
    env.panes.set_screen("s2", HC_PI_DRAFT);
    env.panes.set_state("s3", IDLE);
    let reply = hand_reply(
        env,
        &as_session("s1"),
        json!({"id": part, "step": "Review implementation.", "harness": "claude"}),
    )
    .await
    .expect("defer while a draft is present");
    match reply {
        HandoverReply::Deferred {
            id,
            waits_on: "input",
        } => id,
        reply => panic!("expected handover waiting on input, got {reply:?}"),
    }
}

fn steer_pi(env: &Env, part: &str) -> String {
    let sent = fleet::daemon::routing::steer(
        &env.storage,
        &as_session("s1"),
        Some(&json!({"id": part, "request": "Check the regression output."})),
    )
    .expect("coordinator steer");
    env.storage
        .source_links(Some(sent["event"].as_str().expect("event")), None)
        .expect("links")[0]["ask"]
        .as_str()
        .expect("ask")
        .to_string()
}

#[test]
fn hc_pi_empty_editor_releases_a_deferred_handover_with_the_source_session_open() {
    run(async {
        let env = setup(vec![claude_project()]);
        let (_, part) = coordinated(&env, &[("harness", json!("pi"))]).await;
        std::fs::write(
            note_path(&env.thread(&part).dir),
            "Implementation complete.",
        )
        .unwrap();
        let id = waiting_pi_to_claude(&env, &part).await;
        env.threads.sweep().await.expect("draft sweep");
        assert_eq!(row_state(&env, &id), DeferredHandoverState::Waiting);
        assert_eq!(env.thread(&part).state, ThreadState::Working);
        assert!(
            env.storage
                .session("s2")
                .unwrap()
                .unwrap()
                .ended_at
                .is_none()
        );

        env.panes.set_screen("s2", HC_PI_EMPTY);
        env.threads.sweep().await.expect("empty editor sweep");
        assert_eq!(row_state(&env, &id), DeferredHandoverState::Applied);
        let target = env.thread(&part).session_id.expect("replacement session");
        assert_ne!(target, "s2");
        let session = env.storage.session(&target).unwrap().unwrap();
        assert_eq!(session.harness, "claude");
        let prompt = typed_to(&env, &target).join("\n");
        assert!(prompt.contains("Implementation complete."));
        assert!(prompt.contains("Review implementation."));

        env.threads.sweep().await.expect("second sweep");
        assert_eq!(ends(&env), ["s2"], "{:?}", env.log());
        assert_eq!(typed_to(&env, &target), [prompt]);
    });
}

#[test]
fn hc_pi_handover_waits_after_a_steer_is_typed_into_its_source() {
    run(async {
        let env = setup(vec![claude_project()]);
        let (_, part) = coordinated(&env, &[("harness", json!("pi"))]).await;
        let handover = waiting_pi_to_claude(&env, &part).await;
        let ask = steer_pi(&env, &part);
        assert!(env.storage.ask(&ask).unwrap().unwrap().typed_at.is_none());

        env.panes.set_screen("s2", HC_PI_EMPTY);
        env.threads.sweep().await.expect("steer sweep");
        assert_eq!(row_state(&env, &handover), DeferredHandoverState::Waiting);
        assert!(ends(&env).is_empty());
        assert!(env.storage.ask(&ask).unwrap().unwrap().typed_at.is_some());
        assert!(
            typed_to(&env, "s2")
                .iter()
                .any(|prompt| prompt.contains(&ask))
        );

        env.panes.set_state("s2", WORKING);
        env.threads.sweep().await.expect("steered turn");
        assert_eq!(row_state(&env, &handover), DeferredHandoverState::Waiting);

        env.panes.set_state("s2", IDLE);
        skew_clock(30_000);
        env.threads.sweep().await.expect("steered turn finished");
        assert_eq!(row_state(&env, &handover), DeferredHandoverState::Applied);
        assert_eq!(ends(&env), ["s2"]);
        assert!(
            !typed_to(&env, "s3")
                .iter()
                .any(|prompt| prompt.starts_with("fleet: ask"))
        );
    });
}

/// Steers `part` and lets Fleet type it. The agent shows no turn yet.
async fn steered(env: &Env, part: &str) {
    let ask = steer_pi(env, part);
    env.threads.steered(part);
    for _ in 0..50 {
        tokio::task::yield_now().await;
    }
    assert!(env.storage.ask(&ask).unwrap().unwrap().typed_at.is_some());
}

async fn passes(env: &Env, count: usize) {
    for _ in 0..count {
        env.threads.sweep().await.expect("pass");
    }
}

#[test]
fn a_handover_waits_30_s_after_a_steer_whatever_its_pane_shows() {
    run(async {
        let env = setup(vec![claude_project()]);
        let (_, part) = coordinated(&env, &[]).await;
        free(&env);
        steered(&env, &part).await;
        let handover = deferred_reply(&env, &part, "in-flight").await;
        for state in [WORKING, PaneStatus::Gone, IDLE] {
            env.panes.set_state("s2", state);
            passes(&env, 1).await;
            assert_eq!(row_state(&env, &handover), DeferredHandoverState::Waiting);
        }
        skew_clock(25_000);
        passes(&env, 1).await;
        assert_eq!(row_state(&env, &handover), DeferredHandoverState::Waiting);
        assert!(ends(&env).is_empty());

        skew_clock(5_000);
        passes(&env, 1).await;
        assert_eq!(row_state(&env, &handover), DeferredHandoverState::Applied);
        assert_eq!(ends(&env), ["s2"]);
    });
}

#[test]
fn an_answer_ends_the_wait_after_a_steer_even_past_its_deadline() {
    run(async {
        let env = setup(vec![claude_project()]);
        let (_, part) = coordinated(&env, &[]).await;
        free(&env);
        let ask = steer_pi(&env, &part);
        env.threads.sweep().await.expect("typed");
        let handover = deferred_reply(&env, &part, "in-flight").await;
        let at = iso_string(now_ms());
        env.storage
            .expire_asks("9999-12-31T23:59:59.999Z")
            .expect("expire");
        assert!(env.storage.answer_ask(&ask, "Done.", "s2", &at).unwrap());
        passes(&env, 1).await;
        assert_eq!(row_state(&env, &handover), DeferredHandoverState::Applied);
    });
}

#[test]
fn an_internal_handover_does_not_take_a_thread_from_an_agent_just_steered() {
    run(async {
        let env = setup(vec![claude_project()]);
        let (_, part) = coordinated(&env, &[]).await;
        free(&env);
        steered(&env, &part).await;
        let step = json!({"id": part, "step": "Recover."});
        assert_eq!(
            env.threads
                .handover_now(&owner(), Some(&step))
                .await
                .err()
                .map(|error| error.message().to_string()),
            Some(format!("thread {part} is busy; try again"))
        );
        assert!(ends(&env).is_empty());
        assert_eq!(env.thread(&part).step, None);

        skew_clock(30_000);
        env.threads
            .handover_now(&owner(), Some(&step))
            .await
            .expect("handover 30 s later");
        assert_eq!(ends(&env), ["s2"]);
    });
}

#[test]
fn a_restart_does_not_hand_over_a_thread_whose_agent_was_just_steered() {
    run(async {
        let env = setup(vec![claude_project()]);
        let (_, part) = coordinated(&env, &[]).await;
        let handover = waiting_handover(&env, &part).await;
        steered(&env, &part).await;
        let restarted = (env.restart)(&|_| {});
        restarted.sweep().await.expect("first pass");
        assert_eq!(row_state(&env, &handover), DeferredHandoverState::Waiting);
        assert!(ends(&env).is_empty());

        skew_clock(30_000);
        restarted.sweep().await.expect("30 s later");
        assert_eq!(row_state(&env, &handover), DeferredHandoverState::Applied);
    });
}

#[test]
fn a_handover_waits_for_an_agent_that_a_steer_woke_slowly() {
    run(async {
        let env = setup(vec![claude_project()]);
        let (_, part) = coordinated(&env, &[]).await;
        free(&env);
        env.threads
            .sleep_owner(Some(&json!({"id": part})))
            .await
            .expect("sleep");
        *env.panes.start_hook.borrow_mut() = Some(Rc::new(|_| {
            skew_clock(40_000);
            None
        }));
        steer_pi(&env, &part);
        env.threads.steered(&part);
        tokio::time::timeout(Duration::from_secs(5), async {
            while env.thread(&part).state != ThreadState::Working {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("the steer wakes the thread");
        tokio::time::sleep(Duration::from_millis(10)).await;
        assert_eq!(typed_to(&env, "s3").len(), 1);
        let reply = hand_reply(
            &env,
            &as_session("s1"),
            json!({"id": part, "step": "Next."}),
        )
        .await
        .expect("deferred")
        .to_value();
        assert_eq!(reply["waitsOn"], "in-flight");
        assert_eq!(ends(&env), ["s2"]);
    });
}

#[test]
fn hc_pi_steer_reaches_the_idle_source_while_a_handover_waits_on_a_question() {
    run(async {
        let env = setup(vec![claude_project()]);
        let (_, part) = coordinated(&env, &[("harness", json!("pi"))]).await;
        let handover = waiting_pi_to_claude(&env, &part).await;
        ask_question(&env, &part);
        let ask = steer_pi(&env, &part);
        env.threads.sweep().await.expect("draft sweep");
        assert!(env.storage.ask(&ask).unwrap().unwrap().typed_at.is_none());

        env.panes.set_screen("s2", HC_PI_EMPTY);
        env.threads.sweep().await.expect("empty editor sweep");
        env.threads.sweep().await.expect("handover reevaluation");
        let row = env.storage.deferred_handover(&handover).unwrap().unwrap();
        assert_eq!(row.state, DeferredHandoverState::Waiting);
        assert_eq!(row.waits_on, "question");
        assert!(env.storage.ask(&ask).unwrap().unwrap().typed_at.is_some());
        assert!(
            typed_to(&env, "s2")
                .iter()
                .any(|prompt| prompt.contains("Check the regression output."))
        );
        assert!(ends(&env).is_empty());
    });
}

#[test]
fn keeps_a_waiting_handover_through_a_transient_refusal_and_applies_it_next_sweep() {
    run(async {
        let env = setup(vec![claude_project()]);
        let (_, part) = coordinated(&env, &[]).await;
        let id = waiting_handover(&env, &part).await;
        env.panes.screen_map.borrow_mut().remove("s2");
        env.panes
            .screens
            .borrow_mut()
            .push_back(Err(CallError::Other("pane hiccup".into())));
        env.threads.sweep().await.expect("failing sweep");
        assert_eq!(row_state(&env, &id), DeferredHandoverState::Waiting);
        assert_eq!(env.thread(&part).step, None);
        assert_eq!(ends(&env), Vec::<String>::new());
        free(&env);
        env.threads.sweep().await.expect("retry sweep");
        assert_eq!(row_state(&env, &id), DeferredHandoverState::Applied);
        assert_eq!(env.thread(&part).step.as_deref(), Some("Next."));
    });
}

#[test]
fn writes_nothing_when_the_author_goes_while_the_pane_is_read() {
    run(async {
        let env = setup(vec![claude_project()]);
        let (lead, part) = coordinated(&env, &[]).await;
        let id = waiting_handover(&env, &part).await;
        *env.panes.state_hook.borrow_mut() = Some(Rc::new({
            let storage = Rc::clone(&env.storage);
            move |session| {
                if session == "s2" {
                    storage
                        .set_thread_state(&lead, ThreadState::Resolved, &ThreadFields::default())
                        .expect("end the coordinator");
                }
                Box::pin(async { None })
            }
        }));
        env.threads.sweep().await.expect("sweep");
        assert_eq!(row_state(&env, &id), DeferredHandoverState::Waiting);
        assert_eq!(env.thread(&part).step, None);
        assert_eq!(ends(&env), Vec::<String>::new());
        *env.panes.state_hook.borrow_mut() = None;
        env.threads.sweep().await.expect("next sweep");
        assert_eq!(row_state(&env, &id), DeferredHandoverState::Cancelled);
        assert_eq!(env.thread(&part).step, None);
        assert_eq!(ends(&env), Vec::<String>::new());
    });
}

#[test]
fn resumes_an_applied_handover_after_a_restart_without_applying_it_again() {
    run(async {
        let env = setup(vec![claude_project()]);
        let (_, part) = coordinated(&env, &[]).await;
        let id = waiting_handover(&env, &part).await;
        env.storage
            .apply_deferred_handover(&id, &part, &handover_to_pi())
            .expect("commit")
            .expect("applied");
        let env = support::reopened(env, vec![claude_project()]);
        env.panes.next.set(2);
        assert_eq!(row_state(&env, &id), DeferredHandoverState::Applied);
        assert!(env.thread(&part).handover_from.is_some());
        env.threads.sweep().await.expect("sweep");
        assert_eq!(ends(&env), vec!["s2"]);
        assert_eq!(kinds(&env), vec!["pi"]);
        assert_eq!(typed_to(&env, "s3").len(), 1);
        assert_eq!(env.thread(&part).handover_from, None);
        assert_eq!(env.thread(&part).step.as_deref(), Some("Implement."));
        env.threads.sweep().await.expect("second sweep");
        assert_eq!(kinds(&env), vec!["pi"]);
        assert!(env.storage.waiting_handovers().unwrap().is_empty());
    });
}

#[test]
fn refuses_a_handover_called_while_a_waiting_one_is_being_applied() {
    run(async {
        let env = setup_with(vec![claude_project()], |deps| deps.busy_wait_ms = None);
        let (_, part) = coordinated(&env, &[]).await;
        let id = waiting_handover(&env, &part).await;
        let gate = Done::new();
        let reached = Rc::new(std::cell::Cell::new(false));
        *env.panes.state_hook.borrow_mut() = Some(Rc::new({
            let gate = gate.clone();
            let reached = Rc::clone(&reached);
            move |session| {
                let gate = gate.clone();
                let reached = Rc::clone(&reached);
                Box::pin(async move {
                    if session == "s2" {
                        reached.set(true);
                        gate.wait().await;
                    }
                    None
                })
            }
        }));
        let threads = Rc::clone(&env.threads);
        let sweeping = spawn_eager(async move {
            threads.sweep().await.expect("sweep");
        });
        tokio::time::timeout(Duration::from_secs(5), async {
            while !reached.get() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("the application reads the pane");
        let second = json!({"id": part, "step": "Again."});
        tokio::time::timeout(
            Duration::from_secs(1),
            env.threads.when_free(Some(&second), &HANDOVER_PARAMS),
        )
        .await
        .expect("the socket must reach the waiting-handover refusal before the sweep commits");
        for caller in [as_session("s1"), owner()] {
            assert_eq!(
                hand(&env, &caller, json!({"id": part, "step": "Again."}))
                    .await
                    .err(),
                Some(format!(
                    "thread {part} already has a handover waiting ({id})"
                ))
            );
        }
        gate.finish();
        sweeping.wait().await;
        assert_eq!(row_state(&env, &id), DeferredHandoverState::Applied);
        assert_eq!(env.thread(&part).step.as_deref(), Some("Next."));
    });
}

#[test]
fn expires_a_waiting_handover_thirty_minutes_after_its_request_keeping_its_last_wait() {
    run(async {
        let env = setup(vec![claude_project()]);
        let (_, part) = coordinated(&env, &[]).await;
        env.panes.set_state("s2", WORKING);
        let id = deferred_reply(&env, &part, "pane-busy").await;
        skew_clock(DEFERRED_HANDOVER_TTL_MS - 60_000);
        env.threads.sweep().await.expect("before the bound");
        assert_eq!(row_state(&env, &id), DeferredHandoverState::Waiting);
        skew_clock(120_000);
        env.threads.sweep().await.expect("after the bound");
        let row = env.storage.deferred_handover(&id).unwrap().unwrap();
        assert_eq!(row.state, DeferredHandoverState::Expired);
        assert_eq!(row.waits_on, "pane-busy");
        assert_eq!(row.error, None);
        free(&env);
        env.threads.sweep().await.expect("free sweep");
        assert_eq!(row_state(&env, &id), DeferredHandoverState::Expired);
        assert_eq!(env.thread(&part).step, None);
        assert_eq!(ends(&env), Vec::<String>::new());
    });
}

#[test]
fn a_paused_fleet_applies_nothing_but_its_waiting_handovers_still_expire() {
    run(async {
        let env = setup(vec![claude_project()]);
        let (_, part) = coordinated(&env, &[]).await;
        let id = waiting_handover(&env, &part).await;
        env.storage.set_paused(true).expect("pause");
        env.threads.sweep().await.expect("paused sweep");
        assert_eq!(row_state(&env, &id), DeferredHandoverState::Waiting);
        assert_eq!(env.thread(&part).step, None);
        skew_clock(DEFERRED_HANDOVER_TTL_MS + 1_000);
        env.threads
            .sweep()
            .await
            .expect("paused sweep past the bound");
        assert_eq!(row_state(&env, &id), DeferredHandoverState::Expired);
        env.storage.set_paused(false).expect("resume");
        env.threads.sweep().await.expect("resumed sweep");
        assert_eq!(env.thread(&part).step, None);
        assert_eq!(ends(&env), Vec::<String>::new());
    });
}

#[test]
fn applies_a_waiting_handover_whose_one_shot_author_session_ended() {
    run(async {
        let env = setup(vec![claude_project()]);
        let (_, part) = coordinated(&env, &[]).await;
        let id = waiting_handover(&env, &part).await;
        env.end_session("s1", SessionOutcome::Ok);
        env.threads.sweep().await.expect("sweep");
        assert_eq!(row_state(&env, &id), DeferredHandoverState::Applied);
        assert_eq!(env.thread(&part).step.as_deref(), Some("Next."));
    });
}

#[test]
fn cancels_a_waiting_handover_whose_coordinator_is_resolved_or_failed() {
    run(async {
        for end in [ThreadState::Resolved, ThreadState::Failed] {
            let env = setup(vec![claude_project()]);
            let (lead, part) = coordinated(&env, &[]).await;
            let id = waiting_handover(&env, &part).await;
            env.storage
                .set_thread_state(&lead, end, &ThreadFields::default())
                .expect("end the coordinator");
            env.threads.sweep().await.expect("sweep");
            let row = env.storage.deferred_handover(&id).unwrap().unwrap();
            assert_eq!(row.state, DeferredHandoverState::Cancelled);
            assert_eq!(row.waits_on, "pane-busy");
            assert_eq!(row.error, Some(format!("coordinator {lead} is {end}")));
            assert_eq!(env.thread(&part).step, None);
            assert_eq!(ends(&env), Vec::<String>::new());
        }
    });
}

#[test]
fn cancels_a_waiting_handover_whose_specialist_no_longer_started_the_thread() {
    run(async {
        let env = setup(vec![claude_project()]);
        let (_, part) = coordinated(&env, &[]).await;
        free(&env);
        let id = insert_waiting(&env, &part, "specialist", Some("ghost"));
        env.threads.sweep().await.expect("sweep");
        let row = env.storage.deferred_handover(&id).unwrap().unwrap();
        assert_eq!(row.state, DeferredHandoverState::Cancelled);
        assert_eq!(
            row.error.as_deref(),
            Some("specialist ghost no longer started the thread")
        );
        assert_eq!(env.thread(&part).step, None);
    });
}

#[test]
fn keeps_the_handover_of_the_owner_and_the_chief_whatever_their_sessions() {
    run(async {
        for kind in ["owner", "chief"] {
            let env = setup(vec![claude_project()]);
            let (_, part) = coordinated(&env, &[]).await;
            free(&env);
            let id = insert_waiting(&env, &part, kind, None);
            env.threads.sweep().await.expect("sweep");
            assert_eq!(row_state(&env, &id), DeferredHandoverState::Applied);
        }
    });
}

#[test]
fn hands_a_thread_that_failed_while_it_waited_its_waiting_handover() {
    run(async {
        let env = setup(vec![claude_project()]);
        let (_, part) = coordinated(&env, &[]).await;
        let id = waiting_handover(&env, &part).await;
        env.storage
            .set_thread_state(&part, ThreadState::Failed, &ThreadFields::default())
            .expect("fail");
        env.threads.sweep().await.expect("sweep");
        assert_eq!(row_state(&env, &id), DeferredHandoverState::Applied);
        let thread = env.thread(&part);
        assert_eq!(thread.state, ThreadState::Working);
        assert_eq!(thread.step.as_deref(), Some("Next."));
    });
}

#[test]
fn a_relaunch_cancels_the_handover_waiting_for_the_thread() {
    run(async {
        let env = setup(vec![claude_project()]);
        let (_, part) = coordinated(&env, &[]).await;
        let id = waiting_handover(&env, &part).await;
        env.storage
            .set_thread_state(&part, ThreadState::Failed, &ThreadFields::default())
            .expect("fail");
        env.threads
            .relaunch(&part, "Fix it.")
            .await
            .expect("relaunch");
        let row = env.storage.deferred_handover(&id).unwrap().unwrap();
        assert_eq!(row.state, DeferredHandoverState::Cancelled);
        assert_eq!(row.error.as_deref(), Some(ANOTHER_HANDOVER));
        assert_eq!(env.thread(&part).step.as_deref(), Some("Fix it."));
        env.threads.sweep().await.expect("sweep");
        assert_eq!(env.thread(&part).step.as_deref(), Some("Fix it."));
    });
}

#[test]
fn the_watchdog_and_event_step_handover_cancels_the_waiting_one_and_never_defers() {
    run(async {
        let env = setup(vec![claude_project()]);
        let (_, part) = coordinated(&env, &[]).await;
        let id = waiting_handover(&env, &part).await;
        let done = env
            .threads
            .handover_now(&owner(), Some(&json!({"id": part, "step": "Recover."})))
            .await
            .expect("handover");
        assert_eq!(done.thread, part);
        let row = env.storage.deferred_handover(&id).unwrap().unwrap();
        assert_eq!(row.state, DeferredHandoverState::Cancelled);
        assert_eq!(row.error.as_deref(), Some(ANOTHER_HANDOVER));
        assert_eq!(env.thread(&part).step.as_deref(), Some("Recover."));
    });
}

#[test]
fn internal_handovers_refuse_a_busy_thread_as_before_and_record_nothing() {
    run(async {
        let env = setup(vec![claude_project()]);
        let (_, part) = coordinated(&env, &[]).await;
        env.panes.set_state("s2", WORKING);
        let step = json!({"id": part, "step": "Recover."});
        assert_eq!(
            env.threads
                .handover_now(&owner(), Some(&step))
                .await
                .err()
                .map(|error| error.message().to_string()),
            Some(format!(
                "thread handover refused: thread {part} is working; hand it over once it is idle"
            ))
        );
        env.storage
            .set_thread_state(&part, ThreadState::Failed, &ThreadFields::default())
            .expect("fail");
        assert_eq!(
            env.threads.relaunch(&part, "Fix it.").await,
            Err(format!(
                "thread handover refused: thread {part} is working; hand it over once it is idle"
            ))
        );
        assert!(env.storage.waiting_handovers().unwrap().is_empty());
        assert_eq!(env.thread(&part).step, None);
        let id = {
            env.storage
                .set_thread_state(&part, ThreadState::Working, &ThreadFields::default())
                .expect("working");
            env.panes.set_state("s2", WORKING);
            deferred_reply(&env, &part, "pane-busy").await
        };
        assert!(
            env.threads
                .handover_now(&owner(), Some(&step))
                .await
                .err()
                .is_some_and(|error| !error.message().contains("already has a handover waiting"))
        );
        assert_eq!(row_state(&env, &id), DeferredHandoverState::Waiting);
    });
}

async fn cancel(env: &Env, caller: &Caller, part: &str) -> Result<Value, String> {
    hand_reply(env, caller, json!({"id": part, "cancel": true}))
        .await
        .map(|reply| reply.to_value())
}

fn cancelled_row(env: &Env, id: &str) -> (DeferredHandoverState, Option<String>, String) {
    let row = env.storage.deferred_handover(id).unwrap().expect("a row");
    (row.state, row.error, row.waits_on)
}

#[test]
fn cancel_ends_a_waiting_handover_for_its_author_and_nothing_is_applied() {
    run(async {
        let env = setup(vec![claude_project()]);
        let (lead, part) = coordinated(&env, &[]).await;
        let id = waiting_handover(&env, &part).await;
        assert_eq!(
            cancel(&env, &as_session("s1"), &part).await,
            Ok(json!({"cancelled": id}))
        );
        assert_eq!(
            cancelled_row(&env, &id),
            (
                DeferredHandoverState::Cancelled,
                Some(format!("cancelled by thread:{lead}")),
                "pane-busy".to_string()
            )
        );
        env.threads.sweep().await.expect("sweep");
        assert_eq!(env.thread(&part).step, None);
        assert_eq!(ends(&env), Vec::<String>::new());
        assert_eq!(
            cancel(&env, &as_session("s1"), &part).await,
            Err(format!("thread {part} has no handover waiting"))
        );
    });
}

#[test]
fn cancel_by_the_owner_and_while_the_fleet_is_paused() {
    run(async {
        let env = setup(vec![claude_project()]);
        let (_, part) = coordinated(&env, &[]).await;
        let id = waiting_handover(&env, &part).await;
        env.storage.set_paused(true).expect("pause");
        assert_eq!(
            cancel(&env, &owner(), &part).await,
            Ok(json!({"cancelled": id}))
        );
        assert_eq!(
            cancelled_row(&env, &id),
            (
                DeferredHandoverState::Cancelled,
                Some("cancelled by owner".to_string()),
                "pane-busy".to_string()
            )
        );
    });
}

#[test]
fn cancel_refuses_a_caller_who_may_not_hand_the_thread_over_before_any_lookup() {
    run(async {
        let env = setup(vec![claude_project()]);
        let (_, part) = coordinated(&env, &[]).await;
        let id = waiting_handover(&env, &part).await;
        let other = env
            .threads
            .start(&owner(), Some(&params(&[("slug", json!("other"))])))
            .await
            .expect("other");
        let stranger = as_session(other.session.as_deref().expect("session"));
        let refused = hand(&env, &stranger, json!({"id": part, "step": "No."}))
            .await
            .expect_err("a handover is refused");
        assert!(
            refused.contains("coordinates only its own workers"),
            "{refused}"
        );
        assert_eq!(cancel(&env, &stranger, &part).await, Err(refused.clone()));
        assert_eq!(row_state(&env, &id), DeferredHandoverState::Waiting);
    });
}

#[test]
fn cancel_takes_only_the_thread_and_a_true_flag() {
    run(async {
        let env = setup(vec![claude_project()]);
        let (_, part) = coordinated(&env, &[]).await;
        waiting_handover(&env, &part).await;
        for params in [
            json!({"id": part, "cancel": true, "step": "x"}),
            json!({"id": part, "cancel": false}),
            json!({"id": part, "cancel": "yes"}),
        ] {
            assert!(
                hand_reply(&env, &owner(), params).await.is_err(),
                "cancel takes only id"
            );
        }
        assert!(env.storage.waiting_handover(&part).unwrap().is_some());
    });
}

#[test]
fn resolving_a_thread_cancels_its_waiting_handover() {
    run(async {
        let env = setup(vec![claude_project()]);
        let (_, part) = coordinated(&env, &[]).await;
        let id = waiting_handover(&env, &part).await;
        env.threads
            .resolve(Some(&json!({ "id": part })))
            .await
            .expect("resolve");
        assert_eq!(env.thread(&part).state, ThreadState::Resolved);
        assert_eq!(
            cancelled_row(&env, &id),
            (
                DeferredHandoverState::Cancelled,
                Some("the thread is resolved".to_string()),
                "pane-busy".to_string()
            )
        );
        assert!(env.storage.waiting_handovers().unwrap().is_empty());
    });
}

#[test]
fn context_lists_waiting_and_recently_ended_handovers_to_a_reader_of_the_thread() {
    run(async {
        let env = setup(vec![claude_project()]);
        let (lead, part) = coordinated(&env, &[]).await;
        let other = env
            .threads
            .start(&owner(), Some(&params(&[("slug", json!("other"))])))
            .await
            .expect("other");
        let id = waiting_handover(&env, &part).await;
        let asks = create_asks(AsksOptions::new(
            Rc::clone(&env.storage),
            FleetSpec {
                timezone: "Europe/Paris".into(),
                agents: Vec::new(),
                projects: vec![claude_project(), other_project()].into(),
            },
        ));
        let row = env.storage.deferred_handover(&id).unwrap().unwrap();
        let listed = asks
            .context(&as_session("s1"), Some(&json!({})))
            .expect("context");
        assert_eq!(
            listed["handovers"],
            json!([{
                "id": id,
                "thread": part,
                "by": format!("thread:{lead}"),
                "state": "waiting",
                "waitsOn": "pane-busy",
                "expiresAt": row.expires_at,
                "error": null,
            }])
        );
        let stranger = as_session(other.session.as_deref().expect("session"));
        assert_eq!(
            asks.context(&stranger, Some(&json!({}))).unwrap()["handovers"],
            json!([])
        );
        assert_eq!(
            asks.context(&owner(), Some(&json!({"project": "p2"})))
                .unwrap()["handovers"],
            json!([])
        );
        assert_eq!(
            asks.context(&owner(), Some(&json!({}))).unwrap()["handovers"][0]["id"],
            json!(id)
        );
        cancel(&env, &owner(), &part).await.expect("cancel");
        let ended = asks.context(&as_session("s1"), None).unwrap();
        assert_eq!(ended["handovers"][0]["state"], json!("cancelled"));
        assert_eq!(ended["handovers"][0]["by"], json!(format!("thread:{lead}")));
        assert_eq!(ended["handovers"][0]["error"], json!("cancelled by owner"));
        skew_clock(25 * 60 * 60 * 1000);
        assert_eq!(
            asks.context(&as_session("s1"), None).unwrap()["handovers"],
            json!([])
        );
    });
}

#[test]
fn a_waiting_handover_whose_bound_passes_during_its_application_expires_unapplied() {
    run(async {
        let env = setup(vec![claude_project()]);
        let (_, part) = coordinated(&env, &[]).await;
        let id = waiting_handover(&env, &part).await;
        let gate = Done::new();
        let reached = Rc::new(std::cell::Cell::new(false));
        *env.panes.state_hook.borrow_mut() = Some(Rc::new({
            let gate = gate.clone();
            let reached = Rc::clone(&reached);
            move |session| {
                let gate = gate.clone();
                let reached = Rc::clone(&reached);
                Box::pin(async move {
                    if session == "s2" {
                        reached.set(true);
                        gate.wait().await;
                    }
                    None
                })
            }
        }));
        let threads = Rc::clone(&env.threads);
        let sweeping = spawn_eager(async move {
            threads.sweep().await.expect("sweep");
        });
        tokio::time::timeout(Duration::from_secs(5), async {
            while !reached.get() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("the application reads the pane");
        skew_clock(DEFERRED_HANDOVER_TTL_MS + 1_000);
        gate.finish();
        sweeping.wait().await;
        assert_eq!(
            cancelled_row(&env, &id),
            (
                DeferredHandoverState::Expired,
                None,
                "pane-busy".to_string()
            )
        );
        assert_eq!(env.thread(&part).step, None);
        assert_eq!(ends(&env), Vec::<String>::new());
    });
}
