mod common;

use common::database::open_storage;
use common::temp_dir;
use fleet::daemon::pr_overview::{Announced, Group, PrRead, classify, coverage, overview_json};
use fleet::daemon::prs::{SeenPr, parse_search};
use fleet::storage::db::{
    NewThread, Storage, TechPrMessage, TechPrScan, ThreadFields, ThreadState,
};
use fleet::time::iso_string;
use serde_json::{Value, json};
use std::collections::HashSet;

const NOW: i64 = 1_792_000_000_000;
const DAY: i64 = 24 * 60 * 60_000;
const OWNER: &str = "tonours";
const REPO_DIR: &str = "/repos/r";

/// One open PR of the owner as GitHub's GraphQL search answers it: green, mergeable, clean,
/// no review rule, writable, opened two days ago.
fn node(number: i64) -> Value {
    json!({
        "number": number,
        "url": format!("https://github.com/o/r/pull/{number}"),
        "title": format!("Fix {number}"),
        "isDraft": false,
        "mergeable": "MERGEABLE",
        "createdAt": iso_string(NOW - 2 * DAY),
        "mergeStateStatus": "CLEAN",
        "reviewDecision": null,
        "isCrossRepository": false,
        "author": { "login": OWNER },
        "headRefName": format!("fix-{number}"),
        "headRefOid": "a".repeat(40),
        "repository": { "nameWithOwner": "o/r", "viewerPermission": "WRITE" },
        "commits": { "nodes": [{ "commit": { "statusCheckRollup": {
            "state": "SUCCESS",
            "contexts": { "nodes": [] },
        } } }] },
        "reviews": { "nodes": [] },
        "latestOpinionatedReviews": { "nodes": [], "pageInfo": { "hasNextPage": false } },
        "reviewThreads": { "nodes": [], "pageInfo": { "hasNextPage": false } },
        "comments": { "nodes": [] },
    })
}

fn parsed(nodes: &[Value]) -> Vec<SeenPr> {
    let text = json!({
        "data": {
            "viewer": { "login": OWNER },
            "search": {
                "issueCount": nodes.len(),
                "pageInfo": { "hasNextPage": false, "endCursor": null },
                "nodes": nodes,
            },
        },
    })
    .to_string();
    parse_search(&text).expect("parse").prs
}

fn one(node: Value) -> SeenPr {
    parsed(&[node]).remove(0)
}

fn set(node: &mut Value, pointer: &str, value: Value) {
    *node.pointer_mut(pointer).expect(pointer) = value;
}

fn rollup(node: &mut Value, state: &str) {
    set(
        node,
        "/commits/nodes/0/commit/statusCheckRollup/state",
        json!(state),
    );
}

fn failing(node: &mut Value) {
    rollup(node, "FAILURE");
    set(
        node,
        "/commits/nodes/0/commit/statusCheckRollup/contexts/nodes",
        json!([
            { "__typename": "CheckRun", "name": "lint", "conclusion": "FAILURE" },
            { "__typename": "CheckRun", "name": "test", "conclusion": "FAILURE" },
            { "__typename": "CheckRun", "name": "build", "conclusion": "SUCCESS" },
        ]),
    );
}

fn opinion(node: &mut Value, state: &str, at: i64) {
    set(
        node,
        "/latestOpinionatedReviews/nodes",
        json!([{
            "id": "R1", "state": state, "submittedAt": iso_string(at),
            "commit": { "oid": "a".repeat(40) }, "authorAssociation": "MEMBER",
            "author": { "__typename": "User", "login": "colleague" },
        }]),
    );
}

fn changes_requested(node: &mut Value) {
    opinion(node, "CHANGES_REQUESTED", NOW - DAY);
}

fn approved(node: &mut Value, at: i64) {
    set(node, "/reviewDecision", json!("APPROVED"));
    opinion(node, "APPROVED", at);
}

fn open_thread(node: &mut Value) {
    set(
        node,
        "/reviewThreads/nodes",
        json!([{ "isResolved": false, "comments": { "pageInfo": { "hasNextPage": false }, "nodes": [{
            "id": "C1", "url": "https://github.com/o/r/pull/1#C1", "body": "rename this",
            "pullRequestReview": { "id": "R2" }, "author": { "__typename": "User", "login": "colleague" },
        }] } }]),
    );
}

fn known(prs: &[(&str, i64)]) -> HashSet<(String, i64)> {
    prs.iter()
        .map(|(repo, number)| ((*repo).to_string(), *number))
        .collect()
}

fn group(node: Value, announced: Announced<'_>) -> (Group, String) {
    let classed = classify(&one(node), announced, NOW);
    (classed.group, classed.fact)
}

fn off(node: Value) -> (Group, String) {
    group(node, Announced::Off)
}

fn waiting(fact: &str) -> (Group, String) {
    (Group::Waiting, fact.to_string())
}

