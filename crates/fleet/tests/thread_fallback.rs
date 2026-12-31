mod common;
#[path = "common/threads.rs"]
mod support;

use common::support::run;
use fleet::config::schema::{HarnessKind, HarnessProfile, ProjectSpec};
use fleet::daemon::exchange::TurnFn;
use fleet::harness::transcripts::{Failed, Turn};
use fleet::json::sha256_hex;
use fleet::storage::db::{
    ANOTHER_HANDOVER, DeferredHandoverState, Handover, NewDeferredHandover, NewWake, PaneFields,
    SessionOutcome, ThreadFields, ThreadState, WakeRuleName,
};
use fleet::time::{iso_string, now_ms, skew_clock};
use serde_json::json;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use support::{Env, PI_EDITOR, WORKING, as_session, owner, params, project_with, setup_with};

const LIMIT: &str = "You've hit your limit · resets 3pm (Europe/Paris)";

struct T {
    env: Env,
    turn: Rc<RefCell<Option<Turn>>>,
}

fn profile(kind: HarnessKind, model: Option<&str>) -> HarnessProfile {
    HarnessProfile {
        kind,
        model: model.map(str::to_string),
        args: None,
        context_limit: None,
    }
}

fn setup() -> T {
    setup_profiles(None, None)
}

fn setup_profiles(
    config: Option<fleet::config::schema::FleetToml>,
    instructions: Option<&str>,
) -> T {
    let turn: Rc<RefCell<Option<Turn>>> = Rc::default();
    let read: TurnFn = {
        let turn = Rc::clone(&turn);
        Rc::new(move |_, _, _, _| {
            let turn = turn.borrow().clone();
            Box::pin(async move { Ok(turn) })
        })
    };
    let env = setup_with(
        vec![project_with(|spec: &mut ProjectSpec| {
            spec.thread_harness.kind = HarnessKind::Claude;
            if let Some(instructions) = instructions {
                spec.instructions = instructions.into();
            }
        })],
        |deps| {
            deps.turn = Some(read);
            deps.size_ms = Some(0);
            deps.profiles = BTreeMap::from([
                ("main".to_string(), profile(HarnessKind::Claude, None)),
                (
                    "glm".to_string(),
                    profile(HarnessKind::Pi, Some("zai/glm-5")),
                ),
                (
                    "kimi".to_string(),
                    profile(HarnessKind::Pi, Some("moonshot/kimi-k2")),
                ),
                ("solo".to_string(), profile(HarnessKind::Claude, None)),
                ("bare".to_string(), profile(HarnessKind::Pi, None)),
            ]);
            deps.fallbacks = BTreeMap::from([
                (
                    "main".to_string(),
                    vec!["glm".to_string(), "kimi".to_string()],
                ),
                ("solo".to_string(), vec!["bare".to_string()]),
            ]);
            if let Some(config) = config {
                deps.profiles = config.profiles;
                deps.fallbacks = config.fallbacks;
            }
        },
    );
    T { env, turn }
}

impl T {
    async fn sweep(&self) {
        self.env.threads.sweep().await.expect("sweep");
    }

    /// The open session's turn stops on a usage limit resetting `reset_ms` from now.
    fn limit(&self, reset_ms: i64) -> String {
        let until = iso_string(now_ms() + reset_ms);
        self.limit_until(&until);
        until
    }

    fn limit_until(&self, until: &str) {
        let at = iso_string(now_ms() - 60_000);
        *self.turn.borrow_mut() = Some(Turn {
            tool_at: None,
            tool: None,
            running: false,
            failed: Some(Failed {
                at: at.clone(),
                message: LIMIT.into(),
                until: Some(until.into()),
            }),
            at,
        });
    }

    fn clear(&self) {
        *self.turn.borrow_mut() = None;
    }

    fn screens(&self) {
        let starts = self.env.panes.starts.borrow().clone();
        for (at, start) in starts.iter().enumerate() {
            let screen = if start.kind == "pi" { PI_EDITOR } else { "❯" };
            self.env.panes.set_screen(&format!("s{}", at + 1), screen);
        }
    }

