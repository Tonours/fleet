mod common;

use common::database::open_storage;
use common::temp_dir;
use fleet::daemon::prs::{SeenPr, parse_search};
use fleet::daemon::recap::{self, Ready};
use fleet::storage::db::{Storage, TechPrMessage, TechPrScan};
use fleet::time::iso_string;
use serde_json::{Value, json};
use std::collections::HashSet;

const NOW: i64 = 1_792_000_000_000;
const DAY: i64 = 86_400_000;
const CHANNEL: &str = "CTECHPR";
const HEAD: &str = "abababababababababababababababababababab";

/// A ready PR node; `tweak` flips one field of it.
fn node(number: i64, tweak: impl FnOnce(&mut Value)) -> Value {
    let mut node = json!({
        "number": number,
        "url": format!("https://github.com/Org/Repo/pull/{number}"),
        "title": format!("Fix {number}"),
        "isDraft": false,
        "mergeable": "MERGEABLE",
        "createdAt": "2026-10-16T00:00:00Z",
        "isCrossRepository": false,
        "author": { "login": "tonours" },
        "headRefName": format!("fix-{number}"),
        "headRefOid": HEAD,
        "repository": { "nameWithOwner": "Org/Repo" },
        "commits": { "nodes": [{ "commit": { "statusCheckRollup": {
            "state": "SUCCESS", "contexts": { "nodes": [] },
        } } }] },
        "reviews": { "nodes": [] },
        "latestOpinionatedReviews": { "nodes": [], "pageInfo": { "hasNextPage": false } },
        "reviewThreads": { "nodes": [] },
        "comments": { "nodes": [] },
    });
    tweak(&mut node);
    node
}

fn parse(nodes: &[Value]) -> Vec<SeenPr> {
    let text = json!({ "data": {
        "viewer": { "login": "tonours" },
        "search": {
            "issueCount": nodes.len(),
            "pageInfo": { "hasNextPage": false, "endCursor": null },
            "nodes": nodes,
        },
    } })
    .to_string();
    parse_search(&text).expect("parse").prs
}

fn one(tweak: impl FnOnce(&mut Value)) -> SeenPr {
    parse(&[node(7, tweak)]).remove(0)
}

fn none() -> HashSet<(String, i64)> {
    HashSet::new()
}

fn listed(pr: &SeenPr) -> bool {
    recap::is_ready(pr, &none())
}

#[test]
fn mergeable_and_creation_time_are_parsed() {
    let pr = one(|n| n["mergeable"] = json!("CONFLICTING"));
    assert_eq!(pr.mergeable, "CONFLICTING");
    assert_eq!(pr.created_at, Some(1_792_108_800_000));
    let pr = one(|n| {
        n.as_object_mut().unwrap().remove("mergeable");
        n.as_object_mut().unwrap().remove("createdAt");
    });
    assert_eq!(pr.mergeable, "MERGEABLE");
    assert_eq!(pr.created_at, None);
}

#[test]
fn a_pr_meeting_every_condition_is_listed() {
    assert!(listed(&one(|_| {})));
}

#[test]
fn each_condition_alone_removes_a_pr() {
    assert!(!listed(&one(|n| n["isDraft"] = json!(true))), "draft");
    assert!(
        !listed(&one(|n| n["author"] = json!({ "login": "other" }))),
        "author"
    );
    for mergeable in ["CONFLICTING", "UNKNOWN"] {
        assert!(
            !listed(&one(|n| n["mergeable"] = json!(mergeable))),
            "{mergeable}"
        );
    }
    for state in ["PENDING", "FAILURE", "ERROR", "EXPECTED"] {
        let pr = one(|n| {
            n["commits"]["nodes"][0]["commit"]["statusCheckRollup"]["state"] = json!(state)
        });
        assert!(!listed(&pr), "{state}");
    }
    let pr = one(|n| n["commits"]["nodes"][0]["commit"]["statusCheckRollup"] = Value::Null);
    assert!(!listed(&pr), "no rollup");
    let pr = one(|_| {});
    let announced = HashSet::from([("org/repo".to_string(), 7)]);
    assert!(!recap::is_ready(&pr, &announced), "announced");
    let other = HashSet::from([("org/repo".to_string(), 8), ("org/other".to_string(), 7)]);
    assert!(recap::is_ready(&pr, &other), "other links do not hide it");
}

fn storage() -> (Storage, tempfile::TempDir) {
    let dir = temp_dir();
    let storage = open_storage(dir.path().join("fleet.sqlite")).expect("open");
    (storage, dir)
}

fn store(storage: &Storage, ts: &str, prs: &[(&str, i64)]) {
    let scan = TechPrScan {
        channel: CHANNEL.into(),
        oldest: ts.into(),
        latest: ts.into(),
        cursor: String::new(),
        next_at: 0,
    };
    let message = TechPrMessage {
        channel: CHANNEL.into(),
        ts: ts.into(),
        prs: prs.iter().map(|(r, n)| (r.to_string(), *n)).collect(),
    };
    storage.save_tech_pr_page(&scan, &[message]).expect("save");
}

#[test]
fn an_announcement_hides_the_pr_whoever_posted_it_and_whatever_the_case() {
    let (storage, _dir) = storage();
    // The stored link is lowercased; GitHub answers `Org/Repo`.
    store(&storage, "1.000001", &[("org/repo", 7)]);
    store(&storage, "2.000001", &[("org/repo", 9)]);
    let links = storage.tech_pr_links(CHANNEL).expect("links");
    let prs = parse(&[node(7, |_| {}), node(8, |_| {}), node(9, |_| {})]);
    let numbers: Vec<_> = recap::ready(&prs, &links, NOW)
        .iter()
        .map(|r| r.pr.number)
        .collect();
    assert_eq!(numbers, [8]);
    assert!(storage.tech_pr_links("COTHER").unwrap().is_empty());
}

#[test]
fn the_board_and_recap_count_only_confirmed_channel_requests_even_after_withdrawal() {
    use fleet::daemon::pr_overview::{Announced, Group, classify};
    let (storage, dir) = storage();
    let db = rusqlite::Connection::open(dir.path().join("fleet.sqlite")).unwrap();
    db.execute(
        "INSERT INTO review_requests(repo,number,operation,preview,proposal,state,confirmed,channel)
         VALUES('org/repo',7,'send','preview',?,'unknown',1,?)",
        rusqlite::params![json!({"audience":{"kind":"channel"}}).to_string(), CHANNEL],
    ).unwrap();
    let pr = one(|_| {});
    let before = storage.tech_pr_links(CHANNEL).unwrap();
    assert!(recap::is_ready(&pr, &before));
    assert_eq!(
        classify(&pr, Announced::Known(&before), NOW).group,
        Group::Announce
    );
    db.execute(
        "UPDATE review_requests SET state='delivered', ts='123.000456', revoked=2",
        [],
    )
    .unwrap();
    let after = storage.tech_pr_links(CHANNEL).unwrap();
    assert!(!recap::is_ready(&pr, &after));
    assert_eq!(
        classify(&pr, Announced::Known(&after), NOW).group,
        Group::Waiting
    );
}

#[test]
fn a_pr_opened_over_30_days_ago_carries_the_history_note() {
    let created = |days: i64| {
        let at = iso_string(NOW - days * DAY);
        parse(&[node(7, |n| n["createdAt"] = json!(at))])
    };
    let old = created(40);
    let rows: Vec<Ready<'_>> = recap::ready(&old, &none(), NOW);
    assert_eq!(rows.len(), 1);
    assert!(rows[0].predates_history);
    let recent = created(5);
    assert!(!recap::ready(&recent, &none(), NOW)[0].predates_history);
    let boundary = created(30);
    assert!(!recap::ready(&boundary, &none(), NOW)[0].predates_history);
}

