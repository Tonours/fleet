//! Port of `test/cron.test.ts`.

use fleet::config::cron::{WallMinute, cron_matches, parse_cron};
use jiff::tz::TimeZone;

fn at(iso: &str) -> WallMinute {
    let timestamp: jiff::Timestamp = format!("{iso}:00Z").parse().expect("iso minute");
    let zoned = timestamp.to_zoned(TimeZone::UTC);
    WallMinute {
        minute: zoned.minute() as u64,
        hour: zoned.hour() as u64,
        day: zoned.day() as u64,
        month: zoned.month() as u64,
        weekday: zoned.weekday().to_sunday_zero_offset() as u64,
    }
}

fn matching(expression: &str, iso: &str) -> bool {
    let cron = parse_cron(expression).unwrap_or_else(|| panic!("invalid cron {expression}"));
    cron_matches(&cron, &at(iso))
}

// it: matches lists, ranges, steps and stars
#[test]
fn matches_lists_ranges_steps_and_stars() {
    assert!(matching("*/15 * * * *", "2026-10-16T08:45"));
    assert!(!matching("*/15 * * * *", "2026-10-16T08:46"));
    assert!(matching("30 8 * * 1-5", "2026-10-16T08:30"));
    assert!(!matching("30 8 * * 1-5", "2026-10-17T08:30"));
    assert!(matching("0,30 9-17/4 * * *", "2026-10-16T13:30"));
    assert!(!matching("0,30 9-17/4 * * *", "2026-10-16T14:30"));
}

// it: reads a/n as a-max/n and weekday 7 as Sunday
#[test]
fn reads_a_n_as_a_max_n_and_weekday_7_as_sunday() {
    let results: Vec<bool> = ["05", "25", "45", "15"]
        .iter()
        .map(|minute| matching("5/20 * * * *", &format!("2026-10-16T08:{minute}")))
        .collect();
    assert_eq!(results, [true, true, true, false]);
    assert!(matching("0 0 * * 7", "2026-10-18T00:00"));
    assert!(matching("0 0 * * 0", "2026-10-18T00:00"));
    assert!(matching("0 0 * * 6-7", "2026-10-17T00:00"));
}

// it: matches either day when both day fields are restricted, both otherwise
#[test]
fn matches_either_day_when_both_day_fields_are_restricted_both_otherwise() {
    assert!(matching("0 0 1 * 1", "2026-10-01T00:00"));
    assert!(matching("0 0 1 * 1", "2026-10-19T00:00"));
    assert!(!matching("0 0 1 * 1", "2026-10-20T00:00"));
    assert!(matching("0 0 */2 * 1", "2026-10-19T00:00"));
    assert!(!matching("0 0 */2 * 1", "2026-10-21T00:00"));
    assert!(!matching("0 0 * * 1", "2026-10-21T00:00"));
}

// it: never matches a day that does not exist
#[test]
fn never_matches_a_day_that_does_not_exist() {
    let cron = parse_cron("0 0 31 2 *").expect("valid cron");
    for day in 1..=29 {
        let iso = format!("2028-02-{day:02}T00:00");
        assert!(!cron_matches(&cron, &at(&iso)), "{iso}");
    }
}

// it: refuses what isCron refuses
#[test]
fn refuses_what_is_cron_refuses() {
    for bad in ["* * * *", "60 * * * *", "*/0 * * * *", "5-3 * * * *"] {
        assert!(parse_cron(bad).is_none(), "{bad}");
    }
}