    fn lines(&self, prefix: &str) -> usize {
        self.env
            .log()
            .iter()
            .filter(|line| line.starts_with(prefix))
            .count()
    }

    fn typed(&self, session: &str) -> String {
        self.env
            .panes
            .prompts
            .borrow()
            .iter()
            .filter(|prompt| prompt.id == session)
            .map(|prompt| prompt.text.clone())
            .collect::<Vec<_>>()
            .join("\n")
    }

    async fn start(
        &self,
        caller: &fleet::peer::caller::Caller,
        slug: &str,
        extra: &[(&str, serde_json::Value)],
    ) -> String {
        let mut fields = vec![("slug", json!(slug))];
        fields.extend(extra.iter().cloned());
        self.env
            .threads
            .start(caller, Some(&params(&fields)))
            .await
            .expect("start")
            .thread
    }
}

/// Run in a private cwd so even the note path in the emitted bytes is repeatable.
#[test]
fn quota_handoff_bytes() {
    if std::env::var_os("FLEET_HANDOFF_FIXTURE_CHILD").is_some() {
        quota_handoff_fixtures();
        return;
    }
    let dir = common::temp_dir();
    let status = std::process::Command::new(std::env::current_exe().expect("test executable"))
        .args(common::again::only(module_path!(), "quota_handoff_bytes"))
        .arg("--nocapture")
        .env("FLEET_HANDOFF_FIXTURE_CHILD", "1")
        .current_dir(dir.path())
        .status()
        .expect("run isolated handoff fixture");
    assert!(status.success());
}

fn quota_handoff_fixtures() {
    const DIR: &str = "threads/login";
    const NOTE: &str = "threads/login.handoff.md";
    const LIMIT: usize = fleet::daemon::panes::MAX_PANE_PROMPT_BYTES;
    std::fs::create_dir_all(DIR).unwrap();

    async fn quota_prompt(instructions: &str, note: &str) -> String {
        std::fs::write(NOTE, note).unwrap();
        let t = setup_profiles(None, Some(instructions));
        t.env.record("login", "p1");
        rusqlite::Connection::open(format!("{}/fleet.sqlite", t.env.dir))
            .unwrap()
            .execute(
                "UPDATE threads SET dir = ?, created_at = '2026-01-11T00:00:00.000Z', profile = 'main', task = 'Restore keyboard login.' WHERE id = 'login'",
                [DIR],
            ).unwrap();
        t.env.storage.prepare_thread("login", None).unwrap();
        t.env.session("primary", "login", "login");
        t.env
            .storage
            .set_thread_state(
                "login",
                ThreadState::Working,
                &ThreadFields {
                    session_id: Some("primary".into()),
                    error: None,
                },
            )
            .unwrap();
        t.env.panes.set_screen("primary", "❯");
        t.limit_until("2099-01-11T15:00:00.000Z");
        t.sweep().await;
        let current = t.env.thread("login");
        assert_eq!(current.profile.as_deref(), Some("glm"), "{:?}", t.env.log());
        t.typed(current.session_id.as_deref().unwrap())
    }

    run(async {
        let note = "Keyboard test failed. Next: wire Enter to submit.";
        let full = quota_prompt("", note).await;
        assert!(full.ends_with(note), "{full}");
        assert_eq!(
            sha256_hex(&full),
            "768ba7ff90c26db969359a231cf0291590d96a3435ad1ff50da3f06103472a1b"
        );
        let instructions = "i".repeat(243 * 1024);
        let fixed_bytes = full.len() - note.len() + instructions.len();
        for (size, expected_sha) in [
            (
                LIMIT - 1,
                "8820ddeffd9db3c92be8eb7d2a3d561f691471408114e19ad486c7d80526bc9d",
            ),
            (
                LIMIT,
                "995ebea9054460298ca5feec7e9b43642ba923c7c5cdc77e26561c6c3fc5b63e",
            ),
            (
                LIMIT + 1,
                "d276297fc1543c9c9a3abdc44a67b50586d34a329675c2be884a5ba88b566380",
            ),
        ] {
            let note = format!("é{}", "n".repeat(size - fixed_bytes - "é".len()));
            let prompt = quota_prompt(&instructions, &note).await;
            if size <= LIMIT {
                assert_eq!(prompt.len(), size);
                assert!(prompt.ends_with(&note));
            } else {
                assert!(prompt.ends_with(&format!("Your handoff note: read {NOTE}")));
            }
            assert_eq!(
                sha256_hex(&prompt),
                expected_sha,
                "full handoff size {size}"
            );
        }
    });
}

