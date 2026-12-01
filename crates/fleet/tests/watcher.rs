//! The review watcher's folder: health and the one-row-per-PR queue rule.

mod common;

use common::temp_dir;
use fleet::sources::watcher::{WatchHealth, WatchRow, WatchSnapshot, WatchState, read};
use fleet::time::iso_string;
use serde_json::{Value, json};
use std::fs::{self, File, FileTimes};
use std::os::unix::fs::symlink;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, UNIX_EPOCH};

const NOW_S: i64 = 1_792_231_200;
const NOW: i64 = NOW_S * 1000;
const HOUR: i64 = 3600;
const A: &str = "0123456789abcdef0123456789abcdef01234567";
const B: &str = "fedcba9876543210fedcba9876543210fedcba98";

fn run(reference: &str, skill: &str, head: &str, state: &str, since: i64) -> Value {
    json!({"ref": reference, "skill": skill, "head": head, "state": state, "since": since, "log": null})
}

fn key(value: &Value) -> String {
    format!(
        "{}|{}|{}",
        value["ref"].as_str().unwrap(),
        value["skill"].as_str().unwrap(),
        value["head"].as_str().unwrap()
    )
}

fn runs_of(list: &[Value]) -> Value {
    Value::Object(list.iter().map(|r| (key(r), r.clone())).collect())
}

/// A healthy folder holding `state` with a fresh cursor.
fn folder(state: &Value) -> tempfile::TempDir {
    let dir = temp_dir();
    fs::write(dir.path().join("mode"), "auto\n").unwrap();
    fs::write(dir.path().join("state.json"), state.to_string()).unwrap();
    dir
}

fn state_with(runs: &[Value]) -> Value {
    json!({"cursor": NOW_S - 60, "runs": runs_of(runs)})
}

fn rows(state: &Value) -> Vec<WatchRow> {
    let dir = folder(state);
    let snapshot = read(dir.path(), NOW);
    assert_eq!(snapshot.health, WatchHealth::Ok);
    snapshot.rows
}

fn state_of(rows: &[WatchRow], number: u64) -> Option<WatchState> {
    rows.iter().find(|r| r.number == number).map(|r| r.state)
}

fn health_of(state: &Value) -> WatchHealth {
    read(folder(state).path(), NOW).health
}

#[test]
fn maps_every_state_of_a_run() {
    let list = [
        run("acme/widgets#1", "validator", A, "queued", NOW_S - 100),
        run("acme/widgets#2", "validator", A, "starting", NOW_S - 100),
        run("acme/widgets#3", "validator", A, "running", NOW_S - 100),
        run("acme/widgets#4", "validator", A, "done", NOW_S - 100),
        run("acme/widgets#5", "validator", A, "failed", NOW_S - 100),
    ];
    let rows = rows(&state_with(&list));
    assert_eq!(state_of(&rows, 1), Some(WatchState::Queued));
    assert_eq!(state_of(&rows, 2), Some(WatchState::Running));
    assert_eq!(state_of(&rows, 3), Some(WatchState::Running));
    assert_eq!(state_of(&rows, 4), Some(WatchState::Done));
    assert_eq!(state_of(&rows, 5), Some(WatchState::Failed));
}

#[test]
fn a_skip_replaces_queued_settling_and_failed_but_not_done() {
    let mut state = state_with(&[
        run("acme/widgets#1", "validator", A, "failed", NOW_S - 100),
        run("acme/widgets#2", "validator", A, "done", NOW_S - 100),
    ]);
    state["skips"] =
        json!({format!("acme/widgets#1@{A}"): "too big", format!("acme/widgets#2@{A}"): "too big"});
    let rows = rows(&state);
    assert_eq!(rows[0].state, WatchState::Skipped);
    assert_eq!(rows[0].reason.as_deref(), Some("too big"));
    assert_eq!(rows[1].state, WatchState::Done);
}

// it: solo skips of one PR keep file order, as the watcher's to_entries does
#[test]
fn solo_skips_keep_file_order() {
    let mut state = state_with(&[]);
    state["skips"] =
        json!({format!("acme/widgets#1@{B}"): "first", format!("acme/widgets#1@{A}"): "second"});
    let rows = rows(&state);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].reason.as_deref(), Some("first"));
}

#[test]
fn an_old_running_run_and_a_newer_done_run_give_done() {
    let list = [
        run("acme/widgets#12", "validator", A, "running", NOW_S - 2000),
        run("acme/widgets#12", "verify-fixes", B, "done", NOW_S - 1000),
    ];
    let rows = rows(&state_with(&list));
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].state, WatchState::Done);
    assert_eq!(rows[0].head.as_deref(), Some(B));
    assert_eq!(rows[0].skill.as_deref(), Some("verify-fixes"));
}

