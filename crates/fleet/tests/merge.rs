mod common;

use common::database::open_storage;
use common::gh::{FakeGh, fake_gh};
use common::support::run;
use common::temp_dir;
use fleet::daemon::prs::{
    MERGE_FIELDS, MERGE_PATHS, Prs, PrsDeps, create_prs, merge_refusal, merge_target,
};
use fleet::peer::caller::Caller;
use fleet::storage::db::Storage;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::rc::Rc;

const HEAD: &str = "abcdef0123456789abcdef0123456789abcdef01";
const URL: &str = "https://github.com/tonours/fleet/pull/7";

fn go(head: &str, verdict: &str) -> Value {
    json!({
        "author": { "login": "tonours-reviewer" },
        "commit": { "oid": head },
        "state": "COMMENTED",
        "body": format!("<!-- pr-reviewer:review:{head}:1 -->\n\n## {verdict} — `abcdef0`\n\nSafe to merge."),
    })
}

fn clean() -> Value {
    json!({
        "number": 7,
        "title": "feat(x): do y",
        "state": "OPEN",
        "isDraft": false,
        "headRefName": "feat/y",
        "isCrossRepository": false,
        "labels": [{ "name": "enhancement" }],
        "additions": 300,
        "deletions": 99,
        "statusCheckRollup": [
            { "__typename": "CheckRun", "workflowName": "ci", "name": "macos", "status": "COMPLETED", "conclusion": "SUCCESS" },
            { "__typename": "CheckRun", "name": "lint", "status": "COMPLETED", "conclusion": "SKIPPED" },
            { "__typename": "CheckRun", "name": "docs", "status": "COMPLETED", "conclusion": "NEUTRAL" },
            { "__typename": "StatusContext", "context": "ci/e2e", "state": "SUCCESS" },
        ],
        "reviews": [go(HEAD, "✅ GO with notes")],
        "headRefOid": HEAD,
    })
}

fn with(pointer: &str, value: Value) -> Value {
    let mut pr = clean();
    *pr.pointer_mut(pointer).expect("pointer") = value;
    pr
}

fn paths() -> Vec<String> {
    vec!["src/a.rs".to_string(), "docs/cli.md".to_string()]
}

fn refusal(pr: &Value) -> String {
    merge_refusal(pr, &paths()).expect("refused")
}

fn passes(pr: &Value) -> bool {
    merge_refusal(pr, &paths()).is_none()
}

fn reviews(entries: Vec<Value>) -> Value {
    with("/reviews", json!(entries))
}