#[test]
fn hands_a_limited_thread_to_its_first_free_fallback_then_back_to_its_primary_after_the_reset() {
    run(async {
        let t = setup();
        let id = t
            .start(&owner(), "login", &[("profile", json!("main"))])
            .await;
        t.screens();
        let until = t.limit(1_500);
        t.sweep().await;
        let thread = t.env.thread(&id);
        assert_eq!(thread.profile.as_deref(), Some("glm"));
        assert_eq!(thread.harness, Some(HarnessKind::Pi));
        assert_eq!(thread.primary_profile.as_deref(), Some("main"));
        assert_eq!(thread.primary_until.as_deref(), Some(until.as_str()));
        assert_eq!(thread.limited_until, None);
        assert_eq!(t.env.panes.ends.borrow().clone(), vec!["s1"]);
        assert!(
            t.typed("s2").contains(&format!(
                "your turn stopped on a usage limit of profile main until {until}; handed over to profile glm: this is a fresh session; continue the task from where it stopped"
            )),
            "{}",
            t.typed("s2")
        );
        assert_eq!(
            t.lines(&format!(
                "thread {id} stopped on a usage limit of main; handed over to glm until main resets at {until}"
            )),
            1
        );
        t.clear();
        t.screens();
        t.sweep().await;
        assert_eq!(t.env.thread(&id).profile.as_deref(), Some("glm"));
        let later = t.limit(30 * 60_000);
        t.sweep().await;
        let thread = t.env.thread(&id);
        assert_eq!(thread.profile.as_deref(), Some("kimi"));
        assert_eq!(thread.primary_profile.as_deref(), Some("main"));
        assert_eq!(thread.primary_until.as_deref(), Some(until.as_str()));
        assert!(
            t.typed("s3").contains(&format!(
                "usage limit of profile glm until {later}; handed over to profile kimi"
            )),
            "{}",
            t.typed("s3")
        );
        t.clear();
        t.screens();
        t.sweep().await;
        let last = t.limit(40 * 60_000);
        t.sweep().await;
        t.sweep().await;
        let thread = t.env.thread(&id);
        assert_eq!(thread.profile.as_deref(), Some("kimi"));
        assert_eq!(thread.limited_until.as_deref(), Some(last.as_str()));
        assert_eq!(t.env.panes.starts.borrow().len(), 3);
        assert_eq!(
            t.lines(&format!(
                "thread {id}: no fallback of main is free and independent; it waits for the reset at {last}"
            )),
            1
        );
        t.clear();
        std::thread::sleep(std::time::Duration::from_millis(1_600));
        t.sweep().await;
        let thread = t.env.thread(&id);
        assert_eq!(thread.profile.as_deref(), Some("main"));
        assert_eq!(thread.harness, Some(HarnessKind::Claude));
        assert_eq!(thread.primary_profile, None);
        assert_eq!(thread.primary_until, None);
        assert_eq!(t.env.panes.ends.borrow().clone(), vec!["s1", "s2", "s3"]);
        assert_eq!(t.env.panes.starts.borrow()[3].kind, "claude");
        assert!(
            t.typed("s4").contains(&format!(
                "the usage limit of profile main reset at {until}; back on profile main: this is a fresh session; continue the task from where it stopped"
            )),
            "{}",
            t.typed("s4")
        );
        assert_eq!(
            t.lines(&format!("thread {id} back on main after the reset")),
            1
        );
        let profiles: Vec<Option<String>> = t
            .env
            .storage
            .thread_sessions(&id)
            .expect("sessions")
            .into_iter()
            .map(|session| session.profile)
            .collect();
        assert_eq!(
            profiles,
            ["main", "glm", "kimi", "main"].map(|name| Some(name.to_string()))
        );
    });
}