#[test]
fn reads_the_merge_fields_and_defaults_what_github_leaves_out() {
    let mut full = node(1);
    set(&mut full, "/mergeable", json!("CONFLICTING"));
    set(&mut full, "/mergeStateStatus", json!("DIRTY"));
    set(&mut full, "/reviewDecision", json!("REVIEW_REQUIRED"));
    set(&mut full, "/repository/viewerPermission", json!("ADMIN"));
    let pr = one(full);
    assert_eq!(pr.mergeable, "CONFLICTING");
    assert_eq!(pr.merge_state, "DIRTY");
    assert_eq!(pr.review_decision.as_deref(), Some("REVIEW_REQUIRED"));
    assert!(pr.writable);
    assert_eq!(pr.created_at, Some(NOW - 2 * DAY));
    let mut bare = node(2);
    for key in [
        "mergeable",
        "mergeStateStatus",
        "reviewDecision",
        "createdAt",
    ] {
        bare.as_object_mut().unwrap().remove(key);
    }
    bare["repository"] = json!({ "nameWithOwner": "o/r" });
    let pr = one(bare);
    assert_eq!(pr.mergeable, "MERGEABLE");
    assert_eq!(pr.merge_state, "UNKNOWN");
    assert_eq!(pr.review_decision, None);
    assert!(!pr.writable);
    assert_eq!(pr.created_at, None);
    for (permission, writable) in [
        ("MAINTAIN", true),
        ("WRITE", true),
        ("TRIAGE", false),
        ("READ", false),
    ] {
        let mut pr = node(3);
        set(&mut pr, "/repository/viewerPermission", json!(permission));
        assert_eq!(one(pr).writable, writable, "{permission}");
    }
}

#[test]
fn a_draft_waits_in_progress_before_any_other_rule() {
    let mut pr = node(1);
    set(&mut pr, "/isDraft", json!(true));
    set(&mut pr, "/mergeable", json!("CONFLICTING"));
    failing(&mut pr);
    changes_requested(&mut pr);
    assert_eq!(off(pr), (Group::Progress, "Draft".to_string()));
}

#[test]
fn failed_checks_conflicts_and_a_behind_branch_are_blocked_before_feedback() {
    let mut red = node(1);
    failing(&mut red);
    changes_requested(&mut red);
    assert_eq!(
        off(red),
        (Group::Blocked, "Checks failed: lint +1".to_string())
    );
    let mut conflict = node(2);
    set(&mut conflict, "/mergeable", json!("CONFLICTING"));
    set(&mut conflict, "/mergeStateStatus", json!("DIRTY"));
    set(&mut conflict, "/reviewDecision", json!("REVIEW_REQUIRED"));
    assert_eq!(
        off(conflict),
        (Group::Blocked, "Conflicts with base".to_string())
    );
    let mut behind = node(3);
    set(&mut behind, "/mergeStateStatus", json!("BEHIND"));
    assert_eq!(off(behind), (Group::Blocked, "Behind base".to_string()));
}

#[test]
fn review_feedback_comes_before_running_checks() {
    let mut asked = node(1);
    changes_requested(&mut asked);
    rollup(&mut asked, "PENDING");
    assert_eq!(
        off(asked),
        (Group::Feedback, "Changes requested".to_string())
    );
    let mut thread = node(2);
    open_thread(&mut thread);
    assert_eq!(
        off(thread),
        (Group::Feedback, "1 open review thread".to_string())
    );
    let mut decided = node(4);
    set(&mut decided, "/reviewDecision", json!("CHANGES_REQUESTED"));
    set(&mut decided, "/mergeStateStatus", json!("BLOCKED"));
    assert_eq!(
        off(decided),
        (Group::Feedback, "Changes requested".to_string())
    );
    let mut two = node(3);
    open_thread(&mut two);
    let first = two["reviewThreads"]["nodes"][0].clone();
    set(
        &mut two,
        "/reviewThreads/nodes",
        json!([first.clone(), first]),
    );
    assert_eq!(
        off(two),
        (Group::Feedback, "2 open review threads".to_string())
    );
}

/// An unresolved thread the owner opened: no open thread, but a colleague's reply, or a page
/// of replies not read, is still feedback.
fn owner_thread(more: bool, replies: Value) -> Value {
    let mut comments = vec![json!({
        "id": "C1", "url": "https://github.com/o/r/pull/1#C1", "body": "why this?",
        "pullRequestReview": { "id": "R1" }, "author": { "__typename": "User", "login": OWNER },
    })];
    comments.extend(replies.as_array().cloned().unwrap_or_default());
    json!([{ "isResolved": false, "comments": {
        "pageInfo": { "hasNextPage": more }, "nodes": comments,
    } }])
}

#[test]
fn an_inline_reply_or_an_unread_page_is_feedback() {
    let reply = json!([{
        "id": "C2", "url": "https://github.com/o/r/pull/1#C2", "body": "because",
        "pullRequestReview": { "id": "R2" }, "author": { "__typename": "User", "login": "colleague" },
    }]);
    let mut replied = node(1);
    set(
        &mut replied,
        "/reviewThreads/nodes",
        owner_thread(false, reply),
    );
    assert_eq!(
        off(replied),
        (Group::Feedback, "New inline comments".to_string())
    );
    let mut unread = node(2);
    set(
        &mut unread,
        "/reviewThreads/nodes",
        owner_thread(true, json!([])),
    );
    assert_eq!(
        off(unread),
        (Group::Feedback, "New inline comments".to_string())
    );
    let mut quiet = node(3);
    set(
        &mut quiet,
        "/reviewThreads/nodes",
        owner_thread(false, json!([])),
    );
    assert_eq!(off(quiet).0, Group::Merge);
}