// ---- Slice 2: slots, scan freshness, message, observer ----

use common::gh::{FakeGh, fake_gh};
use common::support::run;
use fleet::daemon::prs::{Prs, PrsDeps, create_prs};
use fleet::daemon::recap::{Settings, scan_fresh, slot_at};
use fleet::daemon::slack::blocks::{EventCard, event_message};
use fleet::storage::db::{EventKind, SlackMode};
use jiff::Zoned;
use std::cell::Cell;
use std::rc::Rc;

const PARIS: &str = "Europe/Paris";
const MIN: i64 = 60_000;

/// Milliseconds of a Paris wall-clock time written as `2026-11-18T09:00`.
fn paris(local: &str) -> i64 {
    format!("{local}[{PARIS}]")
        .parse::<Zoned>()
        .expect("zoned")
        .timestamp()
        .as_millisecond()
}

const SLOTS: [u16; 3] = [9 * 60, 14 * 60, 17 * 60];

fn label(now: &str, at: &[u16]) -> Option<String> {
    slot_at(paris(now), PARIS, at).map(|slot| slot.label)
}

#[test]
fn slots_follow_working_days_windows_and_the_fleet_zone() {
    // Wednesday 2026-11-18.
    assert_eq!(
        label("2026-11-18T09:00", &SLOTS).as_deref(),
        Some("2026-11-18T09:00")
    );
    assert_eq!(
        label("2026-11-18T08:59", &SLOTS),
        None,
        "before the first slot"
    );
    assert_eq!(
        label("2026-11-18T11:30", &SLOTS).as_deref(),
        Some("2026-11-18T09:00")
    );
    // The 09:00 window ends 30 minutes before its limit (14:00): excluded.
    assert_eq!(
        label("2026-11-18T13:29", &SLOTS).as_deref(),
        Some("2026-11-18T09:00")
    );
    assert_eq!(label("2026-11-18T13:30", &SLOTS), None, "end of window");
    assert_eq!(label("2026-11-18T13:45", &SLOTS), None, "waits for 14:00");
    assert_eq!(
        label("2026-11-18T14:00", &SLOTS).as_deref(),
        Some("2026-11-18T14:00")
    );
    // The last slot is delivered for 3 hours, computed for 2 h 30.
    assert_eq!(
        label("2026-11-18T19:29", &SLOTS).as_deref(),
        Some("2026-11-18T17:00")
    );
    assert_eq!(label("2026-11-18T19:30", &SLOTS), None);
    assert_eq!(label("2026-11-18T21:00", &SLOTS), None);
    // Saturday and Sunday.
    assert_eq!(label("2026-11-21T09:30", &SLOTS), None);
    assert_eq!(label("2026-11-22T14:30", &SLOTS), None);
    assert_eq!(
        label("2026-11-23T09:30", &SLOTS).as_deref(),
        Some("2026-11-23T09:00")
    );
    // Unsorted slots give the same answer.
    assert_eq!(
        label("2026-11-18T14:10", &[17 * 60, 9 * 60, 14 * 60]).as_deref(),
        Some("2026-11-18T14:00")
    );
    // 60 minutes apart: the window of the first is 30 minutes.
    let tight = [9 * 60, 10 * 60];
    assert_eq!(
        label("2026-11-18T09:29", &tight).as_deref(),
        Some("2026-11-18T09:00")
    );
    assert_eq!(label("2026-11-18T09:30", &tight), None);
    // The day after a daylight-saving change (Europe/Paris, 2026-10-25): 09:00 local.
    let slot = slot_at(paris("2026-10-26T09:05"), PARIS, &SLOTS).expect("slot");
    assert_eq!(slot.label, "2026-10-26T09:00");
    assert_eq!(slot.start, paris("2026-10-26T09:00"));
    // Fleet's zone, not the host's: 09:00 in Paris is 08:00 UTC and 02:00 in New York.
    let at = paris("2026-11-18T09:05");
    assert!(
        slot_at(at, "UTC", &SLOTS).is_none(),
        "08:05 UTC is before 09:00"
    );
    assert!(slot_at(at, "America/New_York", &SLOTS).is_none());
    assert_eq!(
        slot_at(at, PARIS, &SLOTS).map(|slot| slot.limit),
        Some(paris("2026-11-18T14:00"))
    );
}

fn scan(oldest: i64, latest: i64) -> TechPrScan {
    let stamp = |ms: i64| format!("{}.000100", ms / 1000);
    TechPrScan {
        channel: CHANNEL.into(),
        oldest: stamp(oldest),
        latest: stamp(latest),
        cursor: String::new(),
        next_at: 0,
    }
}

#[test]
fn a_scan_is_fresh_when_finished_after_the_slot_and_under_five_minutes_old() {
    let start = paris("2026-11-18T09:00");
    let now = start + 5 * MIN;
    assert!(scan_fresh(Some(&scan(now - MIN, now - MIN)), start, now));
    assert!(!scan_fresh(None, start, now), "no scan row");
    assert!(
        !scan_fresh(Some(&scan(now - 4 * MIN, now - MIN)), start, now),
        "still paging"
    );
    let mut paging = scan(now - MIN, now - MIN);
    paging.oldest = format!("{}.000100", (now - 3 * MIN) / 1000);
    assert!(!scan_fresh(Some(&paging), start, now));
    let yesterday = start - 24 * 60 * MIN;
    assert!(
        !scan_fresh(Some(&scan(yesterday, yesterday)), start, now),
        "yesterday's bound"
    );
    let early = start - 2 * MIN;
    assert!(
        !scan_fresh(Some(&scan(early, early)), start, start + MIN),
        "finished at 08:58"
    );
    let old = now - 6 * MIN;
    assert!(
        !scan_fresh(Some(&scan(old, old)), start, now),
        "6 minutes old"
    );
    let edge = now - 5 * MIN;
    assert!(
        !scan_fresh(Some(&scan(edge, edge)), start, now),
        "5 minutes is not under 5"
    );
    let at_slot = start;
    assert!(
        scan_fresh(Some(&scan(at_slot, at_slot)), start, start + MIN),
        "starting at the slot"
    );
}

fn ready_prs(titles: &[String], now: i64) -> Vec<SeenPr> {
    let _ = now;
    let nodes: Vec<Value> = titles
        .iter()
        .enumerate()
        .map(|(index, title)| node(index as i64 + 1, |n| n["title"] = json!(title)))
        .collect();
    parse(&nodes)
}

