//! Tests for reading `review-watch` into `ReviewWatch` and serving it on
//! the board and exchange context.

mod common;
#[path = "common/platform.rs"]
mod platform;
#[path = "common/sessions.rs"]
mod sessions;

use common::support;
use common::{temp_dir, text};
use fleet::daemon::daemon::start_daemon;
use fleet::sources::review_watch::{
    ReviewPr, ReviewSource, ReviewState, ReviewWatch, WatcherHealth, read_watchers,
};
use fleet::sources::watcher::WatchHealth;
use serde_json::json;
use std::fs;
use tempfile::TempDir;

const NOW: i64 = 1_792_231_200_000;
const NOW_S: i64 = NOW / 1000;
const SHA: &str = "0123456789abcdef0123456789abcdef01234567";
const OTHER: &str = "fedcba9876543210fedcba9876543210fedcba98";
const OWN: &str = "skipped own pull request";

fn watcher_key(reference: &str, head: &str) -> String {
    format!("{reference}|validator|{head}")
}

/// A healthy watcher folder with a fresh cursor.
fn watcher_dir(runs: &[(&str, &str, &str, i64)], seen: &[(&str, &str, i64)]) -> TempDir {
    let dir = temp_dir();
    fs::write(dir.path().join("mode"), "auto\n").expect("mode");
    let runs: serde_json::Map<String, serde_json::Value> = runs
        .iter()
        .map(|(reference, head, state, since)| {
            (
                watcher_key(reference, head),
                json!({"ref": reference, "skill": "validator", "head": head,
                       "state": state, "since": since, "log": null}),
            )
        })
        .collect();
    let seen: serde_json::Map<String, serde_json::Value> = seen
        .iter()
        .map(|(reference, decision, at)| {
            (
                (*reference).to_string(),
                json!({"head": SHA, "decision": decision, "at": at}),
            )
        })
        .collect();
    let state = json!({"cursor": NOW_S - 60, "runs": runs, "seen": seen});
    fs::write(dir.path().join("state.json"), state.to_string()).expect("state");
    dir
}

fn read(watcher: &TempDir) -> (Vec<ReviewPr>, usize, usize, Vec<WatcherHealth>) {
    match read_watchers(Some(&text(watcher.path())), NOW).expect("watching") {
        ReviewWatch::Watching {
            prs,
            more,
            watched,
            watchers,
            ..
        } => (prs, more, watched, watchers),
        ReviewWatch::Failed { error, .. } => panic!("{error}"),
    }
}

fn row<'a>(prs: &'a [ReviewPr], repo: &str, number: u64) -> Vec<&'a ReviewPr> {
    prs.iter()
        .filter(|pr| pr.repo == repo && pr.number == number)
        .collect()
}

#[test]
fn unconfigured_watcher_returns_none() {
    assert_eq!(read_watchers(None, NOW), None);
}

// it: own PRs decided `skipped own pull request` by the review watcher are omitted
#[test]
fn own_prs_set_aside_by_the_review_watcher_are_omitted() {
    let watcher = watcher_dir(
        &[
            ("o/r#1", OTHER, "running", NOW_S - 100),
            ("o/r#2", OTHER, "running", NOW_S - 100),
            ("o/r#5", OTHER, "running", NOW_S - 1000),
            ("o/r#6", OTHER, "running", NOW_S - 10),
        ],
        &[
            ("o/r#1", OWN, NOW_S - 50),
            ("o/r#5", OWN, NOW_S - 10),
            ("o/r#6", OWN, NOW_S - 1000),
        ],
    );
    let (prs, more, watched, _) = read(&watcher);
    assert!(row(&prs, "o/r", 1).is_empty());
    assert!(row(&prs, "o/r", 5).is_empty());
    assert!(row(&prs, "o/r", 6).is_empty());
    let foreign = row(&prs, "o/r", 2);
    assert_eq!(foreign.len(), 1);
    assert_eq!(
        (
            foreign[0].source,
            foreign[0].sha.as_deref(),
            foreign[0].state
        ),
        (ReviewSource::Watcher, Some(OTHER), ReviewState::Running)
    );
    assert_eq!((prs.len(), more, watched), (1, 0, 1));
}

// it: refs differing only by case collide and the row with the greater since stays
#[test]
fn watcher_rows_differing_by_case_keep_the_most_recent() {
    let watcher = watcher_dir(
        &[
            ("O/R#7", SHA, "done", NOW_S - 10),
            ("o/r#7", OTHER, "running", NOW_S - 500),
        ],
        &[],
    );
    let (prs, _, _, _) = read(&watcher);
    assert_eq!(prs.len(), 1);
    assert_eq!(prs[0].state, ReviewState::Done);
}