#[test]
fn running_checks_wait_in_progress() {
    for state in ["PENDING", "EXPECTED"] {
        let mut pr = node(1);
        rollup(&mut pr, state);
        assert_eq!(off(pr), (Group::Progress, "Checks running".to_string()));
    }
}

#[test]
fn merge_takes_a_clean_or_hooked_state_with_write_permission_only() {
    assert_eq!(
        off(node(1)),
        (Group::Merge, "No review required".to_string())
    );
    let mut hooks = node(2);
    set(&mut hooks, "/mergeStateStatus", json!("HAS_HOOKS"));
    assert_eq!(off(hooks).0, Group::Merge);
    let mut ok = node(3);
    approved(&mut ok, NOW - DAY);
    assert_eq!(off(ok), (Group::Merge, "Approved".to_string()));
    let mut unchecked = node(4);
    set(
        &mut unchecked,
        "/commits/nodes/0/commit/statusCheckRollup",
        Value::Null,
    );
    assert_eq!(
        off(unchecked),
        (Group::Merge, "No review required · no checks".to_string())
    );
    let mut reader = node(5);
    set(&mut reader, "/repository/viewerPermission", json!("READ"));
    assert_eq!(off(reader), waiting("No write access"));
    for state in ["BLOCKED", "UNSTABLE", "UNKNOWN", "DRAFT"] {
        let mut pr = node(6);
        set(&mut pr, "/mergeStateStatus", json!(state));
        assert_ne!(off(pr).0, Group::Merge, "{state}");
    }
}

#[test]
fn an_approved_pr_github_still_blocks_waits_on_branch_rules() {
    let mut pr = node(1);
    approved(&mut pr, NOW - DAY);
    set(&mut pr, "/mergeStateStatus", json!("BLOCKED"));
    assert_eq!(off(pr), waiting("Approved · blocked by branch rules"));
    let mut required = node(2);
    set(&mut required, "/mergeStateStatus", json!("BLOCKED"));
    set(&mut required, "/reviewDecision", json!("REVIEW_REQUIRED"));
    assert_eq!(off(required), waiting("Review required"));
    let mut running = node(3);
    approved(&mut running, NOW - DAY);
    set(&mut running, "/mergeStateStatus", json!("BLOCKED"));
    rollup(&mut running, "PENDING");
    assert_eq!(
        off(running),
        (Group::Progress, "Checks running".to_string())
    );
}

#[test]
fn an_unchecked_channel_leaves_a_clean_pr_to_merge() {
    assert_eq!(group(node(1), Announced::Unchecked).0, Group::Merge);
}

#[test]
fn announce_takes_a_green_mergeable_pr_the_channel_does_not_link() {
    let mut pr = node(1);
    set(&mut pr, "/mergeStateStatus", json!("BLOCKED"));
    set(&mut pr, "/reviewDecision", json!("REVIEW_REQUIRED"));
    let none = known(&[]);
    assert_eq!(
        group(pr.clone(), Announced::Known(&none)),
        (Group::Announce, "Green · not announced".to_string())
    );
    let linked = known(&[("o/r", 1)]);
    assert_eq!(
        group(pr.clone(), Announced::Known(&linked)),
        waiting("Review required")
    );
    let mut approved_but_blocked = pr.clone();
    approved(&mut approved_but_blocked, NOW - DAY);
    assert_eq!(
        group(approved_but_blocked, Announced::Known(&none)).0,
        Group::Announce
    );
    let mut computing = pr;
    set(&mut computing, "/mergeable", json!("UNKNOWN"));
    assert_eq!(group(computing, Announced::Known(&none)).0, Group::Waiting);
    let clean_unannounced = node(2);
    assert_eq!(
        group(clean_unannounced, Announced::Known(&none)).0,
        Group::Merge
    );
}

#[test]
fn an_unchecked_channel_or_an_old_pr_is_never_to_announce() {
    let mut pr = node(1);
    set(&mut pr, "/mergeStateStatus", json!("BLOCKED"));
    assert_eq!(
        group(pr.clone(), Announced::Unchecked),
        waiting("Green · announcement not checked")
    );
    let none = known(&[]);
    let mut old = pr.clone();
    set(&mut old, "/createdAt", json!(iso_string(NOW - 31 * DAY)));
    assert_eq!(
        group(old, Announced::Known(&none)),
        waiting("Green · announcement not checked")
    );
    let mut undated = pr;
    undated.as_object_mut().unwrap().remove("createdAt");
    assert_eq!(group(undated, Announced::Known(&none)).0, Group::Waiting);
}