#[test]
fn a_solo_skip_gives_the_running_run_or_else_the_skip() {
    let mut state = state_with(&[
        run("acme/widgets#1", "validator", A, "running", NOW_S - 2000),
        run("acme/widgets#1", "validator", B, "done", NOW_S - 100),
        run("acme/widgets#2", "validator", A, "done", NOW_S - 100),
    ]);
    state["skips"] = json!({"acme/widgets#1@aaaaaaa": "draft", "acme/widgets#2@bbbbbbb": "draft"});
    let rows = rows(&state);
    assert_eq!(rows[0].state, WatchState::Running);
    assert_eq!(rows[1].state, WatchState::Skipped);
    assert_eq!(rows[1].reason.as_deref(), Some("draft"));
}

#[test]
fn a_done_run_past_the_cutoff_is_absent_and_closed_wins_over_since() {
    let mut old_end = run("acme/widgets#1", "validator", A, "done", NOW_S - 13 * HOUR);
    old_end["closed"] = json!(NOW_S - 13 * HOUR);
    let mut closed_late = run("acme/widgets#2", "validator", A, "done", NOW_S - 13 * HOUR);
    closed_late["closed"] = json!(NOW_S - 11 * HOUR);
    let fresh = run("acme/widgets#3", "validator", A, "done", NOW_S - 11 * HOUR);
    let rows = rows(&state_with(&[old_end, closed_late, fresh]));
    assert_eq!(state_of(&rows, 1), None);
    assert_eq!(state_of(&rows, 2), Some(WatchState::Done));
    assert_eq!(state_of(&rows, 3), Some(WatchState::Done));
}

#[test]
fn seen_decisions_are_rows_and_their_state_is_the_decision() {
    let mut state = state_with(&[]);
    state["seen"] = json!({
        "acme/widgets#7": {"head": A, "decision": "skipped own pull request", "at": NOW_S - 10},
        "acme/widgets#8": {"head": A, "decision": "settling", "at": NOW_S - 10}
    });
    let snapshot = read(folder(&state).path(), NOW);
    assert_eq!(snapshot.rows[0].state, WatchState::Skipped);
    assert_eq!(snapshot.rows[0].reason.as_deref(), Some("own pull request"));
    assert_eq!(snapshot.rows[1].state, WatchState::Settling);
    assert_eq!(snapshot.seen.len(), 2);
}

#[test]
fn an_idle_watcher_with_a_fresh_cursor_is_ok_whatever_tick_log_says() {
    let dir = folder(&state_with(&[]));
    let log = dir.path().join("tick.log");
    fs::write(&log, "old\n").unwrap();
    File::options()
        .write(true)
        .open(&log)
        .unwrap()
        .set_times(
            FileTimes::new().set_modified(UNIX_EPOCH + Duration::from_secs((NOW_S - HOUR) as u64)),
        )
        .unwrap();
    let snapshot = read(dir.path(), NOW);
    assert_eq!(snapshot.health, WatchHealth::Ok);
    assert_eq!(snapshot.last_tick, Some((NOW_S - 60) * 1000));
}

#[test]
fn a_cursor_older_than_900_seconds_is_stale() {
    let mut state = state_with(&[]);
    state["cursor"] = json!(NOW_S - 900);
    assert_eq!(health_of(&state), WatchHealth::Ok);
    state["cursor"] = json!(NOW_S - 901);
    assert_eq!(health_of(&state), WatchHealth::Stale);
}

#[test]
fn paused_wins_over_off_and_stale() {
    let mut state = state_with(&[]);
    state["cursor"] = json!(NOW_S - HOUR);
    let dir = folder(&state);
    assert_eq!(read(dir.path(), NOW).health, WatchHealth::Stale);
    fs::write(dir.path().join("paused"), "").unwrap();
    assert_eq!(read(dir.path(), NOW).health, WatchHealth::Paused);
    for mode in ["", "manual\n", "autoo\n"] {
        fs::write(dir.path().join("mode"), mode).unwrap();
        assert_eq!(
            read(dir.path(), NOW).health,
            WatchHealth::Paused,
            "{mode:?}"
        );
    }
    fs::write(dir.path().join("mode"), "terminal\n").unwrap();
    assert_eq!(read(dir.path(), NOW).health, WatchHealth::Paused);
    fs::remove_file(dir.path().join("mode")).unwrap();
    assert_eq!(read(dir.path(), NOW).health, WatchHealth::Paused);
    fs::remove_file(dir.path().join("paused")).unwrap();
    assert_eq!(read(dir.path(), NOW).health, WatchHealth::Off);
}