#[test]
fn merges_only_an_open_ready_unheld_small_pr_with_green_ci_and_a_go_on_its_head() {
    assert!(passes(&clean()));
    assert!(passes(&with("/reviews/0", go(HEAD, "✅ GO"))));
    assert_eq!(refusal(&with("/state", json!("MERGED"))), "it is merged");
    assert_eq!(refusal(&with("/isDraft", json!(true))), "it is a draft");
    assert_eq!(refusal(&with("/isDraft", Value::Null)), "it is a draft");
    assert_eq!(
        refusal(&with("/labels/0/name", json!("Hold"))),
        "it has the hold label"
    );
    assert_eq!(
        refusal(&with("/deletions", json!(100))),
        "it changes 400 lines, 400 or more"
    );
    assert_eq!(
        refusal(&with("/additions", Value::Null)),
        "it changes 499 lines, 400 or more"
    );
    for path in [
        "docs/adr/0024-specialists.md",
        "claude/hooks/pre.sh",
        "crates/fleet/src/cli/hook.rs",
        "crates/fleet/src/daemon/fleet-guard.ts",
        "workflow/runtime/rtk-Guard.mjs",
        ".github/workflows/ci.yml",
        "app/.Claude/settings.json",
        ".pi/settings.json",
        "app/.mcp.json",
        "AGENTS.md",
        "docs/agents.md",
        "crates/fleet/CLAUDE.md",
        "scripts/check.sh",
        "skills/fleet/SKILL.md",
        "workflow/spec.md",
    ] {
        let mut touched = paths();
        touched.push(path.to_string());
        assert_eq!(
            merge_refusal(&clean(), &touched),
            Some(format!("it touches {path}, which fleet never merges"))
        );
    }
    for path in [
        "docs/adrift.md",
        "docs/workflows.md",
        "docs/claude.markdown",
        "src/skillset.rs",
        "src/github/mod.rs",
    ] {
        assert_eq!(merge_refusal(&clean(), &[path.to_string()]), None, "{path}");
    }
    for check in [
        json!({ "conclusion": "FAILURE" }),
        json!({ "status": "IN_PROGRESS", "conclusion": "" }),
        json!({ "state": "PENDING" }),
    ] {
        assert_eq!(
            refusal(&with("/statusCheckRollup/1", check)),
            "its CI is not green"
        );
    }
    assert_eq!(
        refusal(&with("/statusCheckRollup", json!([]))),
        "its CI is not green"
    );
    let full = vec![json!({ "workflowName": "ci", "conclusion": "SUCCESS" }); 100];
    assert_eq!(
        refusal(&with("/statusCheckRollup", json!(full))),
        "its CI is not green"
    );
    assert!(passes(&with("/statusCheckRollup", json!(full[..99]))));
    let no_go = "tonours-reviewer has not said GO on abcdef0";
    assert_eq!(refusal(&with("/reviews", json!([]))), no_go);
    assert_eq!(refusal(&with("/reviews/0", go(HEAD, "❌ NO-GO"))), no_go);
    let mut forged = go(HEAD, "✅ GO");
    forged["author"]["login"] = json!("mallory");
    assert_eq!(refusal(&with("/reviews/0", forged)), no_go);
    let older = "0123456789abcdef0123456789abcdef01234567";
    assert_eq!(refusal(&with("/reviews/0", go(older, "✅ GO"))), no_go);
    let mut moved = go(HEAD, "✅ GO");
    moved["commit"]["oid"] = json!(older);
    assert_eq!(refusal(&with("/reviews/0", moved)), no_go);
    let mut unmarked = go(HEAD, "✅ GO");
    unmarked["body"] = json!("## ✅ GO\n\nLooks good.");
    assert_eq!(refusal(&with("/reviews/0", unmarked)), no_go);
    let mut later = clean();
    later["reviews"]
        .as_array_mut()
        .expect("reviews")
        .push(go(HEAD, "❌ NO-GO"));
    assert_eq!(refusal(&later), no_go, "the latest verdict wins");
    assert!(passes(&reviews(vec![
        go(HEAD, "❌ NO-GO"),
        go(HEAD, "✅ GO")
    ])));
    let mut plain = go(HEAD, "✅ GO");
    plain["state"] = json!("CHANGES_REQUESTED");
    plain["body"] = json!("Please hold on.");
    assert_eq!(
        refusal(&reviews(vec![go(HEAD, "✅ GO"), plain])),
        no_go,
        "a later unmarked review supersedes the GO"
    );
    let mut dismissed = go(HEAD, "✅ GO");
    dismissed["state"] = json!("DISMISSED");
    assert_eq!(refusal(&reviews(vec![dismissed])), no_go);
    assert_eq!(refusal(&reviews(vec![go(HEAD, "✅ GOTCHA")])), no_go);
    let mut quoting = go(HEAD, "❌ NO-GO");
    quoting["body"] = json!(format!(
        "{}\n\n## ✅ GO next time",
        quoting["body"].as_str().expect("body")
    ));
    assert_eq!(refusal(&reviews(vec![quoting])), no_go);
    let mut elsewhere = go(older, "✅ GO");
    elsewhere["commit"]["oid"] = json!(HEAD);
    assert_eq!(refusal(&reviews(vec![elsewhere])), no_go);
    let mut prefixed = go(HEAD, "✅ GO");
    prefixed["body"] = json!(format!("Hi\n{}", prefixed["body"].as_str().expect("body")));
    assert_eq!(refusal(&reviews(vec![prefixed])), no_go);
    let mut crowd = vec![json!({ "author": { "login": "someone" } }); 99];
    crowd.push(go(HEAD, "✅ GO"));
    assert_eq!(refusal(&reviews(crowd.clone())), no_go);
    assert!(passes(&reviews(crowd[1..].to_vec())));
    assert_eq!(
        refusal(&with("/headRefOid", json!(""))),
        "tonours-reviewer has not said GO on "
    );
}