// it: watcher done, failed and queued states map directly through the reader
#[test]
fn watcher_states_map_directly_through_the_reader() {
    let watcher = watcher_dir(
        &[
            ("o/r#1", SHA, "done", NOW_S - 10),
            ("o/r#2", SHA, "failed", NOW_S - 10),
            ("o/r#3", SHA, "queued", NOW_S - 10),
        ],
        &[],
    );
    let (prs, _, _, _) = read(&watcher);
    assert_eq!(row(&prs, "o/r", 1)[0].state, ReviewState::Done);
    assert_eq!(row(&prs, "o/r", 2)[0].state, ReviewState::Failed);
    assert_eq!(row(&prs, "o/r", 3)[0].state, ReviewState::Queued);
}

// it: a missing watcher folder reports unavailable health with zero rows
#[test]
fn a_missing_watcher_folder_reports_unavailable_health() {
    let gone = temp_dir();
    let missing = text(&gone.path().join("nowhere"));
    let missing_watch = read_watchers(Some(&missing), NOW).expect("watching");
    assert!(
        !missing_watch.is_readable(),
        "missing acmeco dir must not count as a fresh source read"
    );
    let ReviewWatch::Watching {
        prs,
        watchers,
        more,
        watched,
        ..
    } = missing_watch
    else {
        panic!("missing acmeco dir must still return Watching with Unavailable health");
    };
    assert_eq!((prs.len(), more, watched), (0, 0, 0));
    assert_eq!(
        watchers,
        vec![WatcherHealth {
            name: ReviewSource::Watcher,
            health: WatchHealth::Unavailable,
            last_tick: None,
        }]
    );
    // An unreadable state.json is also not a readable source, even when mode=off or paused.
    let broken = temp_dir();
    fs::write(broken.path().join("mode"), "auto\n").expect("mode");
    fs::write(broken.path().join("state.json"), "{bad").expect("bad json");
    assert!(
        !read_watchers(Some(&text(broken.path())), NOW)
            .expect("watching")
            .is_readable()
    );
    fs::write(broken.path().join("mode"), "off\n").expect("off");
    assert!(
        !read_watchers(Some(&text(broken.path())), NOW)
            .expect("watching")
            .is_readable(),
        "mode=off must not mask an unreadable state.json"
    );
    fs::write(broken.path().join("mode"), "auto\n").expect("auto");
    fs::write(broken.path().join("paused"), "").expect("paused");
    assert!(
        !read_watchers(Some(&text(broken.path())), NOW)
            .expect("watching")
            .is_readable(),
        "paused must not mask an unreadable state.json"
    );
}

// it: the review watcher carries ok, off and stale health with its cursor timestamp
#[test]
fn the_review_watcher_carries_its_health() {
    let watcher = watcher_dir(&[], &[]);
    assert!(
        read_watchers(Some(&text(watcher.path())), NOW)
            .expect("watching")
            .is_readable()
    );
    let (_, _, _, watchers) = read(&watcher);
    assert_eq!(
        watchers,
        vec![WatcherHealth {
            name: ReviewSource::Watcher,
            health: WatchHealth::Ok,
            last_tick: Some((NOW_S - 60) * 1000),
        }]
    );
    fs::write(watcher.path().join("mode"), "off\n").expect("off");
    let (_, _, _, watchers) = read(&watcher);
    assert_eq!(watchers[0].health, WatchHealth::Off);
    fs::write(watcher.path().join("mode"), "auto\n").expect("auto");
    let stale = json!({"cursor": NOW_S - 3600, "runs": {}, "seen": {}});
    fs::write(watcher.path().join("state.json"), stale.to_string()).expect("stale");
    let (_, _, _, watchers) = read(&watcher);
    assert_eq!(
        (watchers[0].health, watchers[0].last_tick),
        (WatchHealth::Stale, Some((NOW_S - 3600) * 1000))
    );
}

// it: the list is cut to 100 rows, keeping the most recent and counting the rest
#[test]
fn the_list_is_cut_to_100_rows_keeping_the_most_recent() {
    let refs: Vec<(String, i64)> = (1..=130)
        .map(|n| (format!("o/f#{n}"), NOW_S - 3600 - n))
        .collect();
    let runs: Vec<(&str, &str, &str, i64)> = refs
        .iter()
        .map(|(reference, since)| (reference.as_str(), OTHER, "running", *since))
        .collect();
    let owns: Vec<String> = (1..=20).map(|n| format!("o/s#{n}")).collect();
    let seen: Vec<(&str, &str, i64)> = owns.iter().map(|r| (r.as_str(), OWN, NOW_S - 5)).collect();
    let watcher = watcher_dir(&runs, &seen);
    let (prs, more, watched, _) = read(&watcher);
    assert_eq!((prs.len(), more, watched), (100, 30, 130));
    assert!(prs.iter().all(|pr| pr.repo != "o/s"));
    let kept: Vec<u64> = prs.iter().map(|pr| pr.number).collect();
    assert_eq!(kept, (1..=100).collect::<Vec<u64>>());
}

