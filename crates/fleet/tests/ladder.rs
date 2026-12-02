//! The idle ladder (ADR 0039): nudge, handover, question, 30 minutes apart.

mod common;

use common::support::run;
use common::temp_dir;
use fleet::daemon::ladder::{Ladder, LadderDeps, NUDGE, create_ladder};
use fleet::daemon::panes::{PanePromptResult, PaneStatus};
use fleet::daemon::socket::CallError;
use fleet::runtime::AgentStatus;
use fleet::storage::db::{
    NewQuestion, NewThread, PaneFields, PrState, QuestionFrom, Resolved, Storage, ThreadFields,
    ThreadKind, ThreadPr, ThreadResolution, ThreadState,
};
use fleet::time::{iso_string, parse_ms};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use tempfile::TempDir;

const MINUTE: i64 = 60_000;

fn start() -> i64 {
    parse_ms("2026-12-02T10:00:00.000Z").expect("time")
}

struct Rig {
    storage: Rc<Storage>,
    clock: Rc<Cell<i64>>,
    panes: Rc<RefCell<HashMap<String, AgentStatus>>>,
    typed: Rc<RefCell<Vec<(String, String)>>>,
    handed: Rc<RefCell<Vec<(String, String)>>>,
    rule: Rc<Cell<bool>>,
    handover_fails: Rc<Cell<bool>>,
    ladder: Rc<Ladder>,
    _dir: TempDir,
}

impl Rig {
    async fn at(&self, minutes: i64, seconds: i64) {
        self.clock.set(start() + minutes * MINUTE + seconds * 1000);
        self.ladder.sweep().await;
    }

    fn pane(&self, thread: &str, status: AgentStatus) {
        self.panes
            .borrow_mut()
            .insert(format!("p-{thread}"), status);
    }
}

fn thread(storage: &Storage, id: &str, kind: Option<ThreadKind>) {
    storage
        .record_thread(&NewThread {
            id: id.to_string(),
            project: "p1".to_string(),
            slug: format!("slug-{id}"),
            repo: Some("/r".to_string()),
            dir: format!("/d/{id}"),
            task: "do the thing".to_string(),
            created_by: "owner".to_string(),
            kind,
            parent: None,
            model: None,
            effort: None,
            harness: None,
            profile: None,
        })
        .expect("thread");
    storage
        .set_thread_state(id, ThreadState::Working, &ThreadFields::default())
        .expect("state");
}

fn rig(ids: &[&str]) -> Rig {
    let dir = temp_dir();
    let storage = Rc::new(Storage::open(dir.path().join("fleet.sqlite")).expect("open"));
    let (run_row, _) = storage.begin_run(1).expect("run");
    for id in ids {
        thread(&storage, id, None);
        storage
            .begin_session(
                &format!("p-{id}"),
                run_row.id,
                "claude",
                Some(&PaneFields {
                    agent_name: id.to_string(),
                    cwd: "/tmp".to_string(),
                    thread: Some(id.to_string()),
                }),
                None,
                None,
                None,
            )
            .expect("session");
    }
    let clock = Rc::new(Cell::new(start()));
    let panes = Rc::new(RefCell::new(HashMap::new()));
    let typed = Rc::new(RefCell::new(Vec::new()));
    let handed = Rc::new(RefCell::new(Vec::new()));
    let rule = Rc::new(Cell::new(true));
    let handover_fails = Rc::new(Cell::new(false));
    let ladder = create_ladder(LadderDeps {
        storage: Rc::clone(&storage),
        pane_state: {
            let panes = Rc::clone(&panes);
            Rc::new(move |id: &str| {
                let status = panes.borrow().get(id).copied().unwrap_or(AgentStatus::Idle);
                Box::pin(async move { Ok(PaneStatus::Agent(status)) })
            })
        },
        prompt: {
            let typed = Rc::clone(&typed);
            Rc::new(move |id: String, text: String| {
                typed.borrow_mut().push((id, text));
                Box::pin(async {
                    Ok(PanePromptResult::Settled {
                        status: AgentStatus::Working,
                    })
                })
            })
        },
        handover: {
            let handed = Rc::clone(&handed);
            let fails = Rc::clone(&handover_fails);
            Rc::new(move |id: String, step: String| {
                handed.borrow_mut().push((id, step));
                let fails = fails.get();
                Box::pin(async move {
                    if fails {
                        Err(CallError::Refused(
                            "a handover is already in flight".to_string(),
                        ))
                    } else {
                        Ok::<(), CallError>(())
                    }
                })
            })
        },
        rule_on: {
            let rule = Rc::clone(&rule);
            Rc::new(move |_| rule.get())
        },
        log: Rc::new(|_| {}),
        on_fatal: Rc::new(|error| panic!("fatal: {}", error.message())),
        sweep_ms: None,
        now: {
            let clock = Rc::clone(&clock);
            Some(Rc::new(move || clock.get()))
        },
    });
    Rig {
        storage,
        clock,
        panes,
        typed,
        handed,
        rule,
        handover_fails,
        ladder,
        _dir: dir,
    }
}