/// A keyless fix's discussion runs only on Claude: with no Claude fallback it waits.
#[test]
fn a_fix_discussion_waits_rather_than_leave_claude() {
    run(async {
        let t = setup();
        let id = t
            .start(
                &owner(),
                "ticket-fix-1734567890123456",
                &[
                    ("profile", json!("main")),
                    ("discussion", json!(true)),
                    ("task", json!("Draft the ticket.")),
                ],
            )
            .await;
        t.screens();
        let until = t.limit(30 * 60_000);
        t.sweep().await;
        let thread = t.env.thread(&id);
        assert_eq!(thread.profile.as_deref(), Some("main"));
        assert_eq!(thread.harness, Some(HarnessKind::Claude));
        assert_eq!(thread.limited_until.as_deref(), Some(until.as_str()));
        assert_eq!(
            t.lines(&format!(
                "thread {id}: no fallback of main is free and independent; it waits for the reset at {until}"
            )),
            1
        );
    });
}

#[test]
fn skips_a_fallback_a_sibling_ran_or_a_limited_thread_holds_and_waits_when_none_is_left() {
    run(async {
        let t = setup();
        let lead = t.start(&owner(), "lead", &[]).await;
        let part = t
            .start(&as_session("s1"), "part", &[("profile", json!("main"))])
            .await;
        t.start(
            &as_session("s1"),
            "recipe",
            &[("harness", json!("pi")), ("model", json!("zai/glm-5"))],
        )
        .await;
        t.env
            .storage
            .set_session_args("s3", &["--model".to_string(), "zai/glm-5".to_string()])
            .expect("args");
        let other = t
            .start(&owner(), "other", &[("profile", json!("kimi"))])
            .await;
        t.env
            .storage
            .set_limited_until(&other, Some(&iso_string(now_ms() + 30 * 60_000)))
            .expect("limited");
        t.env
            .storage
            .set_thread_state(
                &other,
                ThreadState::Sleeping,
                &ThreadFields {
                    session_id: None,
                    error: None,
                },
            )
            .expect("sleeping");
        t.screens();
        t.env
            .threads
            .handover(
                &as_session("s1"),
                Some(&json!({"id": part, "step": "Implement.", "profile": "main"})),
            )
            .await
            .expect("handover");
        t.env
            .storage
            .begin_session(
                "old",
                t.env.run_id,
                "pi",
                Some(&PaneFields {
                    agent_name: "part".into(),
                    cwd: "/x".into(),
                    thread: Some(part.clone()),
                }),
                None,
                None,
                None,
            )
            .expect("old session");
        t.env
            .storage
            .set_session_args(
                "old",
                &["--model".to_string(), "moonshot/kimi-k2".to_string()],
            )
            .expect("args");
        t.env.end_session("old", SessionOutcome::Ok);
        t.screens();
        let until = t.limit(30 * 60_000);
        t.sweep().await;
        t.sweep().await;
        let thread = t.env.thread(&part);
        assert_eq!(thread.profile.as_deref(), Some("main"));
        assert_eq!(thread.primary_profile, None);
        assert_eq!(thread.limited_until.as_deref(), Some(until.as_str()));
        assert_eq!(
            t.lines(&format!(
                "thread {part}: no fallback of main is free and independent; it waits for the reset at {until}"
            )),
            1
        );
        t.env
            .storage
            .set_limited_until(&other, None)
            .expect("unlimited");
        t.env
            .storage
            .hand_over(
                &other,
                &Handover {
                    harness: Some(HarnessKind::Claude),
                    profile: Some("main".into()),
                    model: None,
                    effort: None,
                    step: None,
                    from: None,
                    key: format!("{other}:fallback:test"),
                    event: "handed over to profile main".into(),
                    primary: Some(("kimi".into(), iso_string(now_ms() + 30 * 60_000))),
                },
            )
            .expect("other on a fallback");
        t.screens();
        t.sweep().await;
        t.screens();
        t.sweep().await;
        assert_eq!(t.env.thread(&part).profile.as_deref(), Some("main"));
        t.env
            .storage
            .end_fallback(&other, None)
            .expect("other back");
        t.sweep().await;
        let thread = t.env.thread(&part);
        assert_eq!(thread.profile.as_deref(), Some("kimi"));
        assert_eq!(thread.primary_profile.as_deref(), Some("main"));
        assert_eq!(thread.step.as_deref(), Some("Implement."));
        assert_eq!(t.env.thread(&lead).profile, None);
    });
}

