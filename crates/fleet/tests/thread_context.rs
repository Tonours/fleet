mod common;
#[path = "common/threads.rs"]
mod support;

use fleet::daemon::threads::{Placed, read_note, thread_handoff};
use fleet::storage::db::ThreadKind;
use serde_json::{Value, json};

fn placed(parent: Option<&str>, kind: ThreadKind) -> Placed {
    Placed {
        id: "own".into(),
        project: "p1".into(),
        slug: "task".into(),
        dir: "/p/own".into(),
        branch: None,
        base: None,
        task: "TASK".into(),
        kind,
        parent: parent.map(str::to_string),
        harness: None,
        step: Some("STEP".into()),
        plan: false,
        relay: None,
        order: None,
        line: Vec::new(),
        alone: false,
        done_when: None,
    }
}

fn state() -> Value {
    json!({
        "paused": false, "project": {"slug":"p1"},
        "agents":[{"specialist":{"repos":["REPO"],"routing":"ROUTING"}}],
        "questions":[{"id":"q","text":"DECISION","shows":"EXACT","options":[{"key":"yes"}]}],
        "proposals":[{"args":{"value":"ARG"},"preconditions":["PRECONDITION"]}],
        "asks":[{"request":"ASK","typedAt":"TYPED"}],
        "threads":[
            {"id":"own","parent":"parent","pr":{"url":"https://github.com/O/R/pull/7"}},
            {"id":"parent","project":"other"},
            {"id":"child","parent":"own","project":"other","state":"failed"},
            {"id":"sibling","parent":"parent","error":"UNRELATED_THREAD"}
        ],
        "tickets":[{"thread":"child","note":"CHILD_TICKET"},{"thread":"sibling","note":"UNRELATED_TICKET"}],
        "reviews":{"dir":"/reviews","off":false,"watched":2,"more":0,"prs":[
            {"repo":"o/r","number":7,"report":"OWN_REPORT"},
            {"repo":"else/repo","number":7,"report":"UNRELATED_REPORT"}
        ]},
        "prReviews":[{"repo":"O/R","number":7,"note":"OWN_REVIEW"},{"repo":"o/r","number":8,"note":"UNRELATED_REVIEW"}],
        "self":null,"future":{"value":"FUTURE"}
    })
}

#[test]
fn scopes_work_threads_but_preserves_complete_decisions_and_discussions() {
    let source = state();
    let text = thread_handoff(
        &placed(Some("parent"), ThreadKind::Thread),
        "INSTRUCTIONS",
        &source,
        &json!(["MEMORY"]),
        "p1/parent",
    );
    for fact in [
        "DECISION",
        "EXACT",
        "PRECONDITION",
        "ARG",
        "ASK",
        "TYPED",
        "ROUTING",
        "REPO",
        "FUTURE",
        "CHILD_TICKET",
        "OWN_REPORT",
        "OWN_REVIEW",
        "TASK",
        "STEP",
        "INSTRUCTIONS",
        "MEMORY",
    ] {
        assert!(text.contains(fact), "missing {fact}");
    }
    for unrelated in [
        "UNRELATED_THREAD",
        "UNRELATED_TICKET",
        "UNRELATED_REPORT",
        "UNRELATED_REVIEW",
    ] {
        assert!(!text.contains(unrelated), "leaked {unrelated}");
    }
    assert!(text.contains("\"id\":\"parent\""));
    assert!(text.contains("\"id\":\"child\""));
    let discussion = thread_handoff(
        &placed(None, ThreadKind::Discussion),
        "i",
        &source,
        &json!([]),
        "specialist",
    );
    assert!(discussion.contains("UNRELATED_THREAD"));
    assert!(discussion.contains("UNRELATED_REPORT"));
    assert_eq!(source, state(), "filter must not mutate full context");
}