fn storage() -> (Rc<Storage>, tempfile::TempDir) {
    let dir = temp_dir();
    let storage = Rc::new(open_storage(dir.path().join("fleet.sqlite")).expect("open"));
    storage.set_specialists([
        ("generalist".to_string(), vec!["tonours/fleet".to_string()]),
        (
            "acmeco-backend".to_string(),
            vec!["acmecompany/api-node-sdk".to_string()],
        ),
    ]);
    let (run, _) = storage.begin_run(1).expect("run");
    for (id, agent) in [
        ("g1", "generalist"),
        ("b1", "acmeco-backend"),
        ("c1", fleet::daemon::exchange::INTERLOCUTOR),
    ] {
        storage
            .begin_session(id, run.id, "claude", None, Some(agent), None, None)
            .expect("session");
    }
    storage
        .begin_session(
            "c2",
            run.id,
            "claude",
            Some(&fleet::storage::db::PaneFields {
                agent_name: fleet::daemon::exchange::INTERLOCUTOR.to_string(),
                cwd: "/w".to_string(),
                thread: None,
            }),
            Some(fleet::daemon::exchange::INTERLOCUTOR),
            None,
            None,
        )
        .expect("chief pane");
    (storage, dir)
}

fn session(id: &str) -> Caller {
    Caller::Session {
        session_id: id.to_string(),
    }
}

fn target(storage: &Storage, caller: &Caller, pr: Value) -> Result<(String, i64), String> {
    merge_target(storage, caller, Some(&json!({ "pr": pr })))
        .map_err(|error| error.message().to_string())
}

#[test]
fn merges_only_for_the_owner_or_the_generalist_on_its_repos() {
    let (storage, _dir) = storage();
    let expected = Ok(("tonours/fleet".to_string(), 7));
    assert_eq!(target(&storage, &Caller::Owner, json!(URL)), expected);
    assert_eq!(
        target(
            &storage,
            &session("g1"),
            json!("https://github.com/Tonours/Fleet/pull/7")
        ),
        expected
    );
    for caller in ["b1", "c1", "c2"] {
        assert_eq!(
            target(&storage, &session(caller), json!(URL)),
            Err("merge refused: only the owner or generalist merges a PR".to_string())
        );
    }
    for caller in [Caller::Owner, session("g1")] {
        assert_eq!(
            target(
                &storage,
                &caller,
                json!("https://github.com/acmecompany/api-node-sdk/pull/7")
            ),
            Err(
                "merge refused: acmecompany/api-node-sdk is not one of generalist's repos"
                    .to_string()
            )
        );
    }
    for pr in [
        json!("7"),
        json!("https://example.com/o/r/pull/7"),
        json!(7),
    ] {
        assert!(target(&storage, &Caller::Owner, pr).is_err());
    }
    assert_eq!(
        merge_target(
            &storage,
            &Caller::Owner,
            Some(&json!({ "pr": URL, "force": true }))
        )
        .map_err(|error| error.message().to_string()),
        Err("merge takes only pr".to_string())
    );
}