#[test]
fn a_sibling_pi_session_with_no_model_rules_out_every_fallback() {
    run(async {
        let t = setup();
        t.start(&owner(), "lead", &[]).await;
        let part = t
            .start(&as_session("s1"), "part", &[("profile", json!("main"))])
            .await;
        t.start(&as_session("s1"), "bare", &[("harness", json!("pi"))])
            .await;
        t.screens();
        t.limit(30 * 60_000);
        t.sweep().await;
        assert_eq!(t.env.thread(&part).profile.as_deref(), Some("main"));
        assert_eq!(
            t.lines(&format!(
                "thread {part}: no fallback of main is free and independent"
            )),
            1
        );
    });
}

#[test]
fn a_sibling_pi_session_runs_the_family_of_its_last_model_flag() {
    a_sibling_runs_zai(&["--model", "moonshot/kimi-k2", "--model", "zai/glm-5"]);
}

#[test]
fn a_sibling_pi_session_runs_the_family_of_its_provider_flag() {
    a_sibling_runs_zai(&["--provider", "zai", "--model", "glm-5"]);
}

fn a_sibling_runs_zai(args: &[&str]) {
    let args: Vec<String> = args.iter().map(ToString::to_string).collect();
    run(async {
        let t = setup();
        t.start(&owner(), "lead", &[]).await;
        let part = t
            .start(&as_session("s1"), "part", &[("profile", json!("main"))])
            .await;
        t.start(
            &as_session("s1"),
            "recipe",
            &[
                ("harness", json!("pi")),
                ("model", json!("moonshot/kimi-k2")),
            ],
        )
        .await;
        t.env.storage.set_session_args("s3", &args).expect("args");
        t.screens();
        t.limit(30 * 60_000);
        t.sweep().await;
        let thread = t.env.thread(&part);
        assert_eq!(thread.profile.as_deref(), Some("kimi"));
        assert_eq!(thread.primary_profile.as_deref(), Some("main"));
    });
}

#[test]
fn a_fallback_whose_family_fleet_cannot_name_is_never_used() {
    run(async {
        let t = setup();
        let id = t
            .start(&owner(), "solo", &[("profile", json!("solo"))])
            .await;
        t.screens();
        t.limit(30 * 60_000);
        t.sweep().await;
        assert_eq!(t.env.thread(&id).profile.as_deref(), Some("solo"));
        assert_eq!(
            t.lines(&format!(
                "thread {id}: no fallback of solo is free and independent"
            )),
            1
        );
    });
}

/// Hands the thread to the fallback `glm` of `main`, whose limit has reset.
fn on_a_fallback(t: &T, id: &str) {
    let past = iso_string(now_ms() - 60_000);
    let next = Handover {
        harness: Some(HarnessKind::Pi),
        profile: Some("glm".into()),
        model: None,
        effort: None,
        step: None,
        from: None,
        key: format!("{id}:fallback:test"),
        event: "handed over to profile glm".into(),
        primary: Some(("main".into(), past)),
    };
    t.env.storage.hand_over(id, &next).expect("handover");
}