#[test]
fn the_message_caps_and_cuts_titles_and_says_what_it_left_out() {
    let mut titles: Vec<String> = (1..=25).map(|n| format!("Fix {n}")).collect();
    titles[0] = "<!channel> `code` ping".into();
    // 79 ASCII characters, then a multi-byte one at the cut, then more.
    titles[1] = format!("{}éééé", "a".repeat(79));
    let prs = ready_prs(&titles, NOW);
    let ready = recap::ready(&prs, &none(), NOW);
    assert_eq!(ready.len(), 25);
    let message = recap::message(&ready, 0, 25, 30, &recap::Point::default()).expect("message");
    assert_eq!(message.items.len(), 21);
    assert_eq!(message.items[20]["label"], "5 more");
    assert_eq!(message.items[20]["section"], "footer");
    assert!(
        message.items[0]["label"]
            .as_str()
            .unwrap()
            .contains("<!channel> `code` ping")
    );
    let cut = message.items[1]["label"].as_str().unwrap();
    assert!(cut.ends_with(&format!("{}é…", "a".repeat(79))), "{cut}");
    // The plain text, used in notifications, cannot carry a mention.
    assert!(!message.text.contains("<!channel>"), "{}", message.text);
    assert_eq!(message.text.lines().count(), 21);
    // Nothing ready, nothing to say.
    assert!(recap::message(&[], 3, 99, 30, &recap::Point::default()).is_none());
    // The footers.
    let message =
        recap::message(&ready[..1], 2, 35, 30, &recap::Point::default()).expect("message");
    let labels: Vec<_> = message
        .items
        .iter()
        .map(|i| i["label"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(labels.len(), 3);
    assert!(labels[1].contains("35 open PRs, only 30 read"));
    assert!(labels[2].contains("2 PR(s) left out"));
    let complete =
        recap::message(&ready[..1], 0, 30, 30, &recap::Point::default()).expect("message");
    assert_eq!(complete.items.len(), 1);
}

#[test]
fn a_recap_renders_as_one_rich_text_block_of_links_and_plain_titles() {
    let (storage, _dir) = storage();
    let mut titles: Vec<String> = (1..=25).map(|n| format!("Fix {n}")).collect();
    titles[0] = "<!channel> `x`".into();
    let prs = ready_prs(&titles, NOW);
    let ready = recap::ready(&prs, &none(), NOW);
    let message = recap::message(&ready, 0, 25, 30, &recap::Point::default()).expect("message");
    let slot = slot_at(paris("2026-11-18T09:05"), PARIS, &SLOTS).expect("slot");
    let body = recap::body(&slot, &message, CHANNEL);
    storage
        .record_report("R1", &slot.subject(), &body, &iso_string(NOW))
        .expect("record");
    let event = storage.event("R1").expect("read").expect("event");
    let rendered = event_message(
        &EventCard {
            verify_automation: false,
            event: &event,
            draft: false,
            thread: None,
            mode: SlackMode::Buttons,
        },
        0,
    );
    let blocks = rendered["blocks"].as_array().expect("blocks");
    let rich: Vec<_> = blocks.iter().filter(|b| b["type"] == "rich_text").collect();
    assert_eq!(rich.len(), 1, "{blocks:?}");
    assert_eq!(blocks.len(), 2, "a header and one rich-text block");
    let text = rich[0].to_string();
    assert_eq!(text.matches("\"type\":\"link\"").count(), 20);
    assert!(text.contains("https://github.com/Org/Repo/pull/3"));
    assert!(text.contains("5 more"));
    assert!(text.contains("<!channel> `x`"), "title kept as plain text");
    let link = rich[0]
        .pointer("/elements/1/elements/0/elements/0")
        .expect("first link");
    assert_eq!(link["type"], "link");
    assert!(!link["text"].as_str().unwrap().is_empty());
    assert!(
        rendered["text"]
            .as_str()
            .unwrap()
            .starts_with("Report · fleet · PR recap 09:00")
    );
    assert_eq!(body["expires"], paris("2026-11-18T14:00"));
    assert_eq!(body["avoid"], CHANNEL);
}

struct Observer {
    gh: FakeGh,
    path: std::path::PathBuf,
    storage: Rc<Storage>,
    prs: Rc<Prs>,
    clock: Rc<Cell<i64>>,
    repo: tempfile::TempDir,
    _db: tempfile::TempDir,
}

fn watching(
    gh: &FakeGh,
    storage: &Rc<Storage>,
    repo: &tempfile::TempDir,
    clock: &Rc<Cell<i64>>,
    at: &[u16],
) -> Rc<Prs> {
    let clock = Rc::clone(clock);
    watching_with(gh, storage, repo, Rc::new(move || clock.get()), at)
}

fn watching_with(
    gh: &FakeGh,
    storage: &Rc<Storage>,
    repo: &tempfile::TempDir,
    now: Rc<dyn Fn() -> i64>,
    at: &[u16],
) -> Rc<Prs> {
    watching_in(gh, storage, repo, now, at, &[])
}

fn watching_in(
    gh: &FakeGh,
    storage: &Rc<Storage>,
    repo: &tempfile::TempDir,
    now: Rc<dyn Fn() -> i64>,
    at: &[u16],
    orgs: &[&str],
) -> Rc<Prs> {
    create_prs(PrsDeps {
        start_pinned: None,
        storage: Rc::clone(storage),
        gh: gh.binary.to_string_lossy().into_owned(),
        git: "git".to_string(),
        repos: vec![("p1".to_string(), repo.path().to_string_lossy().into_owned())],
        start_thread: Rc::new(|_, _| {
            Box::pin(async {
                Err(fleet::daemon::automations::DispatchError::Refused(
                    "unused".to_string(),
                ))
            })
        }),
        feedback: Rc::new(|_| Ok(true)),
        log: Rc::new(|_| {}),
        on_fatal: Rc::new(|error| panic!("fatal: {}", error.message())),
        poll_ms: None,
        now: Some(now),
        overview: None,
        recap: Some(Settings {
            at: at.to_vec(),
            channel: CHANNEL.to_string(),
            timezone: PARIS.to_string(),
        }),
        orgs: orgs.iter().map(ToString::to_string).collect(),
        council: fleet::config::schema::CouncilSkills::default(),
        notice: None,
    })
}

fn observer(at: &[u16]) -> Observer {
    let gh = fake_gh();
    let db = temp_dir();
    let path = db.path().join("fleet.sqlite");
    let repo = temp_dir();
    for args in [
        vec!["init", "--quiet"],
        vec!["remote", "add", "origin", "https://github.com/org/repo.git"],
    ] {
        let status = std::process::Command::new("git")
            .arg("-C")
            .arg(repo.path())
            .args(args)
            .status()
            .expect("git");
        assert!(status.success());
    }
    let storage = Rc::new(open_storage(&path).expect("open"));
    let clock = Rc::new(Cell::new(paris("2026-11-18T09:05")));
    let prs = watching(&gh, &storage, &repo, &clock, at);
    Observer {
        gh,
        path,
        storage,
        prs,
        clock,
        repo,
        _db: db,
    }
}

impl Observer {
    fn watch(&self, at: &[u16]) -> Rc<Prs> {
        watching(&self.gh, &self.storage, &self.repo, &self.clock, at)
    }

    /// Reopens the database and the observer, as after a restart.
    fn reopen(&mut self, at: &[u16]) {
        self.storage = Rc::new(Storage::open(&self.path).expect("reopen"));
        self.prs = self.watch(at);
    }

    fn at(&self, local: &str) {
        self.clock.set(paris(local));
    }

    fn scanned(&self, ms: i64) {
        self.storage
            .save_tech_pr_page(&scan(ms, ms), &[])
            .expect("scan");
    }

    /// One pass over the owner's open PRs as GitHub answers them.
    async fn pass(&self, nodes: &[Value], total: Option<i64>) {
        self.pass_with(nodes, total, None).await;
    }

    /// `pass`, with GitHub's answer to the closed-PR search (a route of `closed_route` or
    /// `closed_fails`) when the test cares about it.
    async fn pass_with(&self, nodes: &[Value], total: Option<i64>, closed: Option<Value>) {
        let text = json!({ "data": {
            "viewer": { "login": "tonours" },
            "search": {
                "issueCount": total.unwrap_or(nodes.len() as i64),
                "pageInfo": { "hasNextPage": false, "endCursor": null },
                "nodes": nodes,
            },
        } })
        .to_string();
        let mut routes: Vec<Value> = closed.into_iter().collect();
        routes.push(json!({ "argv": ["api", "graphql"], "stdout": text }));
        self.gh.set(&json!({ "routes": routes }));
        self.prs.pass().await.expect("pass");
    }

    fn reports(&self) -> Vec<fleet::storage::db::OwnerEvent> {
        self.storage
            .events_to_show(&iso_string(0))
            .expect("events")
            .into_iter()
            .filter(|event| event.kind == EventKind::Report)
            .collect()
    }
}

fn green(number: i64) -> Value {
    node(number, |_| {})
}

#[test]
fn one_recap_per_slot_even_after_a_reopen() {
    run(async {
        let mut o = observer(&SLOTS);
        o.scanned(o.clock.get() - MIN);
        o.pass(&[green(7)], None).await;
        o.pass(&[green(7)], None).await;
        let reports = o.reports();
        assert_eq!(reports.len(), 1);
        let report = &reports[0];
        assert_eq!(report.subject, "pr-recap:2026-11-18T09:00");
        assert_eq!(report.body["trigger"], "PR recap 09:00");
        assert_eq!(report.body["expires"], paris("2026-11-18T14:00"));
        assert_eq!(report.body["avoid"], CHANNEL);
        assert_eq!(
            report.body["items"][0]["url"],
            "https://github.com/Org/Repo/pull/7"
        );
        o.reopen(&SLOTS);
        o.pass(&[green(7)], None).await;
        assert_eq!(o.reports().len(), 1, "a reopened database adds nothing");
    });
}

#[test]
fn a_recap_leaves_out_the_pr_of_an_order() {
    run(async {
        let o = observer(&SLOTS);
        o.scanned(o.clock.get() - MIN);
        let on = |number, branch: &str| node(number, |pr| pr["headRefName"] = json!(branch));
        let repo = o.repo.path().to_string_lossy().into_owned();
        common::orders::carry(&o.path, "o1", "t1", &repo, "feat/y");
        let mut red = on(9, "feat/y");
        red["commits"]["nodes"][0]["commit"]["statusCheckRollup"]["state"] = json!("FAILURE");
        let mut closed = closed_node(10, "2026-11-17T17:30:00Z", true);
        closed["headRefName"] = json!("feat/y");
        let prs = [on(7, "feat/y"), on(8, "feat/z"), red];
        o.pass_with(&prs, None, Some(closed_route(&[closed], 1)))
            .await;
        let items = o.reports()[0].body["items"].clone();
        let urls: Vec<&str> = items
            .as_array()
            .expect("items")
            .iter()
            .filter_map(|item| item["url"].as_str())
            .collect();
        assert_eq!(urls, ["https://github.com/Org/Repo/pull/8"]);
    });
}

#[test]
fn nothing_is_recorded_outside_a_window_or_a_working_day() {
    run(async {
        let o = observer(&SLOTS);
        for (now, why) in [
            ("2026-11-21T09:30", "saturday"),
            ("2026-11-22T14:30", "sunday"),
            ("2026-11-18T08:59", "before the first slot"),
            ("2026-11-18T13:30", "the end of a window"),
            ("2026-11-18T13:45", "waiting for 14:00"),
            ("2026-11-18T21:00", "after the last window"),
        ] {
            o.at(now);
            o.scanned(o.clock.get() - MIN);
            o.pass(&[green(7)], None).await;
            assert!(o.reports().is_empty(), "{why}");
        }
        o.at("2026-11-18T14:00");
        // The scan must have started at the slot or later.
        o.scanned(o.clock.get());
        o.pass(&[green(7)], None).await;
        assert_eq!(o.reports()[0].subject, "pr-recap:2026-11-18T14:00");
    });
}

#[test]
fn a_late_wake_inside_the_window_still_records_the_slot() {
    run(async {
        let o = observer(&SLOTS);
        o.at("2026-11-18T11:30");
        o.scanned(o.clock.get() - MIN);
        o.pass(&[green(7)], None).await;
        assert_eq!(o.reports()[0].subject, "pr-recap:2026-11-18T09:00");
    });
}

#[test]
fn a_recap_needs_a_finished_scan_reaching_the_slot_under_five_minutes_old() {
    run(async {
        let o = observer(&SLOTS);
        let now = o.clock.get();
        // No scan row.
        o.pass(&[green(7)], None).await;
        assert!(o.reports().is_empty(), "no scan row");
        // Still paging.
        let mut paging = scan(now - MIN, now - MIN);
        paging.oldest = format!("{}.000100", (now - 3 * MIN) / 1000);
        o.storage.save_tech_pr_page(&paging, &[]).expect("scan");
        o.pass(&[green(7)], None).await;
        assert!(o.reports().is_empty(), "paging");
        // Finished yesterday.
        o.scanned(now - 24 * 60 * MIN);
        o.pass(&[green(7)], None).await;
        assert!(o.reports().is_empty(), "yesterday's bound");
        // Finished at 08:58, before the slot: an announcement at 09:00 could be missing.
        o.scanned(paris("2026-11-18T08:58"));
        o.at("2026-11-18T09:01");
        o.pass(&[green(7)], None).await;
        assert!(o.reports().is_empty(), "finished before the slot");
        // Six minutes old after a sleep.
        o.at("2026-11-18T09:10");
        o.scanned(paris("2026-11-18T09:04"));
        o.pass(&[green(7)], None).await;
        assert!(o.reports().is_empty(), "six minutes old");
        o.scanned(paris("2026-11-18T09:08"));
        o.pass(&[green(7)], None).await;
        assert_eq!(o.reports().len(), 1);
    });
}

#[test]
fn slow_passes_never_push_the_recap_back() {
    run(async {
        let o = observer(&SLOTS);
        let mut recorded_at = None;
        for pass in 0..6 {
            o.clock.set(o.clock.get() + 6 * MIN);
            // The scan runs on its own every two minutes: it is 3 minutes old at each pass,
            // but the first pass finds none.
            if pass > 0 {
                o.scanned(o.clock.get() - 3 * MIN);
            }
            o.pass(&[green(7)], None).await;
            if recorded_at.is_none() && !o.reports().is_empty() {
                recorded_at = Some(pass);
            }
        }
        assert_eq!(recorded_at, Some(1), "at the first pass with a fresh scan");
        assert_eq!(o.reports().len(), 1);
    });
}

#[test]
fn an_announced_pr_is_not_listed_and_an_empty_list_records_nothing() {
    run(async {
        let o = observer(&SLOTS);
        o.scanned(o.clock.get() - MIN);
        store(&o.storage, "1.000001", &[("org/repo", 7)]);
        o.scanned(o.clock.get() - MIN);
        o.pass(&[green(7)], None).await;
        assert!(o.reports().is_empty(), "announced");
        // The empty evaluation is remembered: a PR ready later waits for the next slot.
        o.pass(&[green(7), green(8)], None).await;
        assert!(o.reports().is_empty());
        o.at("2026-11-18T14:05");
        o.scanned(o.clock.get() - MIN);
        o.pass(&[green(7), green(8)], None).await;
        let reports = o.reports();
        assert_eq!(reports.len(), 1);
        let urls: Vec<_> = reports[0].body["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|i| i["url"].as_str())
            .collect();
        assert_eq!(urls, ["https://github.com/Org/Repo/pull/8"]);
    });
}

#[test]
fn an_unknown_mergeability_is_waited_for_then_left_out_and_counted() {
    run(async {
        let o = observer(&SLOTS);
        let unknown = |n: i64| node(n, |v| v["mergeable"] = json!("UNKNOWN"));
        o.scanned(o.clock.get() - MIN);
        o.pass(&[unknown(7)], None).await;
        assert!(o.reports().is_empty(), "waiting");
        // Computed by GitHub at the next pass: listed in the same slot.
        o.clock.set(o.clock.get() + 2 * MIN);
        o.scanned(o.clock.get() - MIN);
        o.pass(&[green(7)], None).await;
        assert_eq!(o.reports().len(), 1);
        assert_eq!(o.reports()[0].subject, "pr-recap:2026-11-18T09:00");

        // Still unknown after 10 minutes: left out, said.
        let late = observer(&SLOTS);
        late.scanned(late.clock.get() - MIN);
        late.pass(&[unknown(7), green(8)], None).await;
        for minutes in [4, 8] {
            late.clock.set(paris("2026-11-18T09:05") + minutes * MIN);
            late.scanned(late.clock.get() - MIN);
            late.pass(&[unknown(7), green(8)], None).await;
            assert!(late.reports().is_empty(), "still waiting at +{minutes}");
        }
        late.clock.set(paris("2026-11-18T09:05") + 10 * MIN);
        late.scanned(late.clock.get() - MIN);
        late.pass(&[unknown(7), green(8)], None).await;
        let report = &late.reports()[0];
        let items = report.body["items"].as_array().unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0]["url"], "https://github.com/Org/Repo/pull/8");
        assert!(
            items[1]["label"]
                .as_str()
                .unwrap()
                .contains("1 PR(s) left out")
        );

        // Nothing else ready: nothing to say.
        let alone = observer(&SLOTS);
        alone.scanned(alone.clock.get() - MIN);
        alone.pass(&[unknown(7)], None).await;
        alone.clock.set(paris("2026-11-18T09:05") + 11 * MIN);
        alone.scanned(alone.clock.get() - MIN);
        alone.pass(&[unknown(7)], None).await;
        assert!(alone.reports().is_empty());
    });
}

#[test]
fn an_incomplete_search_says_so_and_a_paused_fleet_records_nothing() {
    run(async {
        let o = observer(&SLOTS);
        o.scanned(o.clock.get() - MIN);
        o.storage.set_paused(true).expect("pause");
        o.pass(&[green(7)], None).await;
        assert!(o.reports().is_empty(), "paused");
        o.storage.set_paused(false).expect("resume");
        o.pass(&[green(7)], Some(35)).await;
        let items = o.reports()[0].body["items"].as_array().unwrap().clone();
        assert!(
            items.last().unwrap()["label"]
                .as_str()
                .unwrap()
                .contains("35 open PRs, only 1 read")
        );
    });
}

#[test]
fn without_recap_settings_no_report_is_recorded() {
    run(async {
        let o = observer(&SLOTS);
        let off = o.watch(&[]);
        o.scanned(o.clock.get() - MIN);
        let text = json!({ "data": { "viewer": { "login": "tonours" },
            "search": {
                "issueCount": 1,
                "pageInfo": { "hasNextPage": false, "endCursor": null },
                "nodes": [green(7)],
            } } })
        .to_string();
        o.gh.set(&json!({ "routes": [{ "argv": ["api", "graphql"], "stdout": text }] }));
        off.pass().await.expect("pass");
        assert!(o.reports().is_empty());
    });
}

#[test]
fn a_recap_storage_error_leaves_the_rest_of_the_pass_running() {
    run(async {
        let o = observer(&SLOTS);
        o.scanned(o.clock.get() - MIN);
        rusqlite::Connection::open(&o.path)
            .expect("raw")
            .execute_batch("DROP TABLE tech_pr_scans")
            .expect("drop");
        o.pass(&[green(7)], None).await;
        assert!(o.reports().is_empty());
        let known = o.storage.owner_prs().expect("owner prs");
        assert!(
            known.iter().any(|row| row.number == 7),
            "the PR is still recorded"
        );
    });
}

/// An observer whose clock runs `skew` ahead once the search has answered: the first read
/// after the answer stands for the search's own end, every later one is `skew` later, as when
/// the rest of the pass was slow to start.
fn aged_search(skew: i64) -> Observer {
    let o = observer(&SLOTS);
    let calls = o.gh.binary.parent().expect("gh dir").join("gh-calls.jsonl");
    let clock = Rc::clone(&o.clock);
    let observed = Cell::new(false);
    let now: Rc<dyn Fn() -> i64> = Rc::new(move || {
        let answered = std::fs::read_to_string(&calls).is_ok_and(|text| text.contains("graphql"));
        if !answered {
            return clock.get();
        }
        if observed.replace(true) {
            clock.get() + skew
        } else {
            clock.get()
        }
    });
    let prs = watching_with(&o.gh, &o.storage, &o.repo, now, &SLOTS);
    Observer { prs, ..o }
}

#[test]
fn a_search_older_than_two_minutes_records_nothing() {
    run(async {
        let stale = aged_search(3 * MIN);
        stale.scanned(stale.clock.get() - MIN);
        stale.pass(&[green(7)], None).await;
        assert!(stale.reports().is_empty(), "a search 3 minutes old");

        // The bound is exclusive: a search exactly 2 minutes old is not read.
        let edge = aged_search(2 * MIN);
        edge.scanned(edge.clock.get() - MIN);
        edge.pass(&[green(7)], None).await;
        assert!(edge.reports().is_empty(), "a search 2 minutes old");

        let under = aged_search(2 * MIN - 1);
        under.scanned(under.clock.get() - MIN);
        under.pass(&[green(7)], None).await;
        assert_eq!(
            under.reports().len(),
            1,
            "a search just under 2 minutes old"
        );
    });
}

/// An observer whose clock runs `skew` ahead once the closed-PR search was asked, as when
/// GitHub is slow to answer it.
fn slow_closed_search(skew: i64) -> Observer {
    let o = observer(&SLOTS);
    let calls = o.gh.binary.parent().expect("gh dir").join("gh-calls.jsonl");
    let clock = Rc::clone(&o.clock);
    let now: Rc<dyn Fn() -> i64> = Rc::new(move || {
        let asked = std::fs::read_to_string(&calls).is_ok_and(|text| text.contains("is:closed"));
        clock.get() + if asked { skew } else { 0 }
    });
    let prs = watching_with(&o.gh, &o.storage, &o.repo, now, &SLOTS);
    Observer { prs, ..o }
}

#[test]
fn a_slow_closed_search_is_checked_again_before_recording() {
    run(async {
        // The scan is 4m30s old when the pass starts, 5m15s once GitHub answered.
        let aged = slow_closed_search(45_000);
        aged.scanned(aged.clock.get() - 4 * MIN - 30_000);
        aged.pass_with(&[green(7)], None, Some(closed_route(&[], 0)))
            .await;
        assert!(
            aged.reports().is_empty(),
            "the scan aged out during the request"
        );

        let quick = slow_closed_search(15_000);
        quick.scanned(quick.clock.get() - 4 * MIN - 30_000);
        quick
            .pass_with(&[green(7)], None, Some(closed_route(&[], 0)))
            .await;
        assert_eq!(quick.reports().len(), 1, "still fresh once GitHub answered");

        // 13:29:50 still computes the 09:00 slot, whose window ends at 13:30 (30 minutes before
        // the 14:00 slot); the answer comes after it closed.
        let late = slow_closed_search(45_000);
        late.at("2026-11-18T13:29:50");
        late.scanned(late.clock.get() - MIN);
        late.pass_with(&[green(7)], None, Some(closed_route(&[], 0)))
            .await;
        assert!(
            late.reports().is_empty(),
            "the window closed during the request"
        );
    });
}

// ---- Slice 3: the morning point -------------------------------------------------------

fn closed_node(number: i64, closed_at: &str, merged: bool) -> Value {
    json!({
        "number": number,
        "url": format!("https://github.com/Org/Repo/pull/{number}"),
        "title": format!("Closed {number}"),
        "closedAt": closed_at,
        "merged": merged,
        "repository": { "nameWithOwner": "Org/Repo" },
    })
}

fn closed_query() -> Vec<Value> {
    vec![
        json!("api"),
        json!("graphql"),
        json!("-f"),
        json!(format!("query={}", recap::CLOSED_QUERY)),
    ]
}

/// GitHub's answer to the closed-PR search.
fn closed_route(nodes: &[Value], count: i64) -> Value {
    let stdout = json!({ "data": { "search": { "issueCount": count, "nodes": nodes } } });
    json!({ "argv": closed_query(), "stdout": stdout.to_string() })
}

fn closed_fails() -> Value {
    json!({ "argv": closed_query(), "stdout": "", "stderr": "boom", "exit": 1 })
}

fn merged_since_friday() -> Value {
    closed_route(&[closed_node(31, "2026-11-21T10:00:00Z", true)], 1)
}

const MONDAY: &str = "2026-11-23T09:05";

fn point_of(report: &fleet::storage::db::OwnerEvent) -> Vec<(String, String, String)> {
    report.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|i| matches!(i["section"].as_str(), Some("moved" | "attention")))
        .map(|i| {
            let field = |key: &str| i[key].as_str().unwrap_or_default().to_string();
            (field("section"), field("label"), field("note"))
        })
        .collect()
}