#[test]
fn a_missing_folder_is_unavailable() {
    let dir = temp_dir();
    let snapshot = read(&dir.path().join("nope"), NOW);
    assert_eq!(snapshot.health, WatchHealth::Unavailable);
    assert!(snapshot.rows.is_empty());
}

#[test]
fn a_wrong_structure_is_unreadable() {
    let cases = [
        json!({}),
        json!({"cursor": NOW_S}),
        json!({"runs": {}}),
        json!({"cursor": "now", "runs": {}}),
        json!({"cursor": NOW_S, "runs": []}),
        json!({"cursor": NOW_S, "runs": {}, "skips": []}),
        json!({"cursor": NOW_S, "runs": {}, "seen": "x"}),
        json!({"cursor": NOW_S, "runs": {}, "needs_person": []}),
        json!([]),
    ];
    for case in cases {
        assert_eq!(health_of(&case), WatchHealth::Unreadable, "{case}");
    }
    let dir = folder(&json!({}));
    fs::write(dir.path().join("state.json"), "{not json").unwrap();
    assert_eq!(read(dir.path(), NOW).health, WatchHealth::Unreadable);
    let dir = folder(&json!({}));
    fs::remove_file(dir.path().join("state.json")).unwrap();
    assert_eq!(read(dir.path(), NOW).health, WatchHealth::Unreadable);
}

#[test]
fn absent_optional_maps_are_empty() {
    let snapshot = read(folder(&state_with(&[])).path(), NOW);
    assert_eq!(snapshot.health, WatchHealth::Ok);
    assert!(
        snapshot.skips.is_empty() && snapshot.seen.is_empty() && snapshot.needs_person.is_empty()
    );
}

#[test]
fn a_run_without_a_required_field_is_dropped_and_counted() {
    let mut headless = run("acme/widgets#1", "validator", A, "running", NOW_S - 10);
    headless.as_object_mut().unwrap().remove("head");
    let mut bad_ref = run("not a ref", "validator", A, "running", NOW_S - 10);
    bad_ref["ref"] = json!("../x#1");
    let good = run("acme/widgets#2", "validator", A, "running", NOW_S - 10);
    let state = json!({"cursor": NOW_S, "runs": {"a": headless, "b": bad_ref, "c": good}});
    let snapshot = read(folder(&state).path(), NOW);
    assert_eq!(snapshot.health, WatchHealth::Ok);
    assert_eq!(snapshot.skipped_entries, 2);
    assert_eq!(snapshot.rows.len(), 1);
    assert_eq!(snapshot.runs.len(), 1);
}

#[test]
fn an_unknown_state_and_a_text_timestamp_are_kept_as_unknown_and_none() {
    let mut weird = run("acme/widgets#1", "validator", A, "exploded", NOW_S);
    weird["since"] = json!("yesterday");
    let snapshot = read(folder(&state_with(&[weird])).path(), NOW);
    assert_eq!(snapshot.rows[0].state, WatchState::Unknown);
    assert_eq!(snapshot.rows[0].reason.as_deref(), Some("exploded"));
    assert_eq!(snapshot.rows[0].since, None);
}

#[test]
fn state_json_over_1_mib_or_a_symlink_is_unreadable() {
    let dir = folder(&state_with(&[]));
    let path = dir.path().join("state.json");
    let pad = "x".repeat(1024 * 1024);
    let body = format!("{{\"cursor\":{NOW_S},\"runs\":{{}},\"pad\":\"{pad}\"}}");
    assert!(body.len() > 1024 * 1024);
    fs::write(&path, &body).unwrap();
    assert_eq!(read(dir.path(), NOW).health, WatchHealth::Unreadable);
    // exactly 1 MiB still parses
    let spare = body.len() - 1024 * 1024;
    let body = format!(
        "{{\"cursor\":{NOW_S},\"runs\":{{}},\"pad\":\"{}\"}}",
        "x".repeat(pad.len() - spare)
    );
    assert_eq!(body.len(), 1024 * 1024);
    fs::write(&path, &body).unwrap();
    assert_eq!(read(dir.path(), NOW).health, WatchHealth::Ok);

    let other = temp_dir();
    fs::write(other.path().join("real.json"), state_with(&[]).to_string()).unwrap();
    fs::remove_file(&path).unwrap();
    symlink(other.path().join("real.json"), &path).unwrap();
    assert_eq!(read(dir.path(), NOW).health, WatchHealth::Unreadable);
}