#[test]
fn an_awake_thread_gets_its_primary_back_after_the_wake_that_waits_for_a_slot() {
    run(async {
        let t = setup();
        let fields = [("profile", json!("main"))];
        let id = t.start(&owner(), "login", &fields).await;
        t.screens();
        let session = t.env.thread(&id).session_id.expect("session");
        let gate = t.env.take_slots();
        on_a_fallback(&t, &id);
        for wake in t.env.storage.pending_wakes(&id).expect("wakes") {
            t.env.storage.drop_wake(&wake.key).expect("drop");
        }
        t.env.storage.clear_handover(&id).expect("handed over");
        let job = NewWake {
            head: None,
            key: format!("{id}:job:1"),
            rule: WakeRuleName::JobDone,
            event: "The job ended.".into(),
            cause: None,
            question_id: None,
            session_id: None,
        };
        t.env.storage.record_wakes(&id, &[job]).expect("record");
        t.sweep().await;
        assert_eq!(t.env.thread(&id).profile.as_deref(), Some("glm"));
        assert!(t.env.panes.ends.borrow().is_empty());
        t.env.free_slots(gate).await;
        t.sweep().await;
        assert!(t.typed(&session).contains("The job ended."));
        t.sweep().await;
        assert_eq!(t.env.thread(&id).profile.as_deref(), Some("main"));
    });
}

#[test]
fn a_sleeping_thread_whose_wake_waits_for_a_slot_starts_on_its_primary() {
    run(async {
        let t = setup();
        let fields = [("profile", json!("main"))];
        let id = t.start(&owner(), "login", &fields).await;
        let gate = t.env.take_slots();
        on_a_fallback(&t, &id);
        t.env.sleep(&id);
        t.sweep().await;
        assert_eq!(t.env.thread(&id).profile.as_deref(), Some("main"));
        t.env.free_slots(gate).await;
        let started = t.env.panes.starts.borrow().len();
        t.sweep().await;
        let starts = t.env.panes.starts.borrow();
        let kinds: Vec<_> = starts[started..].iter().map(|one| &one.kind).collect();
        assert_eq!(kinds, ["claude"]);
    });
}

#[test]
fn a_sleeping_thread_gets_its_primary_back_for_its_next_wake_and_a_gone_primary_is_dropped() {
    run(async {
        let t = setup();
        let sleeper = t
            .start(&owner(), "sleeper", &[("profile", json!("main"))])
            .await;
        let orphan = t
            .start(&owner(), "orphan", &[("profile", json!("main"))])
            .await;
        let past = iso_string(now_ms() - 60_000);
        for (id, primary) in [(&sleeper, "main"), (&orphan, "gone")] {
            t.env
                .storage
                .hand_over(
                    id,
                    &Handover {
                        harness: Some(HarnessKind::Pi),
                        profile: Some("glm".into()),
                        model: None,
                        effort: None,
                        step: None,
                        from: None,
                        key: format!("{id}:fallback:test"),
                        event: "handed over to profile glm".into(),
                        primary: Some((primary.to_string(), past.clone())),
                    },
                )
                .expect("handover");
            t.env
                .storage
                .set_thread_state(
                    id,
                    ThreadState::Sleeping,
                    &ThreadFields {
                        session_id: None,
                        error: None,
                    },
                )
                .expect("sleeping");
        }
        t.env
            .storage
            .set_limited_until(&sleeper, Some(&iso_string(now_ms() + 30 * 60_000)))
            .expect("limited");
        let started = t.env.panes.starts.borrow().len();
        // Put aside, it gets its primary back all the same, and starts nothing.
        t.env.order(&sleeper, "suspend");
        t.sweep().await;
        let kinds = || -> Vec<String> {
            let starts = t.env.panes.starts.borrow();
            starts[started..]
                .iter()
                .map(|one| one.kind.clone())
                .collect()
        };
        assert_eq!(kinds(), vec!["pi"]);
        let resumed = t
            .env
            .storage
            .cause_wakes(&sleeper, WakeRuleName::Resumed, None, 10)
            .expect("wakes");
        assert_eq!(resumed.len(), 1);
        assert!(resumed[0].key.starts_with(&format!("{sleeper}:primary:")));
        assert_eq!(
            resumed[0].event,
            format!(
                "the usage limit of profile main reset at {past}; back on profile main: continue the task from where it stopped"
            )
        );
        assert!(
            t.env
                .storage
                .cause_wakes(&orphan, WakeRuleName::Resumed, None, 10)
                .expect("wakes")
                .is_empty()
        );
        let thread = t.env.thread(&sleeper);
        assert_eq!(thread.profile.as_deref(), Some("main"));
        assert_eq!(thread.harness, Some(HarnessKind::Claude));
        assert_eq!(thread.primary_profile, None);
        assert_eq!(
            t.lines(&format!("thread {sleeper} back on main after the reset")),
            1
        );
        let thread = t.env.thread(&orphan);
        assert_eq!(thread.profile.as_deref(), Some("glm"));
        assert_eq!(thread.primary_profile, None);
        assert_eq!(
            t.lines(&format!(
                "thread {orphan}: its primary profile gone is gone; it stays on glm"
            )),
            1
        );
        t.env.order(&sleeper, "resume");
        t.sweep().await;
        assert_eq!(kinds(), vec!["pi", "claude"]);
    });
}