fn approved() -> Value {
    json!({
        "nodes": [{
            "id": "R1", "state": "APPROVED", "submittedAt": "2026-11-18T07:00:00Z",
            "commit": { "oid": HEAD }, "authorAssociation": "MEMBER",
            "author": { "__typename": "User", "login": "rev" },
        }],
        "pageInfo": { "hasNextPage": false },
    })
}

fn open_thread() -> Value {
    json!({ "nodes": [{
        "isResolved": false,
        "comments": {
            "pageInfo": { "hasNextPage": false },
            "nodes": [{
                "id": "C1", "url": "https://github.com/Org/Repo/pull/9#c1", "body": "please fix",
                "pullRequestReview": { "id": "PR1" },
                "author": { "__typename": "User", "login": "rev" },
            }],
        },
    }] })
}

fn rollup(pr: &mut Value, state: &str) {
    pr["commits"]["nodes"][0]["commit"]["statusCheckRollup"]["state"] = json!(state);
}

#[test]
fn the_point_begins_at_the_last_slot_of_the_previous_working_day() {
    let since = |now: &str| recap::point_since(paris(now), PARIS, &[17 * 60, 9 * 60, 14 * 60]);
    assert_eq!(
        since("2026-11-23T09:05"),
        Some(paris("2026-11-20T17:00")),
        "monday"
    );
    assert_eq!(
        since("2026-11-18T14:05"),
        Some(paris("2026-11-17T17:00")),
        "wednesday"
    );
    // Daylight saving ended on Sunday 2026-10-25: Friday 17:00 is not 72 hours before.
    let monday = paris("2026-10-26T09:05");
    assert_eq!(since("2026-10-26T09:05"), Some(paris("2026-10-23T17:00")));
    assert_ne!(
        since("2026-10-26T09:05"),
        Some(paris("2026-10-26T00:00") - 7 * 3_600_000)
    );
    assert_ne!(since("2026-10-26T09:05"), Some(monday - 72 * 3_600_000));
    assert_eq!(recap::point_since(monday, PARIS, &[]), None);
}

