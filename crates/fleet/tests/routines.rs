//! `[sources] routines`: the reader of the run records (etabli
//! `docs/routines.md`), with the birth lookup and the clock given by the test.

#[path = "common/database.rs"]
mod database;

use fleet::sources::routines::{
    Reading, RoutineRow, RoutineState, Routines, parse_born, read_routines,
};
use fleet::time::parse_ms;
use std::cell::RefCell;
use std::collections::HashMap;
use std::fs;
use std::path::Path;
use tempfile::TempDir;

const BORN: &str = "Wed Nov 18 01:21:40 2026";
const NOW: &str = "2026-11-18T12:00:00Z";

fn ms(iso: &str) -> i64 {
    parse_ms(iso).expect("time")
}

/// The smallest gap in seconds that makes a birth another process's: Linux
/// readings of one process can be two seconds apart.
const ANOTHER_BIRTH: i64 = if cfg!(target_os = "linux") { 3 } else { 1 };

fn born_secs() -> i64 {
    ms("2026-11-18T01:21:40Z") / 1000
}

fn manifest(name: &str, extra: &str) -> String {
    format!(
        r#"{{"v":1,"name":"{name}","label":"com.x.{name}","tz":"UTC","slots":[{{"weekday":null,"hour":8,"minute":0}}],"adopted":"2026-11-01T00:00:00Z","source":"adopt","origin":"o","command":"c"{extra}}}"#
    )
}