fn prs(gh: &FakeGh, storage: &Rc<Storage>, lines: &Rc<RefCell<Vec<String>>>) -> Rc<Prs> {
    create_prs(PrsDeps {
        start_pinned: None,
        overview: None,
        feedback: Rc::new(|_| Ok(true)),
        storage: Rc::clone(storage),
        gh: gh.binary.to_string_lossy().into_owned(),
        git: "git".to_string(),
        repos: Vec::new(),
        start_thread: Rc::new(|_, _| Box::pin(async { Ok(String::new()) })),
        log: {
            let lines = Rc::clone(lines);
            Rc::new(move |line| lines.borrow_mut().push(line.to_string()))
        },
        on_fatal: Rc::new(|_| {}),
        poll_ms: None,
        now: None,
        recap: None,
        orgs: Vec::new(),
        council: fleet::config::schema::CouncilSkills::default(),
        notice: None,
    })
}

fn view(pr: &Value) -> Value {
    json!({
        "argv": ["pr", "view", "7", "--repo", "tonours/fleet", "--json", MERGE_FIELDS],
        "stdout": pr.to_string(),
    })
}

fn files(lines: &str) -> Value {
    json!({
        "argv": ["api", "repos/tonours/fleet/pulls/7/files", "--paginate", "--jq", MERGE_PATHS],
        "stdout": lines,
    })
}

#[test]
fn refuses_a_pr_whose_ci_ran_nothing() {
    let skipped = json!({ "workflowName": "ci", "name": "macos", "conclusion": "SKIPPED" });
    let neutral = json!({ "workflowName": "ci", "name": "docs", "conclusion": "NEUTRAL" });
    let reviewer =
        json!({ "workflowName": "", "name": "tonours-reviewer", "conclusion": "SUCCESS" });
    let app = json!({ "workflowName": "", "name": "Macroscope", "conclusion": "SUCCESS" });
    let status = json!({ "context": "load", "state": "SUCCESS" });
    for checks in [
        vec![&skipped],
        vec![&skipped, &neutral],
        vec![&skipped, &reviewer],
        vec![&skipped, &app],
        vec![&skipped, &status],
    ] {
        assert_eq!(
            refusal(&with("/statusCheckRollup", json!(checks))),
            "none of its CI checks ran",
            "{checks:?}"
        );
    }
    let ran = json!({ "workflowName": "ci", "name": "linux", "conclusion": "SUCCESS" });
    assert!(passes(&with(
        "/statusCheckRollup",
        json!([skipped, reviewer, ran])
    )));
}

#[test]
fn refuses_the_pr_of_an_open_order_to_the_owner_and_to_the_generalist() {
    run(async {
        let gh = fake_gh();
        let (storage, dir) = storage();
        let lines = Rc::new(RefCell::new(Vec::new()));
        let prs = prs(&gh, &storage, &lines);
        let database = dir.path().join("fleet.sqlite");
        common::orders::carry(&database, "o1", "t1", "/r/fleet", "feat/y");
        gh.set(&json!({ "routes": [view(&clean()), files("src/a.rs\n"), { "argv": ["pr", "merge"], "stdout": "" }] }));
        for caller in [Caller::Owner, session("g1")] {
            let (repo, number) = target(&storage, &caller, json!(URL)).expect("a merger");
            let error = prs.merge(&repo, number).await.expect_err("an order");
            assert_eq!(
                error.message(),
                "merge refused: tonours/fleet#7 carries order o1: see what is missing with `fleet order show o1`, then merge it on GitHub"
            );
        }
        assert!(gh.calls().iter().all(|call| call["argv"][1] != "merge"));
        gh.set(&json!({ "routes": [view(&with("/isCrossRepository", json!(true))), files("src/a.rs\n"), { "argv": ["pr", "merge"], "stdout": "" }] }));
        prs.merge("tonours/fleet", 7)
            .await
            .expect("a fork's branch");
        gh.set(&json!({ "routes": [view(&clean()), files("src/a.rs\n"), { "argv": ["pr", "merge"], "stdout": "" }] }));
        common::orders::close(&database, "o1");
        prs.merge("tonours/fleet", 7)
            .await
            .expect("no order holds it");
    });
}