#[test]
fn a_merged_pr_without_any_fleet_event_opens_the_first_message_of_a_monday() {
    run(async {
        let o = observer(&SLOTS);
        o.at(MONDAY);
        o.scanned(o.clock.get() - MIN);
        // A closure before Friday's last slot is not part of it, whenever Fleet saw it.
        let stale = closed_node(32, "2026-11-20T15:59:59Z", true);
        let closed = closed_route(&[closed_node(31, "2026-11-21T10:00:00Z", true), stale], 2);
        // The part alone is posted: no PR is ready to announce.
        o.pass_with(&[], None, Some(closed)).await;
        let reports = o.reports();
        assert_eq!(reports.len(), 1);
        assert_eq!(
            point_of(&reports[0]),
            [(
                "moved".to_string(),
                "Org/Repo#31 Closed 31".to_string(),
                "merged".to_string()
            )]
        );
        let query =
            o.gh.calls()
                .iter()
                .filter_map(|call| call["argv"].as_array().cloned())
                .flatten()
                .filter_map(|arg| arg.as_str().map(String::from))
                .find(|arg| arg.starts_with("q=is:pr author:@me is:closed"))
                .expect("closed search");
        assert!(
            query.contains("closed:>=2026-11-20T16:00:00Z sort:updated-desc repo:org/repo"),
            "{query}"
        );
    });
}