// it: serves watcher reviews in fleet context and the board, and pr-shepherd answers an ask from them
#[test]
fn serves_the_reviews_in_fleet_context_and_the_board_and_pr_shepherd_answers_an_ask_from_them() {
    support::run(async {
        let now_s = fleet::time::now_ms() / 1000;
        let watcher = watcher_dir(
            &[
                ("o/d#1", SHA, "done", now_s - 30),
                ("o/d#2", SHA, "queued", now_s - 20),
            ],
            &[],
        );
        let state = json!({
            "cursor": now_s - 10,
            "runs": {
                watcher_key("o/d#1", SHA): {"ref": "o/d#1", "skill": "validator", "head": SHA, "state": "done", "since": now_s - 30, "log": null},
                watcher_key("o/d#2", SHA): {"ref": "o/d#2", "skill": "validator", "head": SHA, "state": "queued", "since": now_s - 20, "log": null},
            },
            "seen": {},
        });
        fs::write(watcher.path().join("state.json"), state.to_string()).expect("state");
        let fake = platform::install_fake_harness(watcher.path());
        let fleet = common::write_fleet(common::FleetFixture {
            toml: Some(format!(
                "timezone = \"Europe/Paris\"\n[binaries]\nnode = \"{}\"\nherdr = \"{}\"\nclaude = \"{}\"\n[sources]\nreview-watch = \"{}\"\n",
                platform::node_path().display(),
                fake.display(),
                fake.display(),
                text(watcher.path())
            )),
            agents: common::files(&[
                (
                    "main.md",
                    &common::agent_file(
                        "harness:\n  kind: claude\ncanAsk: [pr-shepherd]",
                        "You lead.",
                    ),
                ),
                (
                    "pr-shepherd.md",
                    &common::agent_file(
                        "harness:\n  kind: claude",
                        "reviews You watch PRs through review-watch.",
                    ),
                ),
            ]),
            ..common::FleetFixture::default()
        });
        let setup = support::Setup::with_fleet(fleet);
        let daemon = start_daemon(setup.options()).await.expect("start");
        let files = sessions::Files::new();
        let ask = files.file("Where are my reviews?");
        let (ran, _) = sessions::session(
            &daemon,
            Some("main"),
            &[sessions::argv(&[
                "fleet",
                "ask",
                "pr-shepherd",
                "--request-file",
                &ask,
                "--wait",
            ])],
        )
        .await;
        let answered = ran[0].json();
        assert_eq!(answered["to"], json!("pr-shepherd"));
        assert_eq!(answered["status"], json!("answered"));
        assert_eq!(answered["answer"], json!("o/d#1 done\no/d#2 queued"));
        let board = support::call(&daemon.socket_path, json!({"method": "board"})).await;
        let reviews = &board["result"]["reviews"];
        assert_eq!(reviews["dir"], json!(text(watcher.path())));
        assert_eq!(reviews["watched"], json!(2));
        assert_eq!(reviews["prs"][0]["number"], json!(1));
        assert_eq!(reviews["prs"][0]["state"], json!("done"));
        assert_eq!(reviews["prs"][1]["number"], json!(2));
        assert_eq!(reviews["prs"][1]["state"], json!("queued"));
        let context = support::call(&daemon.socket_path, json!({"method": "context"})).await;
        assert_eq!(context["result"]["reviews"], *reviews);
        daemon.stop().await.expect("stop");
    });
}

// it: the watcher source and its health serialize as `watcher`
#[test]
fn the_watcher_source_serializes_as_watcher() {
    assert_eq!(
        serde_json::to_value(ReviewSource::Watcher).expect("source"),
        json!("watcher")
    );
    let watcher = watcher_dir(&[], &[]);
    let health = read_watchers(Some(&text(watcher.path())), NOW).expect("watching");
    let wire = serde_json::to_value(&health).expect("wire");
    assert_eq!(wire["watchers"][0]["name"], json!("watcher"), "{wire}");
}

#[test]
fn configured_orgs_apply_before_the_watcher_cut() {
    let foreign = (1..=105)
        .map(|i| format!("ForestAdmin-labs/api#{i}"))
        .collect::<Vec<_>>();
    let mut runs = foreign
        .iter()
        .map(|repo| (repo.as_str(), SHA, "done", NOW_S - 10))
        .collect::<Vec<_>>();
    runs.push(("forestadmin/api#1", SHA, "running", NOW_S - 300));
    let watcher = watcher_dir(&runs, &[]);
    let scoped = fleet::sources::review_watch::read_watchers_in_orgs(
        Some(&text(watcher.path())),
        NOW,
        &["ForestAdmin".into()],
    );
    let Some(ReviewWatch::Watching {
        prs, more, watched, ..
    }) = scoped
    else {
        panic!("no watcher")
    };
    assert_eq!((prs.len(), more, watched), (1, 0, 1));
    assert_eq!(prs[0].repo, "forestadmin/api");
}