#[test]
fn keeps_project_decisions_from_specialists_and_unrelated_threads() {
    let mut source = state();
    source["questions"] = json!([
        {"id":"specialist-question","from":{"agent":"ops"},"text":"SPECIALIST_DECISION"},
        {"id":"sibling-question","from":{"thread":"sibling"},"text":"OWNER_PLAN_REVIEW"}
    ]);
    source["asks"] = json!([
        {"id":"specialist-ask","from":"ops","to":"thread:sibling","request":"PROJECT_ASK"}
    ]);
    for parent in [None, Some("parent")] {
        let text = thread_handoff(
            &placed(parent, ThreadKind::Thread),
            "i",
            &source,
            &json!([]),
            "",
        );
        let scoped = snapshot(&text);
        for key in ["questions", "asks", "proposals"] {
            assert_eq!(scoped[key], source[key], "changed project {key}");
        }
    }
}

#[test]
fn retains_short_notes_whole_and_references_overflow_without_cutting_utf8() {
    let root = support::keep_dir();
    let path = format!("{root}/note.md");
    let exact = "é".repeat(8 * 1024);
    std::fs::write(&path, &exact).unwrap();
    assert_eq!(read_note(&path), exact);
    let long = format!("{exact}z");
    std::fs::write(&path, &long).unwrap();
    let read = read_note(&path);
    assert!(read.contains(&path));
    assert!(read.contains("16 KiB"));
    assert!(read.contains("in full"));
    assert!(read.contains("chunks"));
    assert!(!read.contains('�'));
    assert_eq!(std::fs::read_to_string(path).unwrap(), long);
}

#[test]
fn filtering_an_oversized_snapshot_restores_useful_state_instead_of_the_old_pointer() {
    let mut source = state();
    source["threads"][3]["error"] = json!("x".repeat(70 * 1024));
    assert!(serde_json::to_vec(&source).unwrap().len() > 64 * 1024);
    let text = thread_handoff(
        &placed(Some("parent"), ThreadKind::Thread),
        "i",
        &source,
        &json!([]),
        "p1/parent",
    );
    assert!(text.contains("DECISION"));
    assert!(!text.contains("Project state, as JSON: (larger"));
    assert!(!text.contains(&"x".repeat(100)));
    source["reviews"] = json!({"dir":"/w","error":"KEEP_UNREADABLE_WATCH"});
    let text = thread_handoff(
        &placed(None, ThreadKind::Thread),
        "i",
        &source,
        &json!([]),
        "",
    );
    assert!(text.contains("KEEP_UNREADABLE_WATCH"));
}

fn snapshot(text: &str) -> Value {
    serde_json::from_str(
        text.lines()
            .find_map(|line| line.strip_prefix("Project state, as JSON: "))
            .expect("state"),
    )
    .unwrap()
}