#[test]
fn a_repo_outside_the_configured_orgs_gets_no_recap_and_no_closed_search() {
    run(async {
        let mut o = observer(&SLOTS);
        let clock = Rc::clone(&o.clock);
        o.prs = watching_in(
            &o.gh,
            &o.storage,
            &o.repo,
            Rc::new(move || clock.get()),
            &SLOTS,
            &["acmecompany"],
        );
        o.at(MONDAY);
        o.scanned(o.clock.get() - MIN);
        o.pass_with(&[green(7)], None, Some(merged_since_friday()))
            .await;
        assert!(o.reports().is_empty());
        assert!(
            !o.gh
                .calls()
                .iter()
                .filter_map(|call| call["argv"].as_array().cloned())
                .flatten()
                .any(|arg| arg.as_str().is_some_and(|arg| arg.contains("is:closed"))),
            "no closed search"
        );
    });
}

#[test]
fn a_closed_pr_is_a_line_even_when_it_was_closed_unmerged() {
    run(async {
        let o = observer(&SLOTS);
        o.scanned(o.clock.get() - MIN);
        let closed = closed_route(&[closed_node(31, "2026-11-17T17:30:00Z", false)], 1);
        o.pass_with(&[green(7)], None, Some(closed)).await;
        let report = &o.reports()[0];
        assert_eq!(point_of(report)[0].2, "closed");
        // The point comes first, the ready list after it.
        assert_eq!(report.body["items"][0]["section"], "moved");
        assert_eq!(report.body["items"][1]["section"], "ready");
    });
}

