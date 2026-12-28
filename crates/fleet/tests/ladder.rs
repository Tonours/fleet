//! The idle ladder (ADR 0039): nudge, handover, question, 30 minutes apart.

mod common;

use common::database::open_storage;
use common::support::run;
use common::temp_dir;
use fleet::daemon::ladder::{Ladder, LadderDeps, NUDGE, create_ladder};
use fleet::daemon::panes::{PanePromptResult, PaneStatus};
use fleet::daemon::socket::CallError;
use fleet::runtime::AgentStatus;
use fleet::storage::db::{
    NewQuestion, NewThread, PaneFields, PrState, QuestionAnswer, QuestionFrom, Resolved, Storage,
    ThreadFields, ThreadKind, ThreadPr, ThreadResolution, ThreadState,
};
use fleet::time::{iso_string, parse_ms};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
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
    reports: Rc<RefCell<HashSet<String>>>,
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
            done_when: None,
        })
        .expect("thread");
    storage
        .set_thread_state(id, ThreadState::Working, &ThreadFields::default())
        .expect("state");
}

fn rig(ids: &[&str]) -> Rig {
    let dir = temp_dir();
    let storage = Rc::new(open_storage(dir.path().join("fleet.sqlite")).expect("open"));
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
    let reports = Rc::new(RefCell::new(HashSet::new()));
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
        has_report: {
            let reports = Rc::clone(&reports);
            Rc::new(move |thread| reports.borrow().contains(&thread.id))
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
        reports,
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

/// A working discussion `id` with an open pane session; `report` writes its report.
fn discussion(rig: &Rig, id: &str, report: bool) {
    thread(&rig.storage, id, Some(ThreadKind::Discussion));
    let (run_row, _) = rig.storage.begin_run(2).expect("run");
    rig.storage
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
    if report {
        rig.reports.borrow_mut().insert(id.to_string());
    }
}

#[test]
fn raises_one_report_question_for_an_idle_discussion_with_a_report_at_30_minutes() {
    run(async {
        let rig = rig(&[]);
        discussion(&rig, "d1", true);
        rig.at(0, 0).await;
        rig.at(29, 59).await;
        assert!(rig.storage.decider_questions(10).expect("q").is_empty());
        rig.at(30, 0).await;
        rig.at(31, 0).await;
        let questions = rig.storage.decider_questions(10).expect("questions");
        assert_eq!(questions.len(), 1);
        let asked = &questions[0];
        assert_eq!(asked.escalated_at, None);
        assert_eq!(asked.from, QuestionFrom::Thread("d1".to_string()));
        assert!(asked.id.starts_with("qreport-d1-"));
        assert!(asked.text.contains("fleet thread resolve d1 --reason done"));
        assert!(rig.typed.borrow().is_empty(), "a discussion gets no nudge");
        assert!(
            rig.handed.borrow().is_empty(),
            "a discussion gets no handover"
        );
    });
}

#[test]
fn raises_no_report_question_without_a_report_or_once_the_discussion_is_done() {
    for case in ["no-report", "done", "question", "rule-off"] {
        run(async {
            let rig = rig(&[]);
            discussion(&rig, "d1", case != "no-report");
            match case {
                "done" => {
                    assert!(
                        rig.storage
                            .mark_thread_done("d1", &iso_string(start()))
                            .expect("done")
                    );
                }
                "question" => {
                    rig.storage
                        .record_question(&question("d1", "ask", "q1"))
                        .expect("question");
                }
                "rule-off" => rig.rule.set(false),
                _ => {}
            }
            rig.at(0, 0).await;
            rig.at(30, 0).await;
            rig.at(95, 0).await;
            let questions = rig.storage.decider_questions(10).expect("questions");
            assert!(
                questions
                    .iter()
                    .all(|asked| !asked.id.starts_with("qreport")),
                "{case}"
            );
            assert!(rig.typed.borrow().is_empty(), "{case}");
            assert!(rig.handed.borrow().is_empty(), "{case}");
        });
    }
}

#[test]
fn raises_the_report_question_once_a_day_even_when_the_chief_clears_it() {
    run(async {
        let rig = rig(&[]);
        discussion(&rig, "d1", true);
        rig.at(0, 0).await;
        rig.at(30, 0).await;
        let first = rig.storage.decider_questions(10).expect("q");
        assert_eq!(first.len(), 1);
        assert!(
            rig.storage
                .withdraw_question(&first[0].id)
                .expect("withdraw")
        );
        rig.at(31, 0).await;
        rig.at(62, 0).await;
        rig.at(100, 0).await;
        assert!(rig.storage.decider_questions(10).expect("q").is_empty());
        let all: Vec<_> = rig
            .storage
            .questions_from_thread("d1", 10)
            .expect("all")
            .into_iter()
            .filter(|asked| asked.id.starts_with("qreport"))
            .collect();
        assert_eq!(all.len(), 1);
    });
}

#[test]
fn skips_a_thread_while_its_done_claim_is_with_the_chief_then_climbs_again() {
    run(async {
        let rig = rig(&["t1"]);
        rig.storage
            .set_done_evidence("t1", "tests pass")
            .expect("evidence");
        rig.storage
            .record_question(&question("t1", "done", "qdone-t1-1"))
            .expect("claim");
        rig.at(0, 0).await;
        rig.at(30, 0).await;
        rig.at(60, 0).await;
        assert!(rig.typed.borrow().is_empty());
        assert!(rig.handed.borrow().is_empty());
        rig.storage
            .answer_question(
                "qdone-t1-1",
                &QuestionAnswer {
                    key: None,
                    text: Some("the docs are missing".into()),
                    at: iso_string(start() + 61 * MINUTE),
                },
            )
            .expect("answer");
        rig.at(62, 0).await;
        rig.at(92, 0).await;
        assert_eq!(rig.typed.borrow().len(), 1);
    });
}

fn plan_question(rig: &Rig, id: &str, plan: bool) {
    rig.storage
        .ask_question(&question("t1", "agent", id), false, plan)
        .expect("ask");
    assert!(
        rig.storage
            .escalate_question(id, "Approve the plan?", None, &iso_string(start()))
            .expect("escalate")
    );
}

fn reminded(rig: &Rig) -> Vec<String> {
    rig.storage
        .reminded_questions("2000-01-01T00:00:00.000Z")
        .expect("reminded")
        .into_iter()
        .map(|question| question.id)
        .collect()
}

#[test]
fn reminds_a_plan_question_once_after_two_hours_and_not_before() {
    run(async {
        let rig = rig(&["t1"]);
        plan_question(&rig, "qp", true);
        rig.at(119, 59).await;
        assert!(reminded(&rig).is_empty());
        rig.at(120, 0).await;
        assert_eq!(reminded(&rig), ["qp"]);
        assert!(
            rig.storage
                .remind_plan_questions(&iso_string(start() + 400 * MINUTE), "2026-12-03")
                .expect("again")
                .is_empty()
        );
        rig.at(600, 0).await;
        assert_eq!(reminded(&rig), ["qp"]);
    });
}

#[test]
fn reminds_neither_a_plain_question_nor_an_answered_plan() {
    run(async {
        let rig = rig(&["t1"]);
        plan_question(&rig, "qa", false);
        plan_question(&rig, "qb", true);
        rig.storage
            .answer_question(
                "qb",
                &QuestionAnswer {
                    key: None,
                    text: Some("approved".into()),
                    at: iso_string(start() + MINUTE),
                },
            )
            .expect("answer");
        rig.at(180, 0).await;
        assert!(reminded(&rig).is_empty());
    });
}