fn coordinator_setup() -> T {
    let fragment = include_str!("../../../docs/coordinator-profiles.toml");
    let value: toml::Value = toml::from_str(&format!("timezone = \"Europe/Paris\"\n[binaries]\nnode = \"/bin/true\"\nherdr = \"/bin/true\"\nclaude = \"/bin/true\"\npi = \"/bin/true\"\n{fragment}")).unwrap();
    let config =
        fleet::config::schema::parse_fleet_toml(&serde_json::to_value(value).unwrap()).unwrap();
    setup_profiles(Some(config), None)
}

#[test]
fn coordinator_quota_fallback_uses_glm_high_and_preserves_workers_then_returns() {
    run(async {
        let t = coordinator_setup();
        let id = t
            .start(
                &owner(),
                "coord",
                &[("profile", json!("coordinator-sonnet"))],
            )
            .await;
        let first = t.env.panes.harnesses.borrow()[0].clone();
        assert_eq!(first.model.as_deref(), Some("claude-sonnet-5-5"));
        assert!(
            first
                .args
                .unwrap()
                .windows(2)
                .any(|a| a == ["--effort", "medium"])
        );
        let dir = t.env.thread(&id).dir;
        std::fs::write(
            format!("{dir}.handoff.md"),
            "OWNER DECISION; NEXT ACTION; EVIDENCE /proof",
        )
        .unwrap();
        t.screens();
        t.env
            .threads
            .handover(
                &owner(),
                Some(&json!({"id":id,"profile":"coordinator-sonnet","step":"KEEP STEP"})),
            )
            .await
            .unwrap();
        let current = t.env.thread(&id).session_id.unwrap();
        let worker = t.start(&as_session(&current), "worker", &[]).await;
        let before_worker = t.env.thread(&worker);
        t.screens();
        let until = t.limit(1500);
        let blocked_session = current.clone();
        *t.env.panes.state_hook.borrow_mut() = Some(Rc::new(move |session| {
            let busy = session == blocked_session;
            Box::pin(async move {
                busy.then_some(Ok(fleet::daemon::panes::PaneStatus::Agent(
                    fleet::runtime::AgentStatus::Working,
                )))
            })
        }));
        t.sweep().await;
        assert_eq!(
            t.env.thread(&id).profile.as_deref(),
            Some("coordinator-sonnet")
        );
        *t.env.panes.state_hook.borrow_mut() = None;
        t.sweep().await;
        let switched = t.env.thread(&id);
        assert_eq!(switched.profile.as_deref(), Some("coordinator-glm"));
        assert_eq!(switched.primary_until.as_deref(), Some(until.as_str()));
        assert_eq!(switched.step.as_deref(), Some("KEEP STEP"));
        assert_eq!(switched.task, "Fix the login.");
        let pi = t.env.panes.harnesses.borrow().last().unwrap().clone();
        assert_eq!(pi.kind, HarnessKind::Pi);
        let args = fleet::harness::kinds::harness_args(&pi);
        assert!(
            args.windows(2).any(|a| a == ["--model", "zai/glm-5.3"]),
            "{args:?}"
        );
        assert!(
            args.windows(2).any(|a| a == ["--thinking", "high"]),
            "{args:?}"
        );
        let resumed = t.typed(switched.session_id.as_ref().unwrap());
        for fact in [
            "KEEP STEP",
            "OWNER DECISION",
            "NEXT ACTION",
            "/proof",
            worker.as_str(),
        ] {
            assert!(resumed.contains(fact), "lost {fact}: {resumed}");
        }
        let after_worker = t.env.thread(&worker);
        assert_eq!(after_worker.parent.as_deref(), Some(id.as_str()));
        assert_eq!(after_worker.profile, before_worker.profile);
        assert_eq!(after_worker.harness, before_worker.harness);
        assert_eq!(after_worker.session_id, before_worker.session_id);
        t.clear();
        let next = t
            .start(
                &as_session(switched.session_id.as_ref().unwrap()),
                "next-worker",
                &[],
            )
            .await;
        assert_eq!(t.env.thread(&next).profile, None);
        let worker_session = t.env.thread(&next).session_id.unwrap();
        assert!(
            t.env
                .threads
                .handover(
                    &as_session(&worker_session),
                    Some(&json!({"id":id,"profile":"coordinator-glm","step":"continue"}))
                )
                .await
                .is_err()
        );
        assert_eq!(
            t.env.panes.harnesses.borrow().last().unwrap().kind,
            HarnessKind::Claude
        );
        t.screens();
        std::thread::sleep(std::time::Duration::from_millis(1600));
        t.sweep().await;
        assert_eq!(
            t.env.thread(&id).profile.as_deref(),
            Some("coordinator-sonnet")
        );
        assert_eq!(t.env.thread(&id).primary_profile, None);
        assert_eq!(t.env.thread(&worker).parent.as_deref(), Some(id.as_str()));
    });
}