fn question(thread: &str, chain: &str, id: &str) -> NewQuestion {
    NewQuestion {
        id: id.to_string(),
        from: QuestionFrom::Thread(thread.to_string()),
        project: Some("p1".to_string()),
        chain: chain.to_string(),
        digest: id.to_string(),
        session_id: None,
        text: "?".to_string(),
        options: vec![],
        created_at: iso_string(start()),
    }
}

#[test]
fn nudges_an_idle_working_thread_once_at_30_minutes_and_not_at_29_59() {
    run(async {
        let rig = rig(&["t1"]);
        rig.at(0, 0).await;
        rig.at(29, 59).await;
        assert!(rig.typed.borrow().is_empty());
        rig.at(30, 0).await;
        rig.at(30, 30).await;
        assert_eq!(
            *rig.typed.borrow(),
            vec![("p-t1".to_string(), NUDGE.to_string())]
        );
        assert!(rig.handed.borrow().is_empty());
    });
}

#[test]
fn nudges_no_thread_that_waits_or_is_not_a_candidate() {
    for case in [
        "discussion",
        "sleeping",
        "question",
        "limited",
        "pr-waiting",
        "held",
        "rule-off",
        "paused",
        "pane-working",
    ] {
        run(async {
            let rig = rig(if case == "discussion" { &[] } else { &["t1"] });
            let storage = Rc::clone(&rig.storage);
            match case {
                "discussion" => {
                    thread(&storage, "t1", Some(ThreadKind::Discussion));
                    let (run_row, _) = storage.begin_run(2).expect("run");
                    storage
                        .begin_session(
                            "p-t1",
                            run_row.id,
                            "claude",
                            Some(&PaneFields {
                                agent_name: "t1".to_string(),
                                cwd: "/tmp".to_string(),
                                thread: Some("t1".to_string()),
                            }),
                            None,
                            None,
                            None,
                        )
                        .expect("session");
                }
                "sleeping" => {
                    storage
                        .set_thread_state("t1", ThreadState::Sleeping, &ThreadFields::default())
                        .expect("state");
                }
                "question" => {
                    storage
                        .record_question(&question("t1", "ask", "q1"))
                        .expect("question");
                }
                "limited" => storage
                    .set_limited_until("t1", Some(&iso_string(start() + 5 * 60 * MINUTE)))
                    .expect("limit"),
                "pr-waiting" => {
                    storage
                        .set_thread_pr(
                            "t1",
                            Some(&ThreadPr {
                                number: 7,
                                url: "https://example.test/pull/7".to_string(),
                                state: PrState::Open,
                                waiting: Some("awaiting review".to_string()),
                            }),
                        )
                        .expect("pr");
                }
                "held" => {
                    storage
                        .record_question(&question("t1", "breaker:x", "qb"))
                        .expect("question");
                }
                "rule-off" => rig.rule.set(false),
                "paused" => storage.set_paused(true).expect("pause"),
                _ => rig.pane("t1", AgentStatus::Working),
            }
            rig.at(0, 0).await;
            rig.at(30, 0).await;
            rig.at(61, 0).await;
            assert!(rig.typed.borrow().is_empty(), "{case}");
            assert!(rig.handed.borrow().is_empty(), "{case}");
            assert!(
                storage
                    .decider_questions(10)
                    .expect("q")
                    .iter()
                    .all(|asked| !asked.id.starts_with("qladder")),
                "{case}"
            );
        });
    }
}

#[test]
fn hands_the_thread_over_30_minutes_after_the_nudge_with_a_step_naming_it() {
    run(async {
        let rig = rig(&["t1"]);
        rig.at(0, 0).await;
        rig.at(30, 0).await;
        rig.at(59, 59).await;
        assert!(rig.handed.borrow().is_empty());
        rig.at(60, 0).await;
        rig.at(60, 30).await;
        let handed = rig.handed.borrow();
        assert_eq!(handed.len(), 1);
        assert_eq!(handed[0].0, "t1");
        assert!(handed[0].1.contains("nudge at 2026-12-02T10:30:00.000Z"));
        assert!(handed[0].1.contains("fleet question"));
    });
}

