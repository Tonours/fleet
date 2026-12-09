use fleet::daemon::slack::quiet::{in_quiet, last_digest_due};
use jiff::Timestamp;

fn ms(text: &str) -> i64 {
    text.parse::<Timestamp>().expect("time").as_millisecond()
}

// it: places a digest time inside a DST gap or a repeated hour at one fixed instant instead of now
#[test]
fn digest_time_inside_a_dst_change() {
    let at = 2 * 60 + 30;
    assert_eq!(
        last_digest_due(ms("2026-03-29T12:00:00Z"), "Europe/Paris", &[at]),
        ms("2026-03-29T01:30:00Z")
    );
    assert_eq!(
        last_digest_due(ms("2026-10-25T12:00:00Z"), "Europe/Paris", &[at]),
        ms("2026-10-25T00:30:00Z")
    );
}

#[test]
fn two_digest_times_use_the_latest_slot_in_local_time() {
    let times = [17 * 60, 9 * 60];
    for (now, due) in [
        ("2026-03-29T06:00:00Z", "2026-03-28T16:00:00Z"),
        ("2026-03-29T07:00:00Z", "2026-03-29T07:00:00Z"),
        ("2026-03-29T14:59:00Z", "2026-03-29T07:00:00Z"),
        ("2026-03-29T15:00:00Z", "2026-03-29T15:00:00Z"),
        ("2026-10-25T07:00:00Z", "2026-10-24T15:00:00Z"),
        ("2026-10-25T16:00:00Z", "2026-10-25T16:00:00Z"),
    ] {
        assert_eq!(
            last_digest_due(ms(now), "Europe/Paris", &times),
            ms(due),
            "{now}"
        );
    }
}

#[test]
fn quiet_window_edges() {
    assert!(in_quiet((60, 120), 60));
    assert!(in_quiet((60, 120), 119));
    assert!(!in_quiet((60, 120), 120));
    assert!(!in_quiet((60, 120), 59));
    assert!(in_quiet((22 * 60, 7 * 60), 22 * 60));
    assert!(in_quiet((22 * 60, 7 * 60), 0));
    assert!(in_quiet((22 * 60, 7 * 60), 7 * 60 - 1));
    assert!(!in_quiet((22 * 60, 7 * 60), 7 * 60));
    assert!(!in_quiet((22 * 60, 7 * 60), 12 * 60));
    assert!(!in_quiet((60, 60), 60));
}