#[test]
fn start_and_handover_enrich_records_and_pending_decisions_across_projects() {
    use fleet::daemon::asks::{AsksOptions, create_asks};
    use fleet::peer::caller::Caller;
    use fleet::storage::db::{NewAsk, NewQuestion, NewThread, QuestionFrom};
    use std::rc::Rc;

    common::support::run(async {
        let contexts = Rc::new(std::cell::RefCell::new(Vec::new()));
        let index_reader = Rc::new(std::cell::RefCell::new(None));
        let second = support::project_with(|p| p.slug = "p2".into());
        let env = support::setup_with(vec![support::project(), second], |deps| {
            let contexts = Rc::clone(&contexts);
            let asks = create_asks(AsksOptions::new(
                Rc::clone(&deps.storage),
                deps.fleet.clone(),
            ));
            *index_reader.borrow_mut() = Some(Rc::clone(&asks));
            deps.context = Rc::new(move |project| {
                let state = asks.context(&Caller::Owner, Some(&json!({"project":project})))?;
                contexts.borrow_mut().push(state.clone());
                Ok(state)
            });
        });
        for i in 0..101 {
            env.storage
                .record_thread(&NewThread {
                    id: format!("old-{i}"),
                    project: "p1".into(),
                    slug: format!("old-{i}"),
                    repo: None,
                    dir: format!("/unused/{i}"),
                    task: "OLD".into(),
                    created_by: "owner".into(),
                    kind: None,
                    parent: None,
                    model: None,
                    effort: None,
                    harness: None,
                    profile: None,
                    done_when: None,
                })
                .unwrap();
        }
        let parent = env
            .threads
            .start(
                &Caller::Owner,
                Some(&support::params(&[("slug", json!("parent"))])),
            )
            .await
            .unwrap();
        let first = snapshot(&env.panes.prompts.borrow().last().unwrap().text);
        assert_eq!(first["threads"].as_array().unwrap().len(), 1);
        assert_eq!(first["threads"][0]["id"], parent.thread);
        let child = env
            .threads
            .start(
                &support::as_session(parent.session.as_deref().unwrap()),
                Some(&support::params(&[
                    ("project", json!("p2")),
                    ("slug", json!("child")),
                ])),
            )
            .await
            .unwrap();
        let diagnostic = "LIMIT BOUNDARY".repeat(300);
        env.storage
            .set_thread_state(
                &child.thread,
                fleet::storage::db::ThreadState::Working,
                &fleet::storage::db::ThreadFields {
                    error: Some(diagnostic.clone()),
                    ..Default::default()
                },
            )
            .unwrap();
        let reader = index_reader.borrow().as_ref().unwrap().clone();
        let caller = support::as_session(parent.session.as_ref().unwrap());
        let global = reader.context(&caller, None).unwrap();
        assert!(
            global["threads"]
                .as_array()
                .unwrap()
                .iter()
                .all(|t| t["id"] != child.thread)
        );
        let scoped = reader
            .context(&caller, Some(&json!({"project":"p2"})))
            .unwrap();
        let indexed = fleet::daemon::coordination_context::handoff_index(&scoped);
        let item = indexed["threads"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["id"] == child.thread)
            .unwrap();
        let recovered = reader
            .context(&caller, Some(&item["contextOmitted"]["read"]["params"]))
            .unwrap();
        assert!(
            recovered["threads"]
                .as_array()
                .unwrap()
                .iter()
                .any(|t| t["id"] == child.thread && t["error"] == diagnostic)
        );
        let child_state = snapshot(&env.panes.prompts.borrow().last().unwrap().text);
        assert!(
            child_state["threads"]
                .as_array()
                .unwrap()
                .iter()
                .any(|t| t["id"] == parent.thread)
        );
        env.storage
            .ask_question(
                &NewQuestion {
                    id: "cross-question".into(),
                    from: QuestionFrom::Thread(child.thread.clone()),
                    project: Some("p2".into()),
                    chain: "cross-question".into(),
                    digest: "cross-question".into(),
                    session_id: child.session,
                    text: "CROSS_PROJECT_DECISION".into(),
                    options: Vec::new(),
                    created_at: "2026-11-06T00:00:00Z".into(),
                },
                true,
                false,
            )
            .unwrap();
        env.storage
            .record_ask(&NewAsk {
                id: "cross-ask".into(),
                from: format!("thread:{}", child.thread),
                to: format!("thread:{}", parent.thread),
                chain: "cross-ask".into(),
                stack: Vec::new(),
                request: "CROSS_PROJECT_ASK".into(),
                session_id: parent.session.unwrap(),
                created_at: "2026-11-06T00:00:00Z".into(),
                deadline_at: "2099-01-01T00:00:00Z".into(),
            })
            .unwrap();
        let note = format!("{}.handoff.md", parent.dir);
        std::fs::write(&note, "x".repeat(64 * 1024 + 1)).unwrap();
        env.threads
            .handover(
                &Caller::Owner,
                Some(&json!({"id":parent.thread,"step":"CONTINUE"})),
            )
            .await
            .unwrap();
        let prompts = env.panes.prompts.borrow();
        let text = &prompts.last().unwrap().text;
        let state = snapshot(text);
        let contexts = contexts.borrow();
        let project_state = contexts.last().unwrap();
        for (key, id) in [
            ("threads", child.thread.as_str()),
            ("questions", "cross-question"),
        ] {
            assert!(
                project_state[key]
                    .as_array()
                    .unwrap()
                    .iter()
                    .all(|r| r["id"] != id)
            );
        }
        assert!(
            state["threads"]
                .as_array()
                .unwrap()
                .iter()
                .any(|t| t["id"] == child.thread)
        );
        let question = state["questions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|q| q["id"] == "cross-question")
            .unwrap();
        assert_eq!(question["text"], "CROSS_PROJECT_DECISION");
        assert!(question["shows"].is_string());
        assert!(
            state["asks"]
                .as_array()
                .unwrap()
                .iter()
                .any(|a| a["request"] == "CROSS_PROJECT_ASK")
        );
        assert!(text.contains("CONTINUE"));
        assert!(text.contains(&format!("read {note} in full")));
        assert_eq!(std::fs::metadata(note).unwrap().len(), 64 * 1024 + 1);
    });
}

#[test]
fn a_start_message_holds_the_arguments_only_for_who_may_decide_them() {
    use fleet::daemon::asks::{AsksOptions, create_asks};
    use fleet::peer::caller::Caller;
    use fleet::storage::db::{NewProposal, ProposalStatus};
    use std::rc::Rc;

    common::support::run(async {
        let env = support::setup_with(vec![support::project()], |deps| {
            let asks = create_asks(AsksOptions::new(
                Rc::clone(&deps.storage),
                deps.fleet.clone(),
            ));
            deps.context = Rc::new(move |project| {
                let mut state = asks.context(&Caller::Owner, Some(&json!({"project":project})))?;
                state["proposals"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!({"id":"pruned","summary":"PRUNED","args":{"body":"PRUNED"}}));
                Ok(state)
            });
        });
        env.session("other", "elsewhere", "web");
        let record = |id: &str, tool: &str, args: Value, summary: &str| {
            env.storage
                .record_proposal(&NewProposal {
                    id: id.into(),
                    agent: "web".into(),
                    project: Some("p1".into()),
                    chain: id.into(),
                    digest: id.into(),
                    session_id: "other".into(),
                    tool: tool.into(),
                    args,
                    summary: summary.into(),
                    preconditions: Vec::new(),
                    status: ProposalStatus::Pending,
                    created_at: "2026-11-06T00:00:00.000Z".into(),
                    expires_at: "2099-01-01T00:00:00.000Z".into(),
                    decision: None,
                })
                .unwrap();
        };
        record(
            "P1",
            "gh.comment",
            json!({"body":"HELD_BACK"}),
            "Say something",
        );
        record(
            "P2",
            "fleet.remember",
            json!({"scope":"shared","owner":"fleet","text":"PRIVATE_LINE"}),
            "remember for shared fleet: PRIVATE_LINE",
        );
        let last = || env.panes.prompts.borrow().last().unwrap().text.clone();
        let parent = env
            .threads
            .start(
                &Caller::Owner,
                Some(&support::params(&[("slug", json!("parent"))])),
            )
            .await
            .unwrap();
        let text = last();
        assert!(text.contains("HELD_BACK"));
        assert!(!text.contains("PRIVATE_LINE"));
        env.threads
            .start(
                &support::as_session(parent.session.as_deref().unwrap()),
                Some(&support::params(&[("slug", json!("child"))])),
            )
            .await
            .unwrap();
        let text = last();
        assert!(!text.contains("HELD_BACK"));
        assert!(!text.contains("PRIVATE_LINE"));
        assert!(!text.contains("PRUNED"));
        let state = snapshot(&text);
        let rows = state["proposals"].as_array().unwrap();
        assert_eq!(rows.len(), 2);
        assert!(rows.iter().all(|row| row["private"] == json!(true)));
        assert!(rows.iter().any(|row| row["summary"] == "Say something"));
        assert!(
            rows.iter()
                .any(|row| row["summary"] == "remember for shared fleet")
        );
    });
}
