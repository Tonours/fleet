//! No TS counterpart: covers `src/time.rs` and `ids::ulid`, the helpers the
//! TS gets from `Date` and `node:crypto`.

use fleet::ids::ulid;
use fleet::time::iso_string;

#[test]
fn iso_string_matches_to_iso_string() {
    assert_eq!(iso_string(0), "1970-01-01T00:00:00.000Z");
    assert_eq!(iso_string(1_792_140_306_007), "2026-10-16T08:45:06.007Z");
    assert_eq!(iso_string(-1), "1969-12-31T23:59:59.999Z");
    assert_eq!(iso_string(1_000), "1970-01-01T00:00:01.000Z");
}

#[test]
fn ulid_has_time_prefix_and_random_suffix() {
    let first = ulid(1_792_140_306_007);
    let second = ulid(1_792_140_306_007);
    assert_eq!(first.len(), 26);
    assert_eq!(first[..10], second[..10]);
    assert_ne!(first[10..], second[10..]);
    assert_eq!(&ulid(0)[..10], "0000000000");
    assert_eq!(&ulid(32)[..10], "0000000010");
    assert!(
        first
            .chars()
            .all(|c| "0123456789ABCDEFGHJKMNPQRSTVWXYZ".contains(c))
    );
}