#[test]
fn skips_the_handover_when_the_watchdog_recovered_the_thread_in_24_hours() {
    run(async {
        let rig = rig(&["t1"]);
        rig.storage
            .claim_watchdog_report("w1", "t1", true, 5, &iso_string(start() - 60 * MINUTE))
            .expect("claim");
        rig.at(0, 0).await;
        rig.at(30, 0).await;
        rig.at(60, 0).await;
        assert!(rig.handed.borrow().is_empty());
        rig.at(90, 0).await;
        let questions = rig.storage.decider_questions(10).expect("questions");
        assert_eq!(questions.len(), 1);
        assert!(questions[0].text.contains("handover skipped"));
    });
}

#[test]
fn raises_one_unescalated_question_after_the_handover_and_never_twice() {
    run(async {
        let rig = rig(&["t1"]);
        rig.at(0, 0).await;
        rig.at(30, 0).await;
        rig.at(60, 0).await;
        assert!(rig.storage.decider_questions(10).expect("q").is_empty());
        rig.at(90, 0).await;
        rig.at(91, 0).await;
        rig.at(200, 0).await;
        let questions = rig.storage.decider_questions(10).expect("questions");
        assert_eq!(questions.len(), 1);
        let asked = &questions[0];
        assert_eq!(asked.escalated_at, None);
        assert_eq!(asked.from, QuestionFrom::Thread("t1".to_string()));
        assert!(asked.id.starts_with("qladder-t1-"));
        assert!(asked.text.contains("fleet thread handover t1"));
        assert_eq!(rig.typed.borrow().len(), 1);
        assert_eq!(rig.handed.borrow().len(), 1);
    });
}

#[test]
fn a_thread_that_works_again_resumes_at_the_next_step_never_a_second_nudge() {
    run(async {
        let rig = rig(&["t1"]);
        rig.at(0, 0).await;
        rig.at(30, 0).await;
        assert_eq!(rig.typed.borrow().len(), 1);
        rig.pane("t1", AgentStatus::Working);
        rig.at(40, 0).await;
        rig.pane("t1", AgentStatus::Idle);
        rig.at(50, 0).await;
        rig.at(79, 59).await;
        assert!(rig.handed.borrow().is_empty());
        rig.at(80, 0).await;
        assert_eq!(rig.typed.borrow().len(), 1);
        assert_eq!(rig.handed.borrow().len(), 1);
    });
}

#[test]
fn drops_the_row_of_a_resolved_thread_and_the_row_idle_free_for_24_hours() {
    run(async {
        let rig = rig(&["t1", "t2"]);
        rig.at(0, 0).await;
        rig.at(30, 0).await;
        assert_eq!(rig.storage.ladder_rows().expect("rows").len(), 2);
        rig.pane("t1", AgentStatus::Working);
        rig.pane("t2", AgentStatus::Working);
        rig.at(40, 0).await;
        rig.storage
            .resolve_thread(
                "t2",
                &Resolved {
                    resolution: ThreadResolution::Merged,
                    head: None,
                    kept: None,
                },
            )
            .expect("resolve");
        rig.at(41, 0).await;
        let rows = rig.storage.ladder_rows().expect("rows");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].thread, "t1");
        assert_eq!(rows[0].step, 1);
        assert_eq!(rows[0].since, None);
        rig.at(30 + 24 * 60 - 1, 0).await;
        assert_eq!(rig.storage.ladder_rows().expect("rows").len(), 1);
        rig.at(30 + 24 * 60 + 1, 0).await;
        assert!(rig.storage.ladder_rows().expect("rows").is_empty());
        rig.pane("t1", AgentStatus::Idle);
        rig.at(30 + 24 * 60 + 2, 0).await;
        rig.at(60 + 24 * 60 + 2, 0).await;
        assert_eq!(rig.typed.borrow().len(), 3, "a fresh ladder the next day");
    });
}

#[test]
fn raises_the_question_at_once_when_the_handover_fails_and_names_the_failure() {
    run(async {
        let rig = rig(&["t1"]);
        rig.handover_fails.set(true);
        rig.at(0, 0).await;
        rig.at(30, 0).await;
        rig.at(60, 0).await;
        assert_eq!(rig.handed.borrow().len(), 1);
        let questions = rig.storage.decider_questions(10).expect("questions");
        assert_eq!(questions.len(), 1);
        assert!(
            questions[0]
                .text
                .contains("the handover failed: a handover is already in flight")
        );
        assert!(!questions[0].text.contains("fresh session"));
        rig.at(90, 0).await;
        rig.at(120, 0).await;
        assert_eq!(rig.handed.borrow().len(), 1);
        assert_eq!(rig.storage.decider_questions(10).expect("q").len(), 1);
    });
}