fn scan(channel: &str, oldest_ms: i64, latest_ms: i64) -> TechPrScan {
    let stamp = |ms: i64| format!("{}.000100", ms / 1000);
    TechPrScan {
        channel: channel.to_string(),
        oldest: stamp(oldest_ms),
        latest: stamp(latest_ms),
        cursor: String::new(),
        next_at: 0,
    }
}

#[test]
fn the_pr_of_an_order_is_not_to_merge() {
    let rig = rig();
    let mut node = node(7);
    node["headRefName"] = json!("feat/y");
    let shown = || rig.view(&read(std::slice::from_ref(&node), 1), None);
    assert_eq!(items(&shown(), "merge").len(), 1);
    let database = rig._dir.path().join("fleet.sqlite");
    common::orders::carry(&database, "o1", "t1", REPO_DIR, "feat/y");
    let held = shown();
    assert!(items(&held, "merge").is_empty());
    assert_eq!(
        items(&held, "progress")[0]["fact"],
        "Order o1 says when it may ship"
    );
}

#[test]
fn trusts_only_a_finished_scan_started_within_two_polls() {
    assert!(!coverage(None, NOW));
    assert!(coverage(Some(&scan("C1", NOW - 60_000, NOW - 60_000)), NOW));
    assert!(!coverage(Some(&scan("C1", NOW - DAY, NOW - 60_000)), NOW));
    assert!(!coverage(
        Some(&scan("C1", NOW - 5 * 60_000, NOW - 5 * 60_000)),
        NOW
    ));
    let mut garbled = scan("C1", NOW, NOW);
    garbled.oldest = "x".to_string();
    garbled.latest = "x".to_string();
    assert!(!coverage(Some(&garbled), NOW));
}

struct Rig {
    storage: Storage,
    _dir: tempfile::TempDir,
}

fn rig() -> Rig {
    let dir = temp_dir();
    let storage = open_storage(dir.path().join("fleet.sqlite")).expect("open");
    Rig { storage, _dir: dir }
}

impl Rig {
    fn thread_in(&self, repo: &str, id: &str, branch: &str, state: ThreadState) {
        self.thread_in_project("p1", repo, id, branch, state);
    }
    fn thread_in_project(
        &self,
        project: &str,
        repo: &str,
        id: &str,
        branch: &str,
        state: ThreadState,
    ) {
        self.storage
            .record_thread(&NewThread {
                id: id.to_string(),
                project: project.to_string(),
                slug: format!("s-{id}"),
                repo: Some(repo.to_string()),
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
        self.storage
            .prepare_thread(id, Some((branch, "origin/main")))
            .expect("prepare");
        self.state(id, state);
    }

    fn thread(&self, id: &str, branch: &str, state: ThreadState) {
        self.thread_in(REPO_DIR, id, branch, state);
    }

    fn state(&self, id: &str, state: ThreadState) {
        self.storage
            .set_thread_state(id, state, &ThreadFields::default())
            .expect("state");
    }

    fn view(&self, read: &PrRead, channel: Option<&str>) -> Value {
        overview_json(
            &self.storage,
            read,
            &[
                ("p1".into(), REPO_DIR.into()),
                ("p2".into(), "/repos/other".into()),
            ],
            channel,
            NOW,
        )
        .expect("overview")
    }

    fn scanned(&self, scan: &TechPrScan, messages: &[TechPrMessage]) {
        self.storage
            .save_tech_pr_page(scan, messages)
            .expect("scan");
    }
}

fn read(nodes: &[Value], total: i64) -> PrRead {
    PrRead {
        read_at: NOW - 60_000,
        total,
        prs: parsed(nodes),
        requests: None,
        watched: vec![("o/r".to_string(), REPO_DIR.to_string())],
    }
}

fn items<'a>(view: &'a Value, key: &str) -> &'a [Value] {
    view["groups"]
        .as_array()
        .unwrap()
        .iter()
        .find(|group| group["key"] == key)
        .unwrap()["items"]
        .as_array()
        .unwrap()
}

fn column<'a>(view: &'a Value, field: &str) -> Vec<&'a str> {
    view["groups"]
        .as_array()
        .unwrap()
        .iter()
        .map(|group| group[field].as_str().unwrap())
        .collect()
}