#[test]
fn refuses_a_pr_on_the_branch_the_agent_of_an_order_just_switched_to() {
    run(async {
        let gh = fake_gh();
        let (storage, dir) = storage();
        let prs = prs(&gh, &storage, &Rc::new(RefCell::new(Vec::new())));
        let tree = temp_dir();
        let git = |args: &[&str]| {
            let mut command = std::process::Command::new("git");
            command.arg("-C").arg(tree.path()).args(args);
            assert!(command.status().expect("git").success());
        };
        git(&["init", "--quiet", "--initial-branch", "feat/first"]);
        storage
            .record_thread(&fleet::storage::db::NewThread {
                id: "t1".into(),
                project: "p1".into(),
                slug: "y".into(),
                repo: Some("/r/fleet".into()),
                dir: tree.path().to_string_lossy().into_owned(),
                task: "t".into(),
                created_by: "owner".into(),
                kind: None,
                parent: None,
                model: None,
                effort: None,
                harness: None,
                profile: None,
                done_when: None,
            })
            .expect("thread");
        common::orders::carry(
            &dir.path().join("fleet.sqlite"),
            "o1",
            "t1",
            "/r/fleet",
            "feat/first",
        );
        gh.set(&json!({ "routes": [view(&clean()), files("src/a.rs\n"), { "argv": ["pr", "merge"], "stdout": "" }] }));
        git(&["symbolic-ref", "HEAD", "refs/heads/feat/y"]);
        let error = prs.merge("tonours/fleet", 7).await.expect_err("an order");
        assert!(error.message().contains("carries order o1"));
        // Once seen, the branch stays the order's.
        git(&["symbolic-ref", "HEAD", "refs/heads/feat/first"]);
        prs.merge("tonours/fleet", 7).await.expect_err("still");
    });
}

#[test]
fn squash_merges_the_checked_head_and_nothing_it_refuses() {
    run(async {
        let gh = fake_gh();
        let (storage, _dir) = storage();
        let lines = Rc::new(RefCell::new(Vec::new()));
        let prs = prs(&gh, &storage, &lines);
        gh.set(&json!({ "routes": [view(&clean()), files("scripts/pre.sh\nhooks/pre.sh\nsrc/a.rs\n")] }));
        assert_eq!(
            prs.merge("tonours/fleet", 7)
                .await
                .map_err(|error| error.message().to_string()),
            Err("merge refused: tonours/fleet#7: it touches scripts/pre.sh, which fleet never merges".to_string())
        );
        let unchecked = with(
            "/statusCheckRollup",
            json!([{ "name": "lint", "conclusion": "SKIPPED" }]),
        );
        gh.set(&json!({ "routes": [view(&unchecked), files("src/a.rs\n")] }));
        assert_eq!(
            prs.merge("tonours/fleet", 7)
                .await
                .map_err(|error| error.message().to_string()),
            Err("merge refused: tonours/fleet#7: none of its CI checks ran".to_string())
        );
        gh.set(&json!({ "routes": [view(&with("/labels/0/name", json!("hold"))), files("src/a.rs\n")] }));
        assert_eq!(
            prs.merge("tonours/fleet", 7)
                .await
                .map_err(|error| error.message().to_string()),
            Err("merge refused: tonours/fleet#7: it has the hold label".to_string())
        );
        let merge = json!([
            "pr",
            "merge",
            "7",
            "--repo",
            "tonours/fleet",
            "--squash",
            "--delete-branch",
            "--match-head-commit",
            HEAD,
            "--subject",
            "feat(x): do y (#7)",
            "--body",
            ""
        ]);
        assert!(gh.calls().iter().all(|call| call["argv"] != merge));
        gh.set(&json!({ "routes": [view(&clean()), files("src/a.rs\n"), { "argv": ["pr", "merge"], "stdout": "" }] }));
        assert_eq!(
            prs.merge("tonours/fleet", 7).await.expect("merged"),
            json!({ "repo": "tonours/fleet", "number": 7, "head": HEAD })
        );
        assert!(gh.calls().iter().any(|call| call["argv"] == merge));
        assert_eq!(
            lines.borrow().last().map(String::as_str),
            Some("merged tonours/fleet#7 at abcdef0")
        );
    });
}