#[test]
fn open_prs_are_listed_from_the_answer_alone() {
    run(async {
        let o = observer(&SLOTS);
        o.scanned(o.clock.get() - MIN);
        let changes = node(1, |n| {
            n["latestOpinionatedReviews"] = json!({
                "nodes": [{ "id": "R0", "state": "CHANGES_REQUESTED", "submittedAt": "2026-11-18T07:00:00Z",
                    "commit": { "oid": HEAD }, "authorAssociation": "MEMBER",
                    "author": { "__typename": "User", "login": "rev" } }],
                "pageInfo": { "hasNextPage": false },
            });
        });
        let thread = node(2, |n| n["reviewThreads"] = open_thread());
        let inline_only = node(3, |n| {
            n["reviewThreads"] = open_thread();
            n["reviewThreads"]["nodes"][0]["isResolved"] = json!(true);
        });
        // Approved, with a red check rollup: one line, as approved.
        let approved_red = node(4, |n| {
            n["latestOpinionatedReviews"] = approved();
            rollup(n, "FAILURE");
        });
        let red = node(5, |n| rollup(n, "FAILURE"));
        let rerun = node(6, |n| rollup(n, "PENDING"));
        let both = node(7, |n| {
            n["latestOpinionatedReviews"] = approved();
            n["reviewThreads"] = open_thread();
            rollup(n, "FAILURE");
        });
        let other = node(8, |n| {
            n["author"] = json!({ "login": "someone" });
            rollup(n, "FAILURE");
        });
        let nodes = [
            changes,
            thread,
            inline_only,
            approved_red,
            red,
            rerun,
            both,
            other,
        ];
        o.pass_with(&nodes, None, Some(closed_route(&[], 0))).await;
        let lines: Vec<_> = point_of(&o.reports()[0])
            .into_iter()
            .map(|(_, label, note)| format!("{} {note}", label.split(' ').next().unwrap()))
            .collect();
        assert_eq!(
            lines,
            [
                // Feedback first (changes requested, then unresolved threads, in order) ...
                "Org/Repo#1 feedback to handle",
                "Org/Repo#2 feedback to handle",
                "Org/Repo#7 feedback to handle",
                // ... then approved, then red CI. #3 (resolved), #6 (running again) and
                // #8 (another author) are absent; #4 and #7 appear once.
                "Org/Repo#4 approved",
                "Org/Repo#5 red CI",
            ]
        );
    });
}

#[test]
fn a_general_comment_gives_the_same_lines_on_a_first_pass_and_on_a_later_one() {
    run(async {
        let commented = || {
            node(9, |n| {
                n["latestOpinionatedReviews"] = approved();
                n["comments"] = json!({ "nodes": [{
                    "id": "G1", "url": "https://github.com/Org/Repo/pull/9#g1", "body": "nice",
                    "createdAt": "2026-11-18T07:30:00Z",
                    "author": { "__typename": "User", "login": "rev" },
                }] });
            })
        };
        let first = observer(&SLOTS);
        first.scanned(first.clock.get() - MIN);
        first
            .pass_with(&[commented()], None, Some(closed_route(&[], 0)))
            .await;

        let later = observer(&SLOTS);
        later.at("2026-11-18T08:50");
        later.pass(&[commented()], None).await;
        assert!(later.reports().is_empty());
        later.at("2026-11-18T09:05");
        later.scanned(later.clock.get() - MIN);
        later
            .pass_with(&[commented()], None, Some(closed_route(&[], 0)))
            .await;

        let lines = point_of(&first.reports()[0]);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].2, "approved");
        assert_eq!(point_of(&later.reports()[0]), lines);
    });
}

#[test]
fn an_empty_point_and_no_ready_pr_post_nothing() {
    run(async {
        let o = observer(&SLOTS);
        o.scanned(o.clock.get() - MIN);
        o.pass_with(&[], None, Some(closed_route(&[], 0))).await;
        assert!(o.reports().is_empty());
        // A closed PR from before the window is not a line either.
        let o = observer(&SLOTS);
        o.scanned(o.clock.get() - MIN);
        let before = closed_route(&[closed_node(31, "2026-11-17T15:59:59Z", true)], 1);
        o.pass_with(&[], None, Some(before)).await;
        assert!(o.reports().is_empty());
    });
}

#[test]
fn more_than_ten_lines_are_cut_and_counted_from_githubs_total() {
    run(async {
        let nodes_of = |count: i64| -> Vec<Value> {
            (1..=count)
                .map(|n| closed_node(100 + n, "2026-11-17T18:00:00Z", true))
                .collect()
        };
        for (page, total, more) in [(15, 15, "5 more"), (30, 35, "25 more")] {
            let o = observer(&SLOTS);
            o.scanned(o.clock.get() - MIN);
            o.pass_with(
                &[green(7)],
                None,
                Some(closed_route(&nodes_of(page), total)),
            )
            .await;
            let lines = point_of(&o.reports()[0]);
            assert_eq!(lines.len(), 11, "ten lines and the count");
            assert_eq!(lines[10].1, more);
            assert_eq!(lines[10].0, "moved");
            let items = o.reports()[0].body["items"].as_array().unwrap().clone();
            assert_eq!(
                items.iter().filter(|i| i["url"].is_string()).count(),
                11,
                "10 + ready"
            );
        }
        // Exactly ten: no count.
        let o = observer(&SLOTS);
        o.scanned(o.clock.get() - MIN);
        o.pass_with(&[], None, Some(closed_route(&nodes_of(10), 10)))
            .await;
        assert_eq!(point_of(&o.reports()[0]).len(), 10);
    });
}

#[test]
fn the_point_is_one_rich_text_block_whatever_the_count() {
    let (storage, _dir) = storage();
    let titles: Vec<String> = vec!["<!channel> `x`".to_string(); 3];
    let prs = ready_prs(&titles, NOW);
    let ready = recap::ready(&prs, &none(), NOW);
    let closed: Vec<recap::Closed> = (1..=15)
        .map(|n| recap::Closed {
            repo: "Org/Repo".into(),
            branch: String::new(),
            fork: false,
            number: n,
            url: format!("https://github.com/Org/Repo/pull/{}", 100 + n),
            title: "<!channel> `y` éééé".into(),
            closed_at: NOW,
            merged: n % 2 == 0,
        })
        .collect();
    let search = recap::ClosedSearch {
        total: 15,
        prs: closed,
    };
    let point = recap::point(Some(&search), 0, &prs);
    let message = recap::message(&ready, 0, 3, 30, &point).expect("message");
    let slot = slot_at(paris("2026-11-18T09:05"), PARIS, &SLOTS).expect("slot");
    storage
        .record_report(
            "R1",
            &slot.subject(),
            &recap::body(&slot, &message, CHANNEL),
            &iso_string(NOW),
        )
        .expect("record");
    let event = storage.event("R1").expect("read").expect("event");
    let rendered = event_message(
        &EventCard {
            verify_automation: false,
            event: &event,
            draft: false,
            thread: None,
            mode: SlackMode::Buttons,
        },
        0,
    );
    let blocks = rendered["blocks"].as_array().expect("blocks");
    assert_eq!(
        blocks.iter().filter(|b| b["type"] == "rich_text").count(),
        1
    );
    let text = blocks[1].to_string();
    assert_eq!(text.matches("\"type\":\"link\"").count(), 13);
    assert!(text.contains("5 more"));
    assert!(text.contains("Merged or closed since the last working day"));
    assert!(text.contains("<!channel> `y` éééé"), "plain text");
    assert!(!rendered["text"].as_str().unwrap().contains("<!channel>"));
}

fn mark_posted(o: &Observer, id: &str) {
    o.storage
        .insert_slack_post(&fleet::storage::db::NewSlackPost {
            channel: "D1".into(),
            ts: "1.1".into(),
            kind: fleet::storage::db::SlackKind::Event,
            item: id.into(),
            thread: None,
            generation: String::new(),
            posted_at: iso_string(o.clock.get()),
        })
        .expect("post");
}