#[test]
fn ordinary_coordinator_errors_do_not_switch_provider() {
    run(async {
        let t = coordinator_setup();
        let id = t
            .start(
                &owner(),
                "coord",
                &[("profile", json!("coordinator-sonnet"))],
            )
            .await;
        t.screens();
        *t.turn.borrow_mut() = Some(Turn {
            tool_at: None,
            tool: None,
            running: false,
            failed: Some(Failed {
                at: iso_string(now_ms() - 1000),
                message: "tool failed".into(),
                until: None,
            }),
            at: iso_string(now_ms() - 1000),
        });
        t.sweep().await;
        assert_ne!(
            t.env.thread(&id).profile.as_deref(),
            Some("coordinator-glm")
        );
        assert!(
            t.env
                .panes
                .harnesses
                .borrow()
                .iter()
                .all(|h| h.kind == HarnessKind::Claude)
        );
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
fn a_fallback_and_the_handback_cancel_the_handover_waiting_for_the_thread() {
    run(async {
        let t = setup();
        let id = t
            .start(&owner(), "login", &[("profile", json!("main"))])
            .await;
        t.screens();
        wait_once(&t.env, "hfall", &id);
        t.limit(1_500);
        t.sweep().await;
        assert_eq!(t.env.thread(&id).profile.as_deref(), Some("glm"));
        let row = t.env.storage.deferred_handover("hfall").unwrap().unwrap();
        assert_eq!(row.state, DeferredHandoverState::Cancelled);
        assert_eq!(row.error.as_deref(), Some(ANOTHER_HANDOVER));
        assert_ne!(t.env.thread(&id).step.as_deref(), Some("Waiting."));
        t.clear();
        t.screens();
        wait_once(&t.env, "hback", &id);
        skew_clock(2_000);
        t.sweep().await;
        assert_eq!(t.env.thread(&id).profile.as_deref(), Some("main"));
        let row = t.env.storage.deferred_handover("hback").unwrap().unwrap();
        assert_eq!(row.state, DeferredHandoverState::Cancelled);
        assert_eq!(row.error.as_deref(), Some(ANOTHER_HANDOVER));
        assert_ne!(t.env.thread(&id).step.as_deref(), Some("Waiting."));
    });
}