fn tsv(rows: &[WatchRow]) -> Vec<String> {
    rows.iter()
        .map(|r| {
            let state = match r.state {
                WatchState::Skipped => format!("skipped {}", r.reason.as_deref().unwrap()),
                WatchState::Unknown => r.reason.clone().unwrap(),
                other => serde_json::to_value(other)
                    .unwrap()
                    .as_str()
                    .unwrap()
                    .to_string(),
            };
            let since = r
                .since
                .map_or("-".to_string(), |ms| iso_string(ms).replace(".000Z", "Z"));
            [
                r.repo.clone(),
                format!("#{}", r.number),
                r.skill.clone().unwrap_or("-".into()),
                state,
                since,
                r.log.clone().unwrap_or("-".into()),
            ]
            .join("\t")
        })
        .collect()
}

fn jq_rows(dir: &Path, cutoff: i64) -> Vec<String> {
    let program = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/watcher-queue.jq");
    let output = Command::new("jq")
        .args(["-r", "--argjson", "cut", &cutoff.to_string(), "-f"])
        .arg(program)
        .arg(dir.join("state.json"))
        .output()
        .expect("jq");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(str::to_string)
        .collect()
}

#[test]
fn the_port_gives_the_rows_of_the_deployed_queue_program() {
    if Command::new("jq")
        .arg("--version")
        .stdout(Stdio::null())
        .status()
        .is_err()
    {
        println!("skipped: jq is not on PATH");
        return;
    }
    let mut list = vec![
        run("acme/widgets#1", "validator", A, "running", NOW_S - 3000),
        run("acme/widgets#1", "verify-fixes", B, "done", NOW_S - 1000),
        run("acme/widgets#2", "validator", A, "running", NOW_S - 3000),
        run("acme/widgets#2", "verify-fixes", B, "done", NOW_S - 1000),
        run("acme/widgets#3", "validator", A, "queued", NOW_S - 500),
        run("acme/widgets#4", "validator", A, "starting", NOW_S - 400),
        run("acme/widgets#5", "validator", A, "done", NOW_S - 20 * HOUR),
        run("acme/widgets#6", "validator", A, "done", NOW_S - 20 * HOUR),
        run("acme/widgets#7", "validator", A, "failed", NOW_S - 700),
        run("acme/widgets#7", "verify-fixes", B, "failed", NOW_S - 700),
        run("acme/widgets#8", "validator", A, "done", NOW_S - 300),
        run("acme/widgets#9", "validator", A, "exploded", NOW_S - 300),
    ];
    list[7]["closed"] = json!(NOW_S - 2 * HOUR);
    list[2]["log"] = json!("/logs/x.log");
    let mut state = state_with(&list);
    state["skips"] = json!({
        format!("acme/widgets#2@{B}"): "draft",
        format!("acme/widgets#3@{A}"): "too big",
        "acme/widgets#10@ccccccc": "draft",
        "acme/widgets#11@ddddddd": "too big",
        "acme/widgets#12@eeeeeee": "draft",
        format!("acme/widgets#8@{B}"): "draft"
    });
    state["seen"] = json!({
        "acme/widgets#11": {"head": A, "decision": "settling", "at": NOW_S - 50},
        "acme/widgets#12": {"head": A, "decision": "skipped own pull request", "at": NOW_S - 60},
        "acme/widgets#13": {"head": A, "decision": "skipped own pull request", "at": NOW_S - 70},
        "acme/widgets#6": {"head": B, "decision": "settling", "at": NOW_S - 30 * HOUR}
    });
    let dir = folder(&state);
    let cutoff = NOW_S - 12 * HOUR;
    let expected = jq_rows(dir.path(), cutoff);
    assert!(expected.len() >= 8, "{expected:?}");
    assert_eq!(tsv(&read(dir.path(), NOW).rows), expected);
}

// it: a missing, an empty and an explicit owners file give no owners, no owners and the listed owners
#[test]
fn owners_have_no_default_and_the_file_lists_them() {
    let dir = temp_dir();
    assert_eq!(WatchSnapshot::owners(dir.path()), Some(Vec::new()));
    fs::write(dir.path().join("owners"), "").expect("empty");
    assert_eq!(WatchSnapshot::owners(dir.path()), Some(Vec::new()));
    fs::write(dir.path().join("owners"), " Acme \n\nOther\n").expect("owners");
    assert_eq!(
        WatchSnapshot::owners(dir.path()),
        Some(vec!["acme".to_string(), "other".to_string()])
    );
}