#[test]
fn lists_the_six_groups_in_order_with_counts_and_for_you() {
    let rig = rig();
    let mut red = node(1);
    failing(&mut red);
    let mut asked = node(2);
    changes_requested(&mut asked);
    let mut draft = node(3);
    set(&mut draft, "/isDraft", json!(true));
    let mut blocked = node(4);
    set(&mut blocked, "/mergeStateStatus", json!("BLOCKED"));
    set(&mut blocked, "/reviewDecision", json!("REVIEW_REQUIRED"));
    let view = rig.view(&read(&[red, asked, draft, blocked, node(5)], 40), None);
    assert_eq!(
        column(&view, "key"),
        [
            "merge", "feedback", "blocked", "announce", "waiting", "progress"
        ]
    );
    assert_eq!(
        column(&view, "title"),
        [
            "To merge",
            "Feedback",
            "CI / conflicts",
            "To announce",
            "Waiting for review",
            "Drafts and running checks"
        ]
    );
    assert_eq!(view["readAt"], iso_string(NOW - 60_000));
    assert_eq!(view["total"], 40);
    assert_eq!(view["read"], 5);
    let to_merge_and_unhandled = 3;
    assert_eq!(view["forYou"], to_merge_and_unhandled);
    assert_eq!(view["groups"][5]["count"], 1);
    assert_eq!(items(&view, "progress").len(), 1);
    assert_eq!(items(&view, "waiting")[0]["number"], 4);
    let row = &items(&view, "merge")[0];
    assert_eq!(row["repo"], "o/r");
    assert_eq!(row["url"], "https://github.com/o/r/pull/5");
    assert_eq!(row["title"], "Fix 5");
    assert_eq!(row["fact"], "No review required");
    assert_eq!(row["since"], iso_string(NOW - 2 * DAY));
    assert_eq!(row["sinceKind"], "opened");
    assert_eq!(row["thread"], Value::Null);
    assert_eq!(row["forYou"], true);
    for group in view["groups"].as_array().unwrap() {
        let flagged = group["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|row| row["forYou"] == true)
            .count();
        assert_eq!(group["forYou"], flagged, "{}", group["key"]);
    }
}

#[test]
fn sorts_oldest_first_and_dates_a_merge_row_by_its_approval() {
    let rig = rig();
    let mut young = node(1);
    set(&mut young, "/createdAt", json!(iso_string(NOW - DAY)));
    let mut old = node(2);
    set(&mut old, "/createdAt", json!(iso_string(NOW - 9 * DAY)));
    let mut undated = node(3);
    undated.as_object_mut().unwrap().remove("createdAt");
    let mut ok = node(4);
    approved(&mut ok, NOW - 3 * 60 * 60_000);
    let view = rig.view(&read(&[young, undated, old, ok], 4), None);
    let order: Vec<i64> = items(&view, "merge")
        .iter()
        .map(|row| row["number"].as_i64().unwrap())
        .collect();
    assert_eq!(order, [2, 1, 4, 3]);
    let row = |number: i64| {
        items(&view, "merge")
            .iter()
            .find(|row| row["number"] == number)
            .unwrap()
            .clone()
    };
    assert_eq!(row(4)["sinceKind"], "approved");
    assert_eq!(row(4)["since"], iso_string(NOW - 3 * 60 * 60_000));
    assert_eq!(row(3)["since"], Value::Null);
}

#[test]
fn joins_the_live_thread_on_the_branch_at_each_snapshot() {
    let rig = rig();
    let mut red = node(7);
    failing(&mut red);
    let pass = read(&[red], 1);
    let thread = |view: &Value| items(view, "blocked")[0]["thread"].clone();
    let unhandled = rig.view(&pass, None);
    assert_eq!(thread(&unhandled), Value::Null);
    assert_eq!(unhandled["forYou"], 1);
    assert_eq!(items(&unhandled, "blocked")[0]["forYou"], true);
    rig.thread("T1", "fix-7", ThreadState::Working);
    let created = rig.view(&pass, None);
    assert_eq!(
        thread(&created),
        json!({ "slug": "s-T1", "state": "working" })
    );
    assert_eq!(created["forYou"], 0);
    assert_eq!(items(&created, "blocked")[0]["forYou"], false);
    rig.storage
        .set_thread_pr(
            "T1",
            Some(&fleet::storage::db::ThreadPr {
                number: 8,
                url: "https://github.com/o/r/pull/8".into(),
                state: fleet::storage::db::PrState::Open,
                waiting: None,
            }),
        )
        .unwrap();
    let other = rig.view(&pass, None);
    assert_eq!(thread(&other), Value::Null);
    assert_eq!(other["forYou"], 1);
    rig.state("T1", ThreadState::Resolved);
    rig.thread("T2", "fix-7", ThreadState::Sleeping);
    assert_eq!(
        thread(&rig.view(&pass, None)),
        json!({ "slug": "s-T2", "state": "sleeping" })
    );
    rig.state("T2", ThreadState::Failed);
    assert_eq!(thread(&rig.view(&pass, None)), Value::Null);
    rig.thread_in("/repos/other", "T3", "fix-7", ThreadState::Working);
    assert_eq!(thread(&rig.view(&pass, None)), Value::Null);
    rig.thread("T4", "fix-7", ThreadState::Working);
    let mut fork = node(7);
    failing(&mut fork);
    set(&mut fork, "/isCrossRepository", json!(true));
    let forked = rig.view(&read(&[fork], 1), None);
    assert_eq!(thread(&forked), Value::Null);
    assert_eq!(forked["forYou"], 1);
}

fn announcement(prs: &[(&str, i64)]) -> TechPrMessage {
    TechPrMessage {
        channel: "C1".to_string(),
        ts: format!("{}.000200", (NOW - DAY) / 1000),
        prs: prs
            .iter()
            .map(|(repo, number)| ((*repo).to_string(), *number))
            .collect(),
    }
}

#[test]
fn reads_the_channel_coverage_at_snapshot_time() {
    let rig = rig();
    let mut pr = node(1);
    set(&mut pr, "/mergeStateStatus", json!("BLOCKED"));
    let pass = read(&[pr], 1);
    let fact = |channel: Option<&str>| {
        let view = rig.view(&pass, channel);
        view["groups"]
            .as_array()
            .unwrap()
            .iter()
            .find(|group| group["count"] == 1)
            .map(|group| {
                (
                    group["key"].as_str().unwrap().to_string(),
                    group["items"][0]["fact"].as_str().unwrap().to_string(),
                )
            })
            .unwrap()
    };
    let unchecked = (
        "waiting".to_string(),
        "Green · announcement not checked".to_string(),
    );
    let to_announce = ("announce".to_string(), "Green · not announced".to_string());
    assert_eq!(fact(None).0, "waiting");
    assert_eq!(fact(Some("C1")), unchecked);
    assert_eq!(rig.view(&pass, Some("C1"))["forYou"], 0);
    rig.scanned(&scan("C1", NOW - DAY, NOW - 60_000), &[]);
    assert_eq!(fact(Some("C1")), unchecked);
    rig.scanned(&scan("C1", NOW - 60_000, NOW - 60_000), &[]);
    assert_eq!(fact(Some("C1")), to_announce);
    assert_eq!(rig.view(&pass, Some("C1"))["forYou"], 1);
    assert_eq!(fact(Some("C2")), unchecked);
    rig.scanned(
        &scan("C1", NOW - 60_000, NOW - 60_000),
        &[announcement(&[("o/r", 1)])],
    );
    assert_eq!(fact(Some("C1")).0, "waiting");
    assert_ne!(fact(Some("C1")), unchecked);
    rig.scanned(&scan("C1", NOW - 10 * 60_000, NOW - 10 * 60_000), &[]);
    assert_eq!(fact(Some("C1")), unchecked);
}

#[test]
fn owner_tracks_an_unhandled_specialist_pr_once_after_its_tick() {
    use fleet::storage::db::{EventChanges, EventKind, NewEvent, NewTick, TickItems, TickOutcome};
    let rig = rig();
    let mut pr = node(7);
    failing(&mut pr);
    let mut pass = read(&[pr], 1);
    pass.watched.push(("o/other".into(), "/repos/other".into()));
    let at = iso_string(NOW);
    let mut events = vec![];
    for kind in [EventKind::Red, EventKind::Feedback] {
        let mut added = rig.storage.apply_events(&EventChanges {
            events: vec![NewEvent { kind, subject: "o/r#7".into(), thread: None,
                body: json!({"repo":"o/r","number":7,"branch":"fix-7","head":"a".repeat(40),"items":[{"text":"private review body"}]}) }],
            ..Default::default()
        }, &at).unwrap();
        events.append(&mut added);
    }
    let tick = NewTick {
        id: "tick-7".into(),
        agent: "backend".into(),
        trigger: "events".into(),
        slot: at.clone(),
        admitted_at: at.clone(),
    };
    rig.storage
        .admit_event_tick(
            &tick,
            &TickItems {
                events: vec![events[0].clone()],
                ..Default::default()
            },
        )
        .unwrap();
    let fact = || {
        items(&rig.view(&pass, None), "blocked")[0]["fact"]
            .as_str()
            .unwrap()
            .to_string()
    };
    assert!(!fact().contains("no follow-up observed"));
    rig.storage
        .end_tick(&tick.id, TickOutcome::Ok, None, &at)
        .unwrap();
    let second = NewTick {
        id: "feedback-tick".into(),
        ..tick.clone()
    };
    rig.storage
        .admit_event_tick(
            &second,
            &TickItems {
                events: vec![events[1].clone()],
                ..Default::default()
            },
        )
        .unwrap();
    assert!(
        fact().contains("tick unfinished"),
        "both ticks must have ended: {}",
        fact()
    );
    rig.storage
        .close_event(&events[1], "checks recovered", &at)
        .unwrap();
    rig.storage.prune(&iso_string(NOW + 40 * DAY)).unwrap();
    assert!(
        rig.storage.event(&events[1]).unwrap().is_some(),
        "retain the delivery until the tick ends"
    );
    assert!(
        fact().contains("tick unfinished"),
        "the specialist is still running"
    );
    let raw = rusqlite::Connection::open(rig._dir.path().join("fleet.sqlite")).unwrap();
    raw.execute("UPDATE owner_events SET tick=NULL WHERE id=?", [&events[0]])
        .unwrap();
    assert!(
        fact().contains("tick unfinished"),
        "a closed sibling still covers new unassigned feedback"
    );
    assert_eq!(rig.view(&pass, None)["forYou"], 0);
    raw.execute(
        "UPDATE owner_events SET tick=? WHERE id=?",
        [&tick.id, &events[0]],
    )
    .unwrap();
    rig.storage
        .end_tick(&second.id, TickOutcome::Error, None, &at)
        .unwrap();
    let missed = fact();
    let mut draft = pass.clone();
    draft.prs[0].draft = true;
    let draft = rig.view(&draft, None);
    assert_eq!(draft["forYou"], 1);
    assert!(
        items(&draft, "blocked")[0]["fact"]
            .as_str()
            .unwrap()
            .contains("no follow-up observed")
    );
    assert_eq!(
        missed.matches("no follow-up observed").count(),
        1,
        "{missed}"
    );
    assert!(!missed.contains("private review body"));
    assert!(!missed.contains("Slack"));
    use fleet::storage::db::{NewSlackPost, SlackKind};
    rig.storage
        .insert_slack_post(&NewSlackPost {
            channel: "D1".into(),
            ts: "100.000001".into(),
            kind: SlackKind::Event,
            item: events[0].clone(),
            thread: None,
            generation: String::new(),
            posted_at: at.clone(),
        })
        .unwrap();
    let missed = fact();
    assert!(missed.contains("see the PR event in Slack"));
    use fleet::storage::db::{NewQueuedStart, QueuedStartState};
    let enqueue = |id: &str, project: &str, repo: Option<&str>, branch: Option<&str>| {
        rig.storage.queue_add(&NewQueuedStart {
            id: id.into(), queue: "jobs".into(), project: project.into(), slug: id.into(),
            params: json!({"project":project, "slug":id, "repo":repo, "branch":branch, "task":"private queue body"}),
            created_by: "owner".into(), parent: None,
        }).unwrap();
    };
    enqueue(
        "same-branch-other-upstream",
        "p2",
        Some("/repos/other"),
        Some("fix-7"),
    );
    for i in 0..201 {
        enqueue(
            &format!("unrelated-{i}"),
            "p1",
            Some(REPO_DIR),
            Some("other"),
        );
    }
    assert_eq!(fact(), missed);
    // The sole configured repo is enough to resolve an omitted --repo.
    enqueue("tail", "p1", None, Some("fix-7"));
    assert!(
        !rig.storage
            .queue_items()
            .unwrap()
            .iter()
            .any(|row| row.id == "tail")
    );
    assert!(fact().contains("start queued"));
    let view = rig.view(&pass, None);
    let blocked = view["groups"]
        .as_array()
        .unwrap()
        .iter()
        .find(|g| g["key"] == "blocked")
        .unwrap();
    assert_eq!(blocked["forYou"], 0);
    assert_eq!(view["forYou"], 0);
    assert_eq!(rig.view(&pass, None)["forYou"], 0);
    rig.storage
        .queue_end("tail", QueuedStartState::Failed, "failed")
        .unwrap();
    assert_eq!(fact(), missed);
    enqueue("fix-7", "p1", Some(REPO_DIR), None);
    assert!(
        fact().contains("target unknown"),
        "a slug cannot establish a branch"
    );
    rig.storage
        .queue_end("fix-7", QueuedStartState::Cancelled, "removed")
        .unwrap();
    let (run, _) = rig.storage.begin_run(1).unwrap();
    rig.storage
        .begin_session(
            "f-specialist",
            run.id,
            "claude",
            None,
            Some("backend"),
            None,
            None,
        )
        .unwrap();
    rig.storage
        .queue_add(&NewQueuedStart {
            id: "unmapped".into(),
            queue: "jobs".into(),
            project: "removed-project".into(),
            slug: "other".into(),
            params: json!({"branch":"fix-7","repo":"/gone"}),
            created_by: "f-specialist".into(),
            parent: None,
        })
        .unwrap();
    assert!(
        fact().contains("target unknown"),
        "a specialist's removed mapping is unresolved"
    );
    rig.storage
        .queue_end("unmapped", QueuedStartState::Cancelled, "removed")
        .unwrap();
    assert!(rig.storage.claim_event(&events[0], &at, &at).unwrap());
    assert!(fact().contains("handled or claimed"));
    rig.storage.release_event(&events[0]).unwrap();
    rig.thread_in_project(
        "p2",
        "/repos/other",
        "unmapped",
        "fix-7",
        ThreadState::Working,
    );
    assert_eq!(
        fact(),
        missed,
        "a known different upstream cannot own the head"
    );
    let mut unresolved = pass.clone();
    unresolved.watched.retain(|(_, dir)| dir != "/repos/other");
    assert!(
        items(&rig.view(&unresolved, None), "blocked")[0]["fact"]
            .as_str()
            .unwrap()
            .contains("target unknown")
    );
    rig.state("unmapped", ThreadState::Resolved);
    rig.thread("worker", "fix-7", ThreadState::Working);
    assert!(fact().contains("handled or claimed"));
    rig.state("worker", ThreadState::Resolved);
    assert_eq!(fact(), missed);
    let mut stale = pass.clone();
    stale.read_at = NOW - 10 * 60_000;
    assert!(
        items(&rig.view(&stale, None), "blocked")[0]["fact"]
            .as_str()
            .unwrap()
            .contains("target unknown")
    );
    let mut changed = pass.clone();
    changed.prs[0].head = "b".repeat(40);
    assert!(
        !items(&rig.view(&changed, None), "blocked")[0]["fact"]
            .as_str()
            .unwrap()
            .contains("no follow-up")
    );
    assert!(
        !rig.storage
            .admit_event_tick(
                &tick,
                &TickItems {
                    events: events.clone(),
                    ..Default::default()
                }
            )
            .unwrap()
    );
    assert_eq!(missed, fact());
    // These finished ticks are older than the time and count retention limits.
    for i in 0..12 {
        let newer = NewTick {
            id: format!("newer-{i}"),
            ..tick.clone()
        };
        rig.storage
            .admit_event_tick(&newer, &TickItems::default())
            .unwrap();
        rig.storage
            .end_tick(&newer.id, TickOutcome::Ok, None, &at)
            .unwrap();
    }
    rig.storage.prune(&iso_string(NOW + 40 * DAY)).unwrap();
    assert_eq!(fact(), missed, "the open event retains its tick");
    // Simulate a database pruned by an earlier Fleet version.
    let raw = rusqlite::Connection::open(rig._dir.path().join("fleet.sqlite")).unwrap();
    raw.execute("DELETE FROM ticks WHERE id=?", [&tick.id])
        .unwrap();
    assert!(
        fact().contains("target unknown"),
        "a missing specialist tick cannot be inferred"
    );
    for id in &events {
        rig.storage.close_event(id, "PR closed", &at).unwrap();
    }
    assert!(!fact().contains("no follow-up observed"));
}

#[test]
fn interrupted_ticks_keep_their_uncertain_outcome_across_reopen() {
    use fleet::storage::db::{EventChanges, EventKind, NewEvent, NewTick, TickItems, TickOutcome};
    let rig = rig();
    let at = iso_string(NOW);
    let events = rig
        .storage
        .apply_events(
            &EventChanges {
                events: vec![NewEvent {
                    kind: EventKind::Feedback,
                    subject: "o/r#1".into(),
                    thread: None,
                    body: json!({"repo":"o/r","number":1,"branch":"fix-1","head":"a".repeat(40)}),
                }],
                ..Default::default()
            },
            &at,
        )
        .unwrap();
    let tick = NewTick {
        id: "interrupted".into(),
        agent: "backend".into(),
        trigger: "events".into(),
        slot: at.clone(),
        admitted_at: at.clone(),
    };
    rig.storage
        .admit_event_tick(
            &tick,
            &TickItems {
                events,
                ..Default::default()
            },
        )
        .unwrap();
    let mut pr = node(1);
    changes_requested(&mut pr);
    let read = read(&[pr], 1);
    let opened = open_storage(rig._dir.path().join("fleet.sqlite")).unwrap();
    let board =
        overview_json(&opened, &read, &[("p1".into(), REPO_DIR.into())], None, NOW).unwrap();
    let fact = items(&board, "feedback")[0]["fact"].as_str().unwrap();
    assert!(fact.contains("tick unfinished"), "{fact}");
    assert!(!fact.contains("no follow-up observed"));
    rig.storage
        .end_tick(&tick.id, TickOutcome::Error, None, &at)
        .unwrap();
    let board =
        overview_json(&opened, &read, &[("p1".into(), REPO_DIR.into())], None, NOW).unwrap();
    assert!(
        items(&board, "feedback")[0]["fact"]
            .as_str()
            .unwrap()
            .contains("no follow-up observed")
    );
}

#[test]
fn mergeable_pr_keeps_approved_age_from_an_older_commit_approval() {
    let mut pr = node(7);
    let approved_at = "2026-11-18T08:00:00.000Z";
    pr["mergeStateStatus"] = json!("CLEAN");
    pr["reviewDecision"] = json!("APPROVED");
    pr["latestOpinionatedReviews"] = json!({
        "pageInfo": { "hasNextPage": false },
        "nodes": [{
            "id": "APP-OLD",
            "state": "APPROVED",
            "submittedAt": approved_at,
            "commit": { "oid": "b".repeat(40) },
            "authorAssociation": "MEMBER",
            "author": { "__typename": "User", "login": "alice" },
        }],
    });
    let classed = classify(&one(pr), Announced::Off, NOW);
    assert_eq!(classed.group, Group::Merge);
    assert_eq!(classed.since_kind, "approved");
    assert_eq!(classed.since.map(iso_string).as_deref(), Some(approved_at));
}

#[test]
fn desktop_keeps_recent_feedback_distinct_from_the_opening_date() {
    let mut pr = node(9);
    changes_requested(&mut pr);
    let at = iso_string(NOW - 600_000);
    pr["updatedAt"] = json!(at);
    let view = rig().view(&read(&[pr], 1), None);
    let row = &items(&view, "feedback")[0];
    assert_eq!(row["updatedAt"], at);
    assert_eq!(row["since"], iso_string(NOW - 2 * DAY));
    assert_eq!(row["head"], "a".repeat(40));
}