fn native(name: &str) -> String {
    manifest(name, "").replace(r#""source":"adopt""#, r#""source":"native""#)
}

fn last(name: &str, state: &str, ended: &str, cmd: &str) -> String {
    format!(
        r#"{{"v":1,"name":"{name}","run":"2026-11-18T01:21:40Z-10-ab","state":"{state}","pid":10,"pid_born":"{BORN}",{cmd}"started":"2026-11-18T01:21:40Z","ended":{ended},"exit":null,"signal":null,"summary":"hi"}}"#
    )
}

fn running(name: &str) -> String {
    last(
        name,
        "running",
        "null",
        r#""cmd_pid":11,"cmd_born":"Wed Nov 18 01:21:41 2026","#,
    )
}

struct Fixture {
    root: TempDir,
    agents: TempDir,
}

impl Fixture {
    fn new() -> Self {
        Self {
            root: TempDir::new().expect("root"),
            agents: TempDir::new().expect("agents"),
        }
    }

    fn put(&self, name: &str, manifest: &str, last: Option<&str>) {
        let folder = self.root.path().join(name);
        fs::create_dir_all(&folder).expect("folder");
        fs::write(folder.join("routine.json"), manifest).expect("manifest");
        if let Some(last) = last {
            fs::write(folder.join("last.json"), last).expect("last");
        }
        self.wrap(name, true);
    }

    fn wrap(&self, name: &str, wrapped: bool) {
        let first = if wrapped { "/bin/bash" } else { "/bin/zsh" };
        let plist = format!(
            "<plist><dict><key>Label</key><string>x</string><key>ProgramArguments</key><array><string>{first}</string><string>/h/routine.sh</string><string>run</string><string>{name}</string><string>--</string><string>/bin/job</string></array></dict></plist>"
        );
        fs::write(
            self.agents.path().join(format!("com.x.{name}.plist")),
            plist,
        )
        .expect("plist");
    }

    fn read_with(
        &self,
        timezone: &str,
        now: &str,
        births: &dyn Fn(i64) -> Option<i64>,
        previous: &[RoutineRow],
    ) -> Routines {
        read_routines(
            &Reading {
                dir: self.root.path().to_str().expect("utf8"),
                timezone,
                agents: self.agents.path(),
                births,
            },
            previous,
            ms(now),
        )
    }

    fn rows(&self, births: &dyn Fn(i64) -> Option<i64>) -> Vec<RoutineRow> {
        match self.read_with("UTC", NOW, births, &[]) {
            Routines::Reading { rows, .. } => rows,
            Routines::Failed { error, .. } => panic!("{error}"),
        }
    }

    fn row(&self, births: &dyn Fn(i64) -> Option<i64>) -> RoutineRow {
        self.rows(births).remove(0)
    }
}

fn none(_: i64) -> Option<i64> {
    None
}

fn pids(list: &[(i64, i64)]) -> impl Fn(i64) -> Option<i64> {
    let map: HashMap<i64, i64> = list.iter().copied().collect();
    move |pid| map.get(&pid).copied()
}

#[test]
fn parses_the_birth_string_ps_prints_and_nothing_else() {
    assert_eq!(parse_born(BORN), Some(born_secs()));
    assert_eq!(
        parse_born("Sun Nov  8 01:21:40 2026"),
        Some(ms("2026-11-08T01:21:40Z") / 1000)
    );
    for bad in [
        "",
        "Thu Nov 18 01:21:40 2026",
        "Wed Nov 18 01:21 2026",
        "Wed Foo 18 01:21:40 2026",
        "garbage",
        "Wed Nov 18 24:00:00 2026",
        "Wed Nov 18 23:60:00 2026",
        "Wed Nov 18 23:59:60 2026",
        "Wed Nov 18 99999:00:00 2026",
    ] {
        assert_eq!(parse_born(bad), None, "{bad}");
    }
}

#[test]
fn maps_the_recorded_state_and_a_folder_without_run() {
    let f = Fixture::new();
    f.put(
        "a-ok",
        &manifest("a-ok", ""),
        Some(&last("a-ok", "ok", r#""2026-11-18T01:22:00Z""#, "")),
    );
    f.put(
        "b-failed",
        &manifest("b-failed", ""),
        Some(&last("b-failed", "failed", r#""2026-11-18T01:22:00Z""#, "")),
    );
    f.put("c-never", &manifest("c-never", ""), None);
    let rows = f.rows(&none);
    let state = |name: &str| rows.iter().find(|row| row.name == name).expect("row").state;
    assert_eq!(state("a-ok"), RoutineState::Ok);
    assert_eq!(state("b-failed"), RoutineState::Failed);
    assert_eq!(state("c-never"), RoutineState::Never);
    let ok = rows.iter().find(|row| row.name == "a-ok").expect("ok");
    assert_eq!(
        ok.identity.as_deref(),
        Some("2026-11-18T01:21:40Z-10-ab:ok")
    );
    assert_eq!(ok.summary.as_deref(), Some("hi"));
    assert_eq!(ok.ended.as_deref(), Some("2026-11-18T01:22:00.000Z"));
    assert_eq!(rows[0].name, "b-failed", "attention first");
    assert!(!ok.attention && rows[0].attention);
}

#[test]
fn a_running_record_is_alive_by_the_birth_second_of_its_wrapper() {
    let f = Fixture::new();
    f.put("job", &manifest("job", ""), Some(&running("job")));
    let state = |born: Option<i64>| {
        let list: Vec<(i64, i64)> = born.map(|b| (10, b)).into_iter().collect();
        f.row(&pids(&list)).state
    };
    assert_eq!(state(Some(born_secs())), RoutineState::Running);
    assert_eq!(state(None), RoutineState::Interrupted);
    assert_eq!(
        state(Some(born_secs() + ANOTHER_BIRTH)),
        RoutineState::Interrupted
    );
    assert_eq!(
        state(Some(born_secs() - ANOTHER_BIRTH)),
        RoutineState::Interrupted
    );
}

#[test]
fn an_unparsable_birth_counts_as_a_process_that_is_gone() {
    let f = Fixture::new();
    let bad = running("job").replace(
        &format!(r#""pid_born":"{BORN}""#),
        r#""pid_born":"nonsense""#,
    );
    f.put(
        "job",
        &manifest("job", ""),
        Some(&bad.replace("Wed Nov 18 01:21:41 2026", "nonsense")),
    );
    assert_eq!(
        f.row(&pids(&[(10, born_secs()), (11, born_secs() + 1)]))
            .state,
        RoutineState::Interrupted
    );
}

#[test]
fn a_birth_with_an_impossible_clock_is_a_process_gone_and_never_panics() {
    for clock in ["24:00:00", "23:60:00", "23:59:60"] {
        let f = Fixture::new();
        let bad = running("job").replace(
            &format!(r#""pid_born":"{BORN}""#),
            &format!(r#""pid_born":"Wed Nov 18 {clock} 2026""#),
        );
        f.put(
            "job",
            &manifest("job", ""),
            Some(&bad.replace("Wed Nov 18 01:21:41 2026", "nonsense")),
        );
        assert_eq!(
            f.row(&pids(&[(10, born_secs())])).state,
            RoutineState::Interrupted,
            "{clock}"
        );
    }
}

#[test]
fn a_wrapper_gone_with_its_command_alive_stays_running() {
    let f = Fixture::new();
    f.put("job", &manifest("job", ""), Some(&running("job")));
    let command = ms("2026-11-18T01:21:41Z") / 1000;
    assert_eq!(f.row(&pids(&[(11, command)])).state, RoutineState::Running);
    assert_eq!(
        f.row(&pids(&[(11, command + ANOTHER_BIRTH)])).state,
        RoutineState::Interrupted
    );
}

#[test]
fn a_wrapper_gone_before_the_command_was_recorded_is_interrupted() {
    let f = Fixture::new();
    let early = last(
        "job",
        "running",
        "null",
        "\"cmd_pid\":null,\"cmd_born\":null,",
    );
    f.put("job", &manifest("job", ""), Some(&early));
    assert_eq!(f.row(&none).state, RoutineState::Interrupted);
}

#[test]
fn a_record_that_changes_while_the_processes_are_looked_at_is_read_again() {
    let f = Fixture::new();
    f.put("job", &manifest("job", ""), Some(&running("job")));
    let path = f.root.path().join("job").join("last.json");
    let ended = last("job", "ok", r#""2026-11-18T01:22:00Z""#, "");
    let births = |_: i64| {
        fs::write(&path, &ended).expect("end");
        None
    };
    let row = f.row(&births);
    assert_eq!(row.state, RoutineState::Ok);
    assert!(row.settled);
}

#[test]
fn a_record_that_changes_at_every_read_keeps_the_previous_state() {
    let f = Fixture::new();
    f.put(
        "job",
        &manifest("job", ""),
        Some(&last("job", "ok", r#""2026-11-18T01:22:00Z""#, "")),
    );
    let previous = f.rows(&none);
    assert_eq!(previous[0].state, RoutineState::Ok);
    f.put("job", &manifest("job", ""), Some(&running("job")));
    let path = f.root.path().join("job").join("last.json");
    let count = RefCell::new(0);
    let births = |_: i64| {
        *count.borrow_mut() += 1;
        let text = running("job").replace("-10-ab", &format!("-10-r{}", count.borrow()));
        fs::write(&path, text).expect("change");
        None
    };
    let Routines::Reading { rows, .. } = f.read_with("UTC", NOW, &births, &previous) else {
        panic!("reading")
    };
    assert_eq!(rows[0].state, RoutineState::Ok);
    assert!(!rows[0].settled);
    assert_eq!(rows[0].identity, previous[0].identity);
}

fn missed(f: &Fixture, zone: &str, now: &str) -> RoutineRow {
    let Routines::Reading { mut rows, .. } = f.read_with(zone, now, &none, &[]) else {
        panic!("reading")
    };
    rows.remove(0)
}

fn slots(entries: &str, tz: &str, adopted: &str) -> String {
    format!(
        r#"{{"v":1,"name":"job","label":"com.x.job","tz":"{tz}","slots":[{entries}],"adopted":"{adopted}","source":"adopt","origin":"o","command":"c"}}"#
    )
}

const DAILY_8: &str = r#"{"weekday":null,"hour":8,"minute":0}"#;

fn ended_ok(at: &str) -> String {
    last("job", "ok", &format!("\"{at}\""), "")
}

#[test]
fn counts_slots_in_fleets_zone_across_both_daylight_saving_changes() {
    let f = Fixture::new();
    let zone = "America/New_York";
    f.put(
        "job",
        &slots(DAILY_8, zone, "2026-01-01T00:00:00Z"),
        Some(&ended_ok("2026-03-07T20:00:00Z")),
    );
    let spring = missed(&f, zone, "2026-03-09T20:00:00Z");
    assert_eq!(spring.missed, 2);
    assert_eq!(
        spring.missed_at,
        ["2026-03-08T12:00:00.000Z", "2026-03-09T12:00:00.000Z"]
    );
    assert_eq!(spring.next.as_deref(), Some("2026-03-10T12:00:00.000Z"));
    f.put(
        "job",
        &slots(DAILY_8, zone, "2026-01-01T00:00:00Z"),
        Some(&ended_ok("2026-10-31T20:00:00Z")),
    );
    let autumn = missed(&f, zone, "2026-11-02T20:00:00Z");
    assert_eq!(
        autumn.missed_at,
        ["2026-11-01T13:00:00.000Z", "2026-11-02T13:00:00.000Z"]
    );
}

#[test]
fn a_skipped_local_time_moves_after_the_gap_and_a_repeated_one_counts_once() {
    let f = Fixture::new();
    let zone = "America/New_York";
    let both = r#"{"weekday":null,"hour":2,"minute":30},{"weekday":null,"hour":1,"minute":30}"#;
    f.put(
        "job",
        &slots(both, zone, "2026-01-01T00:00:00Z"),
        Some(&ended_ok("2026-03-08T00:00:00Z")),
    );
    let spring = missed(&f, zone, "2026-03-08T12:00:00Z");
    assert_eq!(
        spring.missed_at,
        ["2026-03-08T06:30:00.000Z", "2026-03-08T07:30:00.000Z"]
    );
    f.put(
        "job",
        &slots(
            r#"{"weekday":null,"hour":1,"minute":30}"#,
            zone,
            "2026-01-01T00:00:00Z",
        ),
        Some(&ended_ok("2026-11-01T00:00:00Z")),
    );
    let autumn = missed(&f, zone, "2026-11-01T12:00:00Z");
    assert_eq!(autumn.missed_at, ["2026-11-01T05:30:00.000Z"]);
}

#[test]
fn a_weekly_slot_is_missed_once_a_week_and_a_daily_one_merges_with_a_monday_entry() {
    let f = Fixture::new();
    let monday = r#"{"weekday":1,"hour":8,"minute":0}"#;
    f.put(
        "job",
        &slots(monday, "UTC", "2026-11-01T00:00:00Z"),
        Some(&ended_ok("2026-11-10T00:00:00Z")),
    );
    let weekly = missed(&f, "UTC", "2026-11-18T12:00:00Z");
    assert_eq!(weekly.missed, 1);
    assert_eq!(weekly.next.as_deref(), Some("2026-11-23T08:00:00.000Z"));
    let merged = format!("{DAILY_8},{monday},{{\"weekday\":7,\"hour\":8,\"minute\":0}}");
    f.put(
        "job",
        &slots(&merged, "UTC", "2026-11-01T00:00:00Z"),
        Some(&ended_ok("2026-11-15T20:00:00Z")),
    );
    let monday_only = missed(&f, "UTC", "2026-11-16T12:00:00Z");
    assert_eq!(monday_only.missed, 1);
}

#[test]
fn a_zone_that_is_not_fleets_shows_an_unknown_schedule_and_is_never_late() {
    let f = Fixture::new();
    f.put(
        "job",
        &slots(DAILY_8, "Europe/Paris", "2026-11-01T00:00:00Z"),
        None,
    );
    let row = missed(&f, "UTC", NOW);
    assert!(row.schedule_unknown);
    assert_eq!(
        (row.missed, row.next.clone(), row.late, row.attention),
        (0, None, false, false)
    );
}

#[test]
fn a_routine_adopted_today_counts_slots_from_the_adoption() {
    let f = Fixture::new();
    let evening = r#"{"weekday":null,"hour":18,"minute":0}"#;
    f.put(
        "job",
        &slots(evening, "UTC", "2026-11-18T12:00:00Z"),
        Some(&ended_ok("2026-11-01T18:00:00Z")),
    );
    let before = missed(&f, "UTC", "2026-11-18T12:11:00Z");
    assert_eq!(before.missed, 0);
    assert_eq!(before.next.as_deref(), Some("2026-11-18T18:00:00.000Z"));
    let after = missed(&f, "UTC", "2026-11-18T18:05:00Z");
    assert_eq!(after.missed, 1);
    let second = missed(&f, "UTC", "2026-11-19T18:05:00Z");
    assert_eq!(
        (second.missed, second.late, second.attention),
        (2, true, true)
    );
}

#[test]
fn a_run_that_ends_settles_every_slot_before_its_end_and_off_is_never_late() {
    let f = Fixture::new();
    f.put(
        "job",
        &slots(DAILY_8, "UTC", "2026-11-01T00:00:00Z"),
        Some(&ended_ok("2026-11-17T09:00:00Z")),
    );
    assert_eq!(missed(&f, "UTC", "2026-11-18T12:00:00Z").missed, 1);
    fs::write(f.root.path().join("job").join("off"), "").expect("off");
    let off = missed(&f, "UTC", "2026-11-25T12:00:00Z");
    assert_eq!(
        (off.state, off.missed, off.late, off.off),
        (RoutineState::Off, 0, false, true)
    );
}

#[test]
fn the_plist_decides_unwrapped_for_adopt_and_never_for_native() {
    let f = Fixture::new();
    f.put(
        "job",
        &manifest("job", ""),
        Some(&ended_ok("2026-11-18T01:22:00Z")),
    );
    assert_eq!(f.row(&none).wrapped, Some(true));
    f.wrap("job", false);
    let row = f.row(&none);
    assert_eq!(
        (row.state, row.wrapped, row.attention),
        (RoutineState::Unwrapped, Some(false), true)
    );
    fs::remove_file(f.agents.path().join("com.x.job.plist")).expect("rm");
    assert_eq!(f.row(&none).state, RoutineState::Unwrapped);
    f.put(
        "job",
        &native("job"),
        Some(&ended_ok("2026-11-18T01:22:00Z")),
    );
    fs::remove_file(f.agents.path().join("com.x.job.plist")).expect("rm");
    let native = f.row(&none);
    assert_eq!((native.state, native.wrapped), (RoutineState::Ok, None));
}

#[test]
fn a_recorded_birth_is_the_one_ps_prints() {
    let mut child = std::process::Command::new("sleep")
        .arg("60")
        .spawn()
        .expect("sleep");
    let pid = i64::from(child.id());
    let printed = std::process::Command::new("ps")
        .args(["-o", "lstart=", "-p", &pid.to_string()])
        .env("LC_ALL", "C")
        .env("TZ", "UTC")
        .output()
        .expect("ps");
    let printed = String::from_utf8_lossy(&printed.stdout);
    let words: Vec<&str> = printed.split_whitespace().collect();
    let f = Fixture::new();
    let ended = ended_ok("2026-11-18T01:22:00Z");
    let mut last: serde_json::Value = serde_json::from_str(&ended).expect("record");
    last["state"] = "running".into();
    last["pid"] = pid.into();
    last["pid_born"] = words.join(" ").into();
    last["ended"] = serde_json::Value::Null;
    last["exit"] = serde_json::Value::Null;
    f.put("job", &manifest("job", ""), Some(&last.to_string()));
    let state = f.row(&fleet::sources::routines::kernel_birth).state;
    child.kill().expect("kill");
    child.wait().expect("wait");
    assert_eq!(state, RoutineState::Running, "{last}");
}

#[cfg(target_os = "linux")]
#[test]
fn a_systemd_unit_decides_unwrapped_by_the_command_it_runs() {
    let f = Fixture::new();
    f.put(
        "job",
        &manifest("job", ""),
        Some(&ended_ok("2026-11-18T01:22:00Z")),
    );
    fs::remove_file(f.agents.path().join("com.x.job.plist")).expect("rm");
    let unit = f.agents.path().join("com.x.job.service");
    for (service, wrapped) in [
        (
            "ExecStart=/bin/bash /h/routine.sh run job -- /bin/job",
            true,
        ),
        (
            "ExecStart = /usr/bin/bash \"/a b/routine.sh\" \\\n  run job -- /bin/job",
            true,
        ),
        (
            "ExecStart=-:/bin/bash '/a \"b/routine.sh' run job -- /bin/job",
            true,
        ),
        ("ExecStart=/bin/job", false),
        (
            "ExecStart=/bin/bash /h/routine.sh run other -- /bin/job",
            false,
        ),
        (
            "# ExecStart=/bin/bash /h/routine.sh run job -- /bin/job\nExecStart=/bin/job",
            false,
        ),
        (
            "ExecStart=/bin/bash /h/routine.sh run job -- /bin/job\nExecStart=\nExecStart=/bin/job",
            false,
        ),
        (
            "ExecStart=\"-:/bin/bash\" /h/routine.sh \\\n# why\n  run job -- /bin/job",
            true,
        ),
        (
            "ExecStartPre=/bin/echo end\\\\\nExecStart=/bin/bash /h/routine.sh run job -- /bin/job",
            true,
        ),
        (
            "[Install]\n [Service]\nExecStart=/bin/bash /h/routine.sh run job -- /bin/job",
            true,
        ),
        (
            "ExecStart=/bin/job\n[Install]\nExecStart=/bin/bash /h/routine.sh run job -- /bin/job",
            false,
        ),
        ("", false),
    ] {
        fs::write(&unit, format!("[Service]\n{service}\n")).expect("unit");
        assert_eq!(f.row(&none).wrapped, Some(wrapped), "{service}");
    }
    f.put(
        "job",
        &manifest("job", ""),
        Some(&ended_ok("2026-11-18T01:22:00Z")),
    );
    assert!(f.agents.path().join("com.x.job.plist").exists());
    fs::write(&unit, "[Service]\nExecStart=/bin/job\n").expect("unit");
    assert_eq!(f.row(&none).wrapped, Some(false), "a plist left beside it");
}

fn xml_args(args: &[&str]) -> String {
    let strings: String = args
        .iter()
        .map(|a| format!("<string>{a}</string>"))
        .collect();
    format!("<plist><dict><key>ProgramArguments</key><array>{strings}</array></dict></plist>")
}

#[test]
fn a_binary_plist_checks_the_actual_program_arguments() {
    let f = Fixture::new();
    f.put(
        "job",
        &manifest("job", ""),
        Some(&ended_ok("2026-11-18T01:22:00Z")),
    );
    let path = f.agents.path().join("com.x.job.plist");
    let write_binary = |args: &[&str]| {
        let xml = xml_args(args);
        plist::Value::from_reader_xml(xml.as_bytes())
            .expect("XML")
            .to_file_binary(&path)
            .expect("binary plist");
    };
    write_binary(&["/bin/bash", "/h/routine.sh", "run", "job", "--", "/bin/job"]);
    assert_eq!(f.row(&none).wrapped, Some(true));
    write_binary(&[
        "/bin/bash",
        "/work/task.sh",
        "--template",
        "/work/routine.sh",
        "--name",
        "job",
    ]);
    assert_eq!(f.row(&none).state, RoutineState::Unwrapped);
    fs::write(path, b"bplist00\x01\x02").expect("malformed binary");
    assert_eq!(f.row(&none).state, RoutineState::Unwrapped);
}

#[test]
fn commented_or_nested_xml_arguments_do_not_hide_an_unwrapped_program() {
    let f = Fixture::new();
    f.put(
        "job",
        &manifest("job", ""),
        Some(&ended_ok("2026-11-18T01:22:00Z")),
    );
    let path = f.agents.path().join("com.x.job.plist");
    let wrapped = xml_args(&["/bin/bash", "/h/routine.sh", "run", "job", "--", "/bin/job"]);
    let unwrapped = xml_args(&["/bin/sh", "/bin/job"]);
    let nested = wrapped
        .strip_prefix("<plist>")
        .and_then(|xml| xml.strip_suffix("</plist>"))
        .expect("nested dictionary");
    let commented = nested
        .trim_start_matches("<dict>")
        .trim_end_matches("</dict>")
        .replace(
            "<key>ProgramArguments</key>",
            "<!-- <key>ProgramArguments</key> --><key>Example</key>",
        );
    for extra in [commented, format!("<key>Nested</key>{nested}")] {
        let xml = unwrapped.replacen("<dict>", &format!("<dict>{extra}"), 1);
        fs::write(&path, xml).expect("XML plist");
        assert_eq!(f.row(&none).state, RoutineState::Unwrapped);
    }
}

#[test]
fn excessive_plist_nesting_is_refused() {
    let f = Fixture::new();
    f.put(
        "job",
        &manifest("job", ""),
        Some(&ended_ok("2026-11-18T01:22:00Z")),
    );
    let path = f.agents.path().join("com.x.job.plist");
    let wrapped = xml_args(&["/bin/bash", "/h/routine.sh", "run", "job", "--", "/bin/job"]);
    let deep = format!(
        "<key>Nested</key>{}{}</dict>",
        "<array>".repeat(64),
        "</array>".repeat(64)
    );
    fs::write(path, wrapped.replacen("</dict>", &deep, 1)).expect("nested XML");
    assert_eq!(f.row(&none).state, RoutineState::Unwrapped);
}

#[test]
fn more_than_a_hundred_slots_fit_the_manifest_byte_limit() {
    let f = Fixture::new();
    let mut document: serde_json::Value =
        serde_json::from_str(&manifest("job", "")).expect("manifest");
    document["slots"] = (0..101)
        .map(|minute| serde_json::json!({"weekday": null, "hour": 8 + minute / 60, "minute": minute % 60}))
        .collect::<Vec<_>>()
        .into();
    let document = document.to_string();
    assert!(document.len() < 8192);
    f.put("job", &document, None);
    assert_eq!(f.row(&none).wrapped, Some(true));
    assert_ne!(f.row(&none).state, RoutineState::Unreadable);
}

#[test]
fn bounds_and_malformed_files_show_unreadable_rows() {
    let f = Fixture::new();
    for index in 0..51 {
        let name = format!("r{index:02}");
        f.put(&name, &manifest(&name, ""), None);
    }
    let Routines::Reading { rows, more, .. } = f.read_with("UTC", NOW, &none, &[]) else {
        panic!("reading")
    };
    assert_eq!((rows.len(), more), (50, 1));

    let g = Fixture::new();
    g.put(
        "big",
        &manifest("big", &format!(r#","pad":"{}""#, "x".repeat(8192))),
        None,
    );
    g.put("typed", "[1,2]", None);
    g.put(
        "colon",
        &manifest("colon", "").replace("com.x.colon", "com:x"),
        None,
    );
    g.put("other", &manifest("nope", ""), None);
    g.put(
        "wrong",
        &manifest("wrong", ""),
        Some(r#"{"v":1,"name":"wrong","state":7}"#),
    );
    g.put(
        "huge",
        &manifest("huge", ""),
        Some(&format!(
            "{}{}",
            ended_ok("2026-11-18T01:22:00Z"),
            " ".repeat(4096)
        )),
    );
    let rows = g.rows(&none);
    assert_eq!(rows.len(), 6);
    assert!(
        rows.iter()
            .all(|row| row.state == RoutineState::Unreadable && row.attention),
        "{rows:?}"
    );
}

#[test]
fn a_symlink_is_never_followed() {
    let f = Fixture::new();
    f.put("job", &manifest("job", ""), None);
    let outside = f.agents.path().join("last.json");
    fs::write(&outside, ended_ok("2026-11-18T01:22:00Z")).expect("outside");
    std::os::unix::fs::symlink(&outside, f.root.path().join("job").join("last.json"))
        .expect("link");
    assert_eq!(f.row(&none).state, RoutineState::Unreadable);
    fs::remove_file(f.root.path().join("job").join("last.json")).expect("rm");
    fs::remove_file(f.root.path().join("job").join("routine.json")).expect("rm");
    std::os::unix::fs::symlink(&outside, f.root.path().join("job").join("routine.json"))
        .expect("link");
    assert_eq!(f.row(&none).state, RoutineState::Unreadable);
    let g = Fixture::new();
    g.put("real", &manifest("real", ""), None);
    std::os::unix::fs::symlink(g.root.path().join("real"), g.root.path().join("alias"))
        .expect("dir");
    assert_eq!(g.rows(&none).len(), 1);
}

#[test]
fn a_folder_without_manifest_is_no_routine_and_a_missing_root_is_an_error() {
    let f = Fixture::new();
    fs::create_dir(f.root.path().join("released")).expect("dir");
    fs::write(f.root.path().join("off"), "").expect("file");
    assert!(f.rows(&none).is_empty());
    let missing = f.root.path().join("nowhere");
    let read = read_routines(
        &Reading {
            dir: missing.to_str().expect("utf8"),
            timezone: "UTC",
            agents: Path::new("/nowhere"),
            births: &none,
        },
        &[],
        0,
    );
    assert!(matches!(read, Routines::Failed { error, .. } if error.contains("ENOENT")));
}

/// The incident rule (`daemon/routines.rs`): successive record sets over a real database,
/// with the clock given by the test.
mod incidents {
    use crate::database::open_storage;
    use fleet::daemon::routines::{RoutineWatch, RoutineWatchOptions, create_routine_watch};
    use fleet::sources::routines::{RoutineRow, RoutineState, Routines};
    use fleet::storage::db::{NewSlackPost, SlackKind, Storage};
    use fleet::time::{iso_string, parse_ms};
    use rusqlite::Connection;
    use serde_json::Value;
    use std::cell::{Cell, RefCell};
    use std::path::PathBuf;
    use std::rc::Rc;
    use tempfile::TempDir;

    pub const MINUTE: i64 = 60_000;
    pub const DAY: i64 = 24 * 60 * MINUTE;

    pub fn t0() -> i64 {
        parse_ms("2026-11-18T12:00:00Z").expect("time")
    }

    pub fn row(name: &str, label: &str, run: &str, state: &str) -> RoutineRow {
        RoutineRow {
            name: name.to_string(),
            label: Some(label.to_string()),
            timezone: None,
            slots: Vec::new(),
            description: None,
            source: Some("adopt".to_string()),
            state: match state {
                "running" => RoutineState::Running,
                "ok" => RoutineState::Ok,
                "interrupted" => RoutineState::Interrupted,
                _ => RoutineState::Failed,
            },
            reason: None,
            run: Some(run.to_string()),
            identity: Some(format!("{run}:{state}")),
            started: Some("2026-11-18T08:00:00Z".to_string()),
            ended: (state != "running").then(|| "2026-11-18T08:00:05Z".to_string()),
            exit: (state == "failed").then_some(3),
            signal: None,
            summary: Some("disk full".to_string()),
            next: None,
            missed: 0,
            missed_at: Vec::new(),
            wrapped: Some(true),
            schedule_unknown: false,
            off: false,
            late: false,
            attention: state != "ok",
            settled: true,
        }
    }

    pub fn late(mut row: RoutineRow, slots: [&str; 2]) -> RoutineRow {
        row.missed = 2;
        row.missed_at = slots.iter().map(|slot| slot.to_string()).collect();
        row.late = true;
        row
    }

    pub fn never(name: &str, label: &str) -> RoutineRow {
        let mut never = row(name, label, "x", "ok");
        never.run = None;
        never.identity = None;
        never.started = None;
        never.ended = None;
        never.summary = None;
        never.state = RoutineState::Never;
        never
    }

    pub struct Bench {
        pub dir: TempDir,
        pub storage: Rc<Storage>,
        pub rows: Rc<RefCell<Vec<RoutineRow>>>,
        pub clock: Rc<Cell<i64>>,
        pub watch: Rc<RoutineWatch>,
    }

    impl Bench {
        pub fn new() -> Self {
            Self::over(TempDir::new().expect("dir"))
        }

        pub fn over(dir: TempDir) -> Self {
            let storage = Rc::new(open_storage(dir.path().join("fleet.sqlite")).expect("open"));
            let rows = Rc::new(RefCell::new(Vec::new()));
            let clock = Rc::new(Cell::new(t0()));
            let watch = create_routine_watch(RoutineWatchOptions {
                storage: Rc::clone(&storage),
                routines: {
                    let rows = Rc::clone(&rows);
                    Rc::new(move || {
                        Some(Routines::Reading {
                            dir: "/routines".to_string(),
                            rows: rows.borrow().clone(),
                            more: 0,
                        })
                    })
                },
                log: Rc::new(|_| {}),
                on_fatal: Rc::new(|error| panic!("fatal: {}", error.message())),
                sweep_ms: None,
                now: {
                    let clock = Rc::clone(&clock);
                    Some(Rc::new(move || clock.get()))
                },
            });
            Self {
                dir,
                storage,
                rows,
                clock,
                watch,
            }
        }

        /// The same database in a new process: a new storage and a new watch.
        pub fn reopen(self) -> Self {
            let rows = self.rows.borrow().clone();
            let clock = self.clock.get();
            let Self { dir, storage, .. } = self;
            storage.close().expect("close");
            drop(storage);
            let again = Self::over(dir);
            *again.rows.borrow_mut() = rows;
            again.clock.set(clock);
            again
        }

        pub fn path(&self) -> PathBuf {
            self.dir.path().join("fleet.sqlite")
        }

        pub fn set(&self, rows: Vec<RoutineRow>) {
            *self.rows.borrow_mut() = rows;
        }

        pub fn sweep_at(&self, at: i64) {
            self.clock.set(at);
            self.watch.sweep_once().expect("sweep");
        }

        pub fn sweep(&self, rows: Vec<RoutineRow>) {
            self.set(rows);
            self.watch.sweep_once().expect("sweep");
        }

        /// Every report recorded, in insertion order: subject and body.
        pub fn reports(&self) -> Vec<(String, Value)> {
            let conn = Connection::open(self.path()).expect("conn");
            let mut statement = conn
                .prepare(
                    "SELECT subject, body FROM owner_events WHERE kind = 'report' ORDER BY rowid",
                )
                .expect("prepare");
            statement
                .query_map([], |found| {
                    let body: String = found.get(1)?;
                    Ok((found.get(0)?, serde_json::from_str(&body).expect("json")))
                })
                .expect("query")
                .map(|found| found.expect("row"))
                .collect()
        }

        pub fn kinds(&self) -> Vec<String> {
            self.reports()
                .iter()
                .map(|(_, body)| body["kind"].as_str().unwrap_or_default().to_string())
                .collect()
        }

        pub fn post(&self, id: &str, at: i64) {
            self.storage
                .insert_slack_post(&NewSlackPost {
                    channel: "D0".to_string(),
                    ts: format!("{}.000100", at / 1000),
                    kind: SlackKind::Event,
                    item: id.to_string(),
                    thread: None,
                    generation: String::new(),
                    posted_at: iso_string(at),
                })
                .expect("post");
            let sent = iso_string(at);
            self.storage
                .slack_mark_rendered(
                    "D0",
                    &format!("{}.000100", at / 1000),
                    0,
                    &sent,
                    Some(&sent),
                )
                .expect("closed");
        }

        pub fn ids(&self) -> Vec<String> {
            let conn = Connection::open(self.path()).expect("conn");
            let mut statement = conn
                .prepare("SELECT id FROM owner_events ORDER BY rowid")
                .expect("prepare");
            statement
                .query_map([], |found| found.get(0))
                .expect("query")
                .map(|found| found.expect("row"))
                .collect()
        }

        pub fn count(&self, table: &str) -> i64 {
            let conn = Connection::open(self.path()).expect("conn");
            conn.query_row(&format!("SELECT count(*) FROM {table}"), [], |found| {
                found.get(0)
            })
            .expect("count")
        }
    }

    const A: &str = "com.x.nightly";

    #[test]
    fn a_failure_opens_one_incident_and_the_next_success_closes_it() {
        let bench = Bench::new();
        bench.sweep(vec![row("nightly", A, "r1", "ok")]);
        assert!(bench.reports().is_empty());
        bench.sweep(vec![row("nightly", A, "r2", "failed")]);
        bench.sweep(vec![row("nightly", A, "r2", "failed")]);
        bench.sweep(vec![row("nightly", A, "r3", "failed")]);
        assert_eq!(bench.kinds(), ["failed"]);
        bench.sweep(vec![row("nightly", A, "r4", "ok")]);
        bench.sweep(vec![row("nightly", A, "r4", "ok")]);
        assert_eq!(bench.kinds(), ["failed", "recovered"]);
        let reports = bench.reports();
        assert_eq!(reports[0].0, "routine:nightly:com.x.nightly:failed:r2");
        assert_eq!(reports[1].0, "routine:nightly:com.x.nightly:recovered:r4");
        assert_eq!(reports[0].1["agent"], "routines");
        assert_eq!(reports[0].1["trigger"], "nightly failed");
        assert_eq!(reports[0].1["seen"], "r2:failed");
    }

    #[test]
    fn missed_runs_while_an_incident_is_open_send_nothing() {
        let bench = Bench::new();
        bench.sweep(vec![row("nightly", A, "r1", "failed")]);
        let slots = ["2026-11-18T08:00:00Z", "2026-11-19T08:00:00Z"];
        bench.sweep_at(t0() + MINUTE);
        bench.set(vec![late(row("nightly", A, "r1", "failed"), slots)]);
        for minute in 2..=30 {
            bench.sweep_at(t0() + minute * MINUTE);
        }
        bench.sweep(vec![row("nightly", A, "r2", "failed")]);
        bench.sweep(vec![row("nightly", A, "r3", "ok")]);
        assert_eq!(bench.kinds(), ["failed", "recovered"]);
    }

    #[test]
    fn fail_late_fail_ok_counts_a_failure_then_a_recovery() {
        let bench = Bench::new();
        let slots = ["2026-11-18T08:00:00Z", "2026-11-19T08:00:00Z"];
        bench.sweep(vec![row("nightly", A, "r1", "failed")]);
        bench.set(vec![late(row("nightly", A, "r1", "failed"), slots)]);
        for minute in 1..=12 {
            bench.sweep_at(t0() + minute * MINUTE);
        }
        bench.sweep(vec![row("nightly", A, "r2", "failed")]);
        bench.sweep(vec![row("nightly", A, "r3", "ok")]);
        assert_eq!(bench.kinds(), ["failed", "recovered"]);
    }

    const SLOTS: [&str; 2] = ["2026-11-18T08:00:00Z", "2026-11-19T08:00:00Z"];

    fn confirm(bench: &Bench, rows: Vec<RoutineRow>) {
        bench.set(rows);
        let start = bench.clock.get();
        for minute in 0..=10 {
            bench.sweep_at(start + minute * MINUTE);
        }
    }

    #[test]
    fn two_missed_slots_seen_for_ten_minutes_send_one_late() {
        let bench = Bench::new();
        bench.set(vec![late(row("nightly", A, "r1", "ok"), SLOTS)]);
        for minute in 0..10 {
            bench.sweep_at(t0() + minute * MINUTE);
        }
        assert!(bench.reports().is_empty());
        bench.sweep_at(t0() + 10 * MINUTE);
        for minute in 11..=40 {
            bench.sweep_at(t0() + minute * MINUTE);
        }
        assert_eq!(bench.kinds(), ["late"]);
        let (subject, body) = &bench.reports()[0];
        assert_eq!(
            subject,
            "routine:nightly:com.x.nightly:late:r1:ok:2026-11-19T08:00:00Z"
        );
        assert_eq!(body["seen"], "r1:ok");
    }

    #[test]
    fn a_routine_with_no_run_is_late_with_an_empty_seen() {
        let bench = Bench::new();
        confirm(&bench, vec![late(never("nightly", A), SLOTS)]);
        let (subject, body) = &bench.reports()[0];
        assert_eq!(
            subject,
            "routine:nightly:com.x.nightly:late:none:2026-11-19T08:00:00Z"
        );
        assert_eq!(body["seen"], "");
    }

    #[test]
    fn a_gap_over_five_minutes_between_sweeps_starts_the_ten_minutes_again() {
        let bench = Bench::new();
        bench.set(vec![late(row("nightly", A, "r1", "ok"), SLOTS)]);
        for minute in 0..=8 {
            bench.sweep_at(t0() + minute * MINUTE);
        }
        for minute in 15..=24 {
            bench.sweep_at(t0() + minute * MINUTE);
        }
        assert!(bench.reports().is_empty(), "a seven-minute gap");
        bench.sweep_at(t0() + 25 * MINUTE);
        assert_eq!(bench.kinds(), ["late"]);
    }

    /// Late for 8 minutes, then `away` for minutes 9..=12, then late again.
    fn late_after(away: Vec<RoutineRow>) -> Bench {
        let bench = Bench::new();
        let lateness = vec![late(row("nightly", A, "r1", "ok"), SLOTS)];
        bench.set(lateness.clone());
        for minute in 0..=8 {
            bench.sweep_at(t0() + minute * MINUTE);
        }
        bench.set(away);
        for minute in 9..=12 {
            bench.sweep_at(t0() + minute * MINUTE);
        }
        bench.set(lateness);
        bench
    }

    fn starts_over(bench: &Bench) {
        for minute in 13..=22 {
            bench.sweep_at(t0() + minute * MINUTE);
        }
        assert!(bench.reports().is_empty(), "ten minutes from scratch");
        bench.sweep_at(t0() + 23 * MINUTE);
        assert_eq!(bench.kinds(), ["late"]);
    }

    #[test]
    fn a_routine_unreadable_for_a_while_starts_the_ten_minutes_again() {
        let mut unreadable = row("nightly", A, "r1", "ok");
        unreadable.label = None;
        unreadable.state = RoutineState::Unreadable;
        starts_over(&late_after(vec![unreadable]));
    }

    #[test]
    fn a_routine_absent_from_the_folder_for_a_while_starts_the_ten_minutes_again() {
        starts_over(&late_after(Vec::new()));
    }

    #[test]
    fn an_unsettled_row_starts_the_ten_minutes_again() {
        let mut unsettled = late(row("nightly", A, "r1", "ok"), SLOTS);
        unsettled.settled = false;
        starts_over(&late_after(vec![unsettled]));
    }

    #[test]
    fn a_restart_starts_the_ten_minutes_again() {
        let bench = Bench::new();
        bench.set(vec![late(row("nightly", A, "r1", "ok"), SLOTS)]);
        for minute in 0..=8 {
            bench.sweep_at(t0() + minute * MINUTE);
        }
        let bench = bench.reopen();
        for minute in 9..=18 {
            bench.sweep_at(t0() + minute * MINUTE);
        }
        assert!(bench.reports().is_empty());
        bench.sweep_at(t0() + 19 * MINUTE);
        assert_eq!(bench.kinds(), ["late"]);
    }

    #[test]
    fn a_mac_that_slept_through_both_slots_and_ran_on_wake_sends_none() {
        let bench = Bench::new();
        bench.set(vec![late(row("nightly", A, "r1", "ok"), SLOTS)]);
        bench.sweep_at(t0());
        bench.sweep_at(t0() + MINUTE);
        bench.sweep_at(t0() + 2 * MINUTE);
        bench.set(vec![row("nightly", A, "r2", "running")]);
        bench.sweep_at(t0() + 9 * 60 * MINUTE);
        bench.set(vec![row("nightly", A, "r2", "ok")]);
        for minute in 1..=30 {
            bench.sweep_at(t0() + (9 * 60 + minute) * MINUTE);
        }
        assert!(bench.reports().is_empty());
    }

    #[test]
    fn a_clock_set_back_between_sweeps_starts_the_ten_minutes_again() {
        let bench = Bench::new();
        bench.set(vec![late(row("nightly", A, "r1", "ok"), SLOTS)]);
        for minute in [0, 4, 8, 9] {
            bench.sweep_at(t0() + minute * MINUTE);
        }
        for minute in 3..=12 {
            bench.sweep_at(t0() + minute * MINUTE);
        }
        assert!(bench.reports().is_empty());
        bench.sweep_at(t0() + 13 * MINUTE);
        assert_eq!(bench.kinds(), ["late"]);
    }

    #[test]
    fn a_late_taken_while_a_run_was_running_is_recovered_when_that_run_ends_ok() {
        let bench = Bench::new();
        confirm(
            &bench,
            vec![late(row("nightly", A, "r1", "running"), SLOTS)],
        );
        assert_eq!(bench.kinds(), ["late"]);
        assert_eq!(bench.reports()[0].1["seen"], "r1:running");
        bench.sweep(vec![row("nightly", A, "r1", "ok")]);
        bench.sweep(vec![row("nightly", A, "r1", "ok")]);
        assert_eq!(bench.kinds(), ["late", "recovered"]);
    }

    #[test]
    fn a_late_taken_on_an_old_ok_run_needs_a_new_run_to_recover() {
        let bench = Bench::new();
        confirm(&bench, vec![late(row("nightly", A, "r1", "ok"), SLOTS)]);
        bench.sweep(vec![row("nightly", A, "r1", "ok")]);
        bench.sweep(vec![row("nightly", A, "r1", "ok")]);
        assert_eq!(bench.kinds(), ["late"]);
        bench.sweep(vec![row("nightly", A, "r2", "ok")]);
        assert_eq!(bench.kinds(), ["late", "recovered"]);
    }

    #[test]
    fn a_run_from_sunday_ending_ok_on_tuesday_after_a_late_report() {
        let bench = Bench::new();
        confirm(
            &bench,
            vec![late(row("nightly", A, "sun", "running"), SLOTS)],
        );
        bench.sweep(vec![row("nightly", A, "sun", "ok")]);
        assert_eq!(bench.kinds(), ["late", "recovered"]);
        let one = RoutineRow {
            missed: 1,
            missed_at: vec!["2026-11-20T08:00:00Z".to_string()],
            ..row("nightly", A, "sun", "ok")
        };
        for _ in 0..3 {
            bench.sweep(vec![one.clone()]);
        }
        bench.sweep_at(bench.clock.get() + 30 * MINUTE);
        assert_eq!(bench.kinds(), ["late", "recovered"]);
        confirm(
            &bench,
            vec![late(
                row("nightly", A, "sun", "ok"),
                ["2026-11-20T08:00:00Z", "2026-11-21T08:00:00Z"],
            )],
        );
        assert_eq!(bench.kinds(), ["late", "recovered", "late"]);
        let subjects: Vec<String> = bench.reports().into_iter().map(|(s, _)| s).collect();
        assert_ne!(subjects[0], subjects[2]);
    }

    #[test]
    fn a_second_late_after_a_clock_set_back_and_a_recovery_is_recorded() {
        let bench = Bench::new();
        confirm(&bench, vec![late(row("nightly", A, "r1", "ok"), SLOTS)]);
        bench.clock.set(t0() - 3 * DAY);
        bench.sweep(vec![row("nightly", A, "r2", "ok")]);
        assert_eq!(bench.kinds(), ["late", "recovered"]);
        bench.clock.set(t0());
        confirm(&bench, vec![late(row("nightly", A, "r2", "ok"), SLOTS)]);
        assert_eq!(bench.kinds(), ["late", "recovered", "late"]);
    }

    #[test]
    fn a_run_whose_wrapper_and_command_disappear_after_an_ok_is_a_failure() {
        let bench = Bench::new();
        bench.sweep(vec![row("nightly", A, "r1", "ok")]);
        let mut gone = row("nightly", A, "r2", "interrupted");
        gone.exit = None;
        bench.sweep(vec![gone]);
        assert_eq!(bench.kinds(), ["failed"]);
        let text = bench.reports()[0].1["text"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        assert!(text.contains("nightly") && text.contains(A), "{text}");
        assert!(text.contains("interrupted"), "{text}");
    }

    #[test]
    fn a_row_that_is_not_settled_is_skipped_until_it_is() {
        let bench = Bench::new();
        let mut unsettled = row("nightly", A, "r1", "failed");
        unsettled.settled = false;
        bench.sweep(vec![unsettled]);
        assert!(bench.reports().is_empty());
        bench.sweep(vec![row("nightly", A, "r1", "failed")]);
        assert_eq!(bench.kinds(), ["failed"]);
    }

    #[test]
    fn no_reader_or_an_unreadable_folder_records_nothing() {
        let bench = Bench::new();
        let none = create_routine_watch(RoutineWatchOptions {
            storage: Rc::clone(&bench.storage),
            routines: Rc::new(|| None),
            log: Rc::new(|_| {}),
            on_fatal: Rc::new(|error| panic!("{}", error.message())),
            sweep_ms: None,
            now: None,
        });
        none.sweep_once().expect("sweep");
        let unreadable = create_routine_watch(RoutineWatchOptions {
            storage: Rc::clone(&bench.storage),
            routines: Rc::new(|| {
                Some(Routines::Failed {
                    dir: "/x".to_string(),
                    error: "ENOENT".to_string(),
                })
            }),
            log: Rc::new(|_| {}),
            on_fatal: Rc::new(|error| panic!("{}", error.message())),
            sweep_ms: None,
            now: None,
        });
        unreadable.sweep_once().expect("sweep");
        assert!(bench.reports().is_empty());
    }

    #[test]
    fn a_name_reused_for_another_label_has_its_own_incident() {
        let bench = Bench::new();
        bench.sweep(vec![row("nightly", "com.x.a", "r1", "failed")]);
        bench.sweep(vec![row("nightly", "com.x.b", "r2", "failed")]);
        assert_eq!(bench.kinds(), ["failed", "failed"]);
        bench.sweep(vec![row("nightly", "com.x.b", "r3", "ok")]);
        assert_eq!(bench.kinds(), ["failed", "failed", "recovered"]);
        assert_eq!(bench.reports()[2].0, "routine:nightly:com.x.b:recovered:r3");
    }

    #[test]
    fn a_late_none_left_by_a_deleted_label_does_not_block_the_next_label() {
        let bench = Bench::new();
        confirm(&bench, vec![late(never("nightly", "com.x.a"), SLOTS)]);
        confirm(&bench, vec![late(never("nightly", "com.x.b"), SLOTS)]);
        assert_eq!(bench.kinds(), ["late", "late"]);
    }

    #[test]
    fn the_last_report_is_read_by_exact_prefix_not_by_a_like_pattern() {
        let bench = Bench::new();
        let body = serde_json::json!({"agent": "routines", "routine": "axb", "label": "L", "kind": "failed", "seen": "r:failed", "text": "t"});
        bench
            .storage
            .record_report("e1", "routine:axb:L:failed:r", &body, &iso_string(t0()))
            .expect("record");
        assert!(
            bench
                .storage
                .latest_routine_report("a_b", "L")
                .unwrap()
                .is_none()
        );
        assert!(
            bench
                .storage
                .latest_routine_report("axb", "L")
                .unwrap()
                .is_some()
        );
        bench.sweep(vec![row("a_b", "L", "r", "failed")]);
        assert_eq!(bench.kinds(), ["failed", "failed"]);
    }

    #[test]
    fn the_last_report_is_by_insertion_not_by_date() {
        let bench = Bench::new();
        bench.sweep(vec![row("nightly", A, "r1", "failed")]);
        bench.clock.set(t0() - 5 * DAY);
        bench.sweep(vec![row("nightly", A, "r2", "ok")]);
        bench.clock.set(t0() - 6 * DAY);
        bench.sweep(vec![row("nightly", A, "r3", "failed")]);
        bench.sweep(vec![row("nightly", A, "r3", "failed")]);
        let bench = bench.reopen();
        bench.sweep(vec![row("nightly", A, "r4", "ok")]);
        bench.sweep(vec![row("nightly", A, "r4", "ok")]);
        assert_eq!(
            bench.kinds(),
            ["failed", "recovered", "failed", "recovered"]
        );
    }

    #[test]
    fn the_same_sequence_across_a_reopen_records_nothing_twice() {
        let bench = Bench::new();
        bench.sweep(vec![row("nightly", A, "r1", "failed")]);
        let bench = bench.reopen();
        bench.sweep_at(t0() + MINUTE);
        bench.sweep_at(t0() + 2 * MINUTE);
        assert_eq!(bench.kinds(), ["failed"]);
        bench.sweep(vec![row("nightly", A, "r2", "ok")]);
        let bench = bench.reopen();
        bench.sweep_at(t0() + 3 * MINUTE);
        assert_eq!(bench.kinds(), ["failed", "recovered"]);
    }

    #[test]
    fn the_text_of_the_three_kinds_names_the_routine_and_what_happened() {
        let bench = Bench::new();
        let mut failed = row("nightly", A, "r1", "failed");
        failed.exit = Some(7);
        bench.sweep(vec![failed]);
        bench.sweep(vec![row("nightly", A, "r2", "ok")]);
        confirm(&bench, vec![late(row("nightly", A, "r2", "ok"), SLOTS)]);
        let texts: Vec<String> = bench
            .reports()
            .iter()
            .map(|(_, body)| body["text"].as_str().unwrap_or_default().to_string())
            .collect();
        assert_eq!(texts.len(), 3);
        assert!(texts[0].contains("nightly") && texts[0].contains(A));
        assert!(texts[0].contains("exit code 7") && texts[0].contains("2026-11-18T08:00:00Z"));
        assert!(texts[0].contains("disk full"));
        assert!(texts[1].contains("nightly") && texts[1].contains("recovered"));
        assert!(texts[1].contains("2026-11-18T08:00:00Z"));
        assert!(texts[2].contains("nightly") && texts[2].contains("late"));
        assert!(texts[2].contains(SLOTS[0]) && texts[2].contains(SLOTS[1]));
        assert!(
            bench
                .reports()
                .iter()
                .all(|(_, body)| body["routine"] == "nightly"
                    && body["label"] == A
                    && !body["text"].as_str().unwrap_or_default().is_empty())
        );
    }

    #[test]
    fn a_real_pruning_keeps_the_last_report_and_removes_the_older_ones() {
        let bench = Bench::new();
        bench.sweep(vec![row("nightly", A, "r1", "failed")]);
        bench.sweep(vec![row("nightly", A, "r2", "ok")]);
        bench.sweep(vec![row("nightly", A, "r3", "failed")]);
        bench.sweep(vec![row("other", "com.x.other", "o1", "failed")]);
        assert_eq!(bench.reports().len(), 4);
        bench
            .storage
            .prune(&iso_string(t0() + 31 * DAY - 30 * DAY + 1))
            .expect("prune");
        let kept: Vec<String> = bench.reports().into_iter().map(|(s, _)| s).collect();
        assert_eq!(
            kept,
            [
                "routine:nightly:com.x.nightly:failed:r3",
                "routine:other:com.x.other:failed:o1"
            ]
        );
    }

    #[test]
    fn a_failure_still_last_after_a_pruning_and_a_reopen_gets_its_recovery_once() {
        let bench = Bench::new();
        bench.sweep(vec![row("nightly", A, "r1", "ok")]);
        bench.sweep(vec![row("nightly", A, "r2", "failed")]);
        bench.sweep(vec![row("nightly", A, "r3", "ok")]);
        bench.clock.set(t0() - 2 * DAY);
        bench.sweep(vec![row("nightly", A, "r4", "failed")]);
        bench.clock.set(t0() + 40 * DAY);
        bench
            .storage
            .prune(&iso_string(t0() + 10 * DAY))
            .expect("prune");
        let bench = bench.reopen();
        assert_eq!(bench.kinds(), ["failed"]);
        bench.sweep(vec![row("nightly", A, "r4", "failed")]);
        bench.sweep(vec![row("nightly", A, "r5", "ok")]);
        bench.sweep(vec![row("nightly", A, "r5", "ok")]);
        assert_eq!(bench.kinds(), ["failed", "recovered"]);
    }

    #[test]
    fn a_delivered_report_and_its_post_survive_a_real_pruning_as_the_latest() {
        let bench = Bench::new();
        bench.sweep(vec![row("nightly", A, "r1", "failed")]);
        let id = bench.ids().remove(0);
        bench.post(&id, t0() + MINUTE);
        bench
            .storage
            .prune(&iso_string(t0() + 31 * DAY))
            .expect("prune");
        let bench = bench.reopen();
        assert_eq!(bench.ids(), [id]);
        assert_eq!(bench.count("slack_posts"), 1);
        assert!(bench.storage.routine_reports_to_post().unwrap().is_empty());
    }

    #[test]
    fn a_post_goes_with_its_report_and_never_before() {
        let bench = Bench::new();
        bench.sweep(vec![row("nightly", A, "r1", "failed")]);
        let first = bench.ids().remove(0);
        bench.post(&first, t0() + MINUTE);
        bench.clock.set(t0() - DAY);
        bench.sweep(vec![row("nightly", A, "r2", "ok")]);
        let second = bench.ids().remove(1);
        bench.post(&second, t0() - 2 * DAY);
        bench
            .storage
            .prune(&iso_string(t0() - 60 * DAY))
            .expect("prune");
        assert_eq!(bench.ids().len(), 2, "nothing is old enough");
        assert_eq!(bench.count("slack_posts"), 2);
        bench.storage.prune(&iso_string(t0() + 1)).expect("prune");
        assert_eq!(bench.ids(), [second]);
        assert_eq!(bench.count("slack_posts"), 1);
    }

    #[test]
    fn a_post_dated_before_its_report_is_not_pruned_before_the_report() {
        let bench = Bench::new();
        bench.sweep(vec![row("nightly", A, "r1", "failed")]);
        let failure = bench.ids().remove(0);
        bench.post(&failure, t0() - 60 * MINUTE);
        bench.clock.set(t0() - 55 * MINUTE);
        bench.sweep(vec![row("nightly", A, "r2", "ok")]);
        bench
            .storage
            .prune(&iso_string(t0() - 59 * MINUTE))
            .expect("prune");
        let bench = bench.reopen();
        assert_eq!(bench.ids().len(), 2);
        assert_eq!(bench.count("slack_posts"), 1);
        let waiting = bench.storage.routine_reports_to_post().unwrap();
        assert_eq!(waiting.len(), 1);
        assert_eq!(waiting[0].text("kind"), "recovered");
    }

    #[test]
    fn a_failure_and_a_recovery_recorded_during_a_long_outage_leave_the_recovery_alone() {
        let bench = Bench::new();
        bench.sweep(vec![row("nightly", A, "r1", "failed")]);
        bench.clock.set(t0() + DAY);
        bench.sweep(vec![row("nightly", A, "r2", "ok")]);
        bench
            .storage
            .prune(&iso_string(t0() + 3 * DAY))
            .expect("prune");
        let bench = bench.reopen();
        let waiting = bench.storage.routine_reports_to_post().unwrap();
        assert_eq!(waiting.len(), 1);
        assert_eq!(waiting[0].text("kind"), "recovered");
    }

    #[test]
    fn the_waiting_reports_are_one_per_routine_in_insertion_order() {
        let bench = Bench::new();
        bench.sweep(vec![
            row("alpha", "com.x.alpha", "a1", "failed"),
            row("beta", "com.x.beta", "b1", "failed"),
        ]);
        bench.clock.set(t0() - 3 * DAY);
        bench.sweep(vec![
            row("alpha", "com.x.alpha", "a2", "ok"),
            row("beta", "com.x.beta", "b1", "failed"),
        ]);
        let waiting = bench.storage.routine_reports_to_post().unwrap();
        let subjects: Vec<&str> = waiting.iter().map(|e| e.subject.as_str()).collect();
        assert_eq!(
            subjects,
            [
                "routine:alpha:com.x.alpha:failed:a1",
                "routine:beta:com.x.beta:failed:b1"
            ]
        );
        bench.post(&waiting[0].id, t0());
        let waiting = bench.storage.routine_reports_to_post().unwrap();
        let subjects: Vec<&str> = waiting.iter().map(|e| e.subject.as_str()).collect();
        assert_eq!(
            subjects,
            [
                "routine:beta:com.x.beta:failed:b1",
                "routine:alpha:com.x.alpha:recovered:a2"
            ]
        );
    }

    #[test]
    fn the_24_hour_board_list_is_unchanged() {
        let bench = Bench::new();
        bench.sweep(vec![row("nightly", A, "r1", "failed")]);
        let since = |at: i64| iso_string(at);
        assert_eq!(
            bench
                .storage
                .events_to_show(&since(t0() - DAY))
                .unwrap()
                .len(),
            1
        );
        assert!(
            bench
                .storage
                .events_to_show(&since(t0() + MINUTE))
                .unwrap()
                .is_empty()
        );
        assert_eq!(bench.storage.routine_reports_to_post().unwrap().len(), 1);
    }

    /// The two prunings of `6919b59`, as that commit writes them.
    const OLD_POSTS: &str = "DELETE FROM slack_posts WHERE kind <> 'ready' AND closed_at < ? AND NOT (kind = 'review' AND item IN (SELECT thread FROM slack_reviews WHERE reaction = 'pending'))";
    const OLD_EVENTS: &str = "DELETE FROM owner_events WHERE closed_at < ? AND id NOT IN (SELECT item FROM slack_posts WHERE kind = 'event')";

    fn earlier_copy_prunes(bench: &Bench, before: &str) {
        let conn = Connection::open(bench.path()).expect("conn");
        conn.execute(OLD_POSTS, [before]).expect("posts");
        conn.execute(OLD_EVENTS, [before]).expect("events");
    }

    #[test]
    fn going_back_to_the_earlier_copy_records_a_lost_failure_once_more() {
        let bench = Bench::new();
        bench.sweep(vec![row("nightly", A, "r1", "failed")]);
        let id = bench.ids().remove(0);
        bench.post(&id, t0() + MINUTE);
        earlier_copy_prunes(&bench, &iso_string(t0() + 2 * MINUTE));
        assert!(bench.reports().is_empty());
        assert_eq!(bench.count("slack_posts"), 0);
        let bench = bench.reopen();
        bench.sweep(vec![row("nightly", A, "r1", "failed")]);
        bench.sweep(vec![row("nightly", A, "r1", "failed")]);
        bench.sweep(vec![row("nightly", A, "r1", "failed")]);
        assert_eq!(bench.kinds(), ["failed"]);
        assert_eq!(bench.storage.routine_reports_to_post().unwrap().len(), 1);
    }

    #[test]
    fn going_back_with_a_lost_recovery_and_a_healthy_routine_records_nothing() {
        let bench = Bench::new();
        bench.sweep(vec![row("nightly", A, "r1", "failed")]);
        bench.sweep(vec![row("nightly", A, "r2", "ok")]);
        let ids = bench.ids();
        bench.post(&ids[0], t0() + MINUTE);
        earlier_copy_prunes(&bench, &iso_string(t0() + 2 * MINUTE));
        assert!(bench.reports().is_empty());
        let bench = bench.reopen();
        bench.sweep(vec![row("nightly", A, "r2", "ok")]);
        bench.sweep(vec![row("nightly", A, "r2", "ok")]);
        assert!(bench.reports().is_empty());
        assert!(bench.storage.routine_reports_to_post().unwrap().is_empty());
    }
}

#[test]
fn selected_journals_deduplicate_rotation_keep_skips_separate_and_mark_partial_reads() {
    use fleet::sources::routines::history;
    use serde_json::json;
    use std::os::unix::fs::symlink;

    let f = Fixture::new();
    f.put(
        "daily",
        &manifest("daily", r#","description":"Prepare the daily report""#),
        Some(&running("daily")),
    );
    let folder = f.root.path().join("daily");
    let run = json!({"v":1,"kind":"run","name":"daily","run":"old","state":"ok","started":"2026-11-17T03:04:00Z","ended":"2026-11-17T03:04:01Z","exit":0,"summary":"did it"});
    let skip =
        json!({"v":1,"kind":"skip","name":"daily","reason":"off","time":"2026-11-17T04:00:00Z"});
    fs::write(folder.join("runs.1.jsonl"), format!("{run}\n{skip}\n")).unwrap();
    fs::write(folder.join("runs.jsonl"), format!("{run}\n{{")).unwrap();
    let row = f.row(&pids(&[(10, born_secs())]));
    assert_eq!(row.description.as_deref(), Some("Prepare the daily report"));
    let history = history::read(f.root.path(), &row);
    assert!(history.partial);
    assert_eq!(history.runs.len(), 2);
    assert_eq!(history.runs[0].state, "running");
    assert_eq!(history.runs[1].duration_ms, Some(1_000));
    assert_eq!(history.skips.len(), 1);
    assert_eq!(history.skips[0].reason, "off");
    fs::remove_file(folder.join("runs.1.jsonl")).unwrap();
    symlink(folder.join("runs.jsonl"), folder.join("runs.1.jsonl")).unwrap();
    fs::write(folder.join("runs.jsonl"), "").unwrap();
    let result = history::read(f.root.path(), &row);
    assert!(result.partial);
    assert_eq!(result.runs.len(), 1);
}