#[test]
fn the_part_rides_on_the_first_message_delivered_that_day() {
    run(async {
        let answer = || {
            Some(closed_route(
                &[closed_node(31, "2026-11-17T18:00:00Z", true)],
                1,
            ))
        };
        // (what became of the 09:00 evaluation, whether the 14:00 message carries the part)
        for (case, carries) in [
            ("posted", false),
            ("recorded and never sent", true),
            ("sent, and the send mark expired", true),
            ("empty", true),
            ("slept", true),
        ] {
            let o = observer(&SLOTS);
            o.scanned(o.clock.get() - MIN);
            match case {
                "empty" => {
                    o.pass_with(&[], None, Some(closed_route(&[], 0))).await;
                    assert!(o.reports().is_empty());
                }
                "slept" => {}
                _ => {
                    o.pass_with(&[green(7)], None, answer()).await;
                    let morning = o.reports().remove(0);
                    assert_eq!(point_of(&morning).len(), 1, "09:00 carries it");
                    match case {
                        "posted" => mark_posted(&o, &morning.id),
                        "sent, and the send mark expired" => o
                            .storage
                            .begin_slack_sending(
                                fleet::storage::db::SlackKind::Event,
                                &morning.id,
                                "",
                                "D1",
                                &iso_string(o.clock.get()),
                            )
                            .expect("mark"),
                        _ => {}
                    }
                }
            }
            o.at("2026-11-18T14:05");
            o.scanned(o.clock.get() - MIN);
            o.pass_with(&[green(7), green(8)], None, answer()).await;
            let afternoon = o
                .reports()
                .into_iter()
                .find(|r| r.subject == "pr-recap:2026-11-18T14:00")
                .expect("14:00 recap");
            assert_eq!(point_of(&afternoon).len(), usize::from(carries), "{case}");
        }
    });
}

#[test]
fn a_closed_pr_search_is_retried_once_then_given_up_with_a_note() {
    run(async {
        let ok = || Some(merged_since_friday());
        // Fails once, answers at the next pass: the list is there.
        let o = observer(&SLOTS);
        o.at(MONDAY);
        o.scanned(o.clock.get() - MIN);
        o.pass_with(&[green(7)], None, Some(closed_fails())).await;
        assert!(o.reports().is_empty(), "retried at the next pass");
        o.clock.set(o.clock.get() + 2 * MIN);
        o.scanned(o.clock.get() - MIN);
        o.pass_with(&[green(7)], None, ok()).await;
        assert_eq!(point_of(&o.reports()[0]).len(), 1);

        // Fails twice: the message goes without the list and says so.
        let o = observer(&SLOTS);
        o.at(MONDAY);
        o.scanned(o.clock.get() - MIN);
        o.pass_with(&[green(7)], None, Some(closed_fails())).await;
        o.clock.set(o.clock.get() + 2 * MIN);
        o.scanned(o.clock.get() - MIN);
        o.pass_with(&[green(7)], None, Some(closed_fails())).await;
        let report = &o.reports()[0];
        assert!(point_of(report).is_empty());
        let items = report.body["items"].as_array().unwrap();
        assert_eq!(
            items[0]["section"], "ready",
            "the ready list is not dropped"
        );
        assert!(
            items.last().unwrap()["label"]
                .as_str()
                .unwrap()
                .contains("could not be read")
        );

        // Fails once, and the next pass is after the end of the window: nothing is posted,
        // and the next slot carries the point.
        let o = observer(&SLOTS);
        o.at(MONDAY);
        o.scanned(o.clock.get() - MIN);
        o.pass_with(&[green(7)], None, Some(closed_fails())).await;
        o.at("2026-11-23T13:45");
        o.scanned(o.clock.get() - MIN);
        o.pass_with(&[green(7)], None, ok()).await;
        assert!(o.reports().is_empty(), "outside any window");
        o.at("2026-11-23T14:05");
        o.scanned(o.clock.get() - MIN);
        o.pass_with(&[green(7)], None, ok()).await;
        let report = &o.reports()[0];
        assert_eq!(report.subject, "pr-recap:2026-11-23T14:00");
        assert_eq!(point_of(report).len(), 1);
    });
}

#[test]
fn a_page_of_threads_not_read_counts_as_feedback_and_yesterdays_post_counts_for_nothing() {
    run(async {
        let o = observer(&SLOTS);
        o.scanned(o.clock.get() - MIN);
        // Threads beyond the first page are unknown: treated as open, as the observer does.
        let paged = node(1, |n| {
            n["reviewThreads"] = json!({ "nodes": [], "pageInfo": { "hasNextPage": true } });
        });
        // Yesterday's recap was posted: today's part is still due.
        let yesterday = "pr-recap:2026-11-17T14:00";
        o.storage
            .record_report(
                "OLD",
                yesterday,
                &json!({ "agent": "fleet" }),
                &iso_string(o.clock.get() - DAY),
            )
            .expect("old");
        mark_posted(&o, "OLD");
        o.pass_with(&[paged], None, Some(closed_route(&[], 0)))
            .await;
        let today = o
            .reports()
            .into_iter()
            .find(|r| r.subject == "pr-recap:2026-11-18T09:00")
            .expect("today's recap");
        assert_eq!(point_of(&today)[0].2, "feedback to handle");
    });
}

#[test]
fn slow_pagination_past_search_freshness_records_no_stale_recap() {
    run(async {
        let t0 = paris("2026-11-18T09:05");
        let page1 = json!({ "data": {
            "viewer": { "login": "tonours" },
            "search": {
                "issueCount": 2,
                "pageInfo": { "hasNextPage": true, "endCursor": "CUR-1" },
                "nodes": [green(7)],
            },
        } })
        .to_string();
        let page2 = json!({ "data": {
            "viewer": { "login": "tonours" },
            "search": {
                "issueCount": 2,
                "pageInfo": { "hasNextPage": false, "endCursor": null },
                "nodes": [green(8)],
            },
        } })
        .to_string();

        for (elapsed_ms, want_reports) in [(150_000, 0), (10_000, 1)] {
            let o = observer(&SLOTS);
            let marker_dir = temp_dir();
            let marker = marker_dir.path().join("page2-hit");
            let marker_clock = marker.clone();
            let prs = watching_in(
                &o.gh,
                &o.storage,
                &o.repo,
                Rc::new(move || {
                    if marker_clock.exists() {
                        t0 + elapsed_ms
                    } else {
                        t0
                    }
                }),
                &SLOTS,
                &[],
            );
            o.scanned(t0 - MIN);
            o.gh.set(&json!({
                "routes": [
                    closed_route(&[], 0),
                    { "argv": ["api", "graphql"], "once": true, "stdout": page1 },
                    {
                        "argv": ["api", "graphql"],
                        "once": true,
                        "stdout": page2,
                        "writes": [{ "path": marker, "text": "1" }],
                    },
                ],
            }));
            prs.pass().await.expect("pass");
            assert_eq!(o.reports().len(), want_reports, "elapsed_ms={elapsed_ms}");
        }
    });
}

#[test]
fn an_approval_on_an_older_commit_still_classes_as_approved() {
    let pr = one(|n| {
        n["latestOpinionatedReviews"] = json!({
            "pageInfo": { "hasNextPage": false },
            "nodes": [{
                "id": "APP-OLD",
                "state": "APPROVED",
                "submittedAt": "2026-11-18T08:00:00Z",
                "commit": { "oid": "b".repeat(40) },
                "authorAssociation": "MEMBER",
                "author": { "__typename": "User", "login": "alice" },
            }],
        });
    });
    assert_eq!(recap::open_state(&pr), Some("approved"));
}
