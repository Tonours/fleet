//! Clock and timestamp helpers shared by every module that takes a `now`.

use jiff::Timestamp;
use std::cell::Cell;
use std::time::{SystemTime, UNIX_EPOCH};

/// Milliseconds since the Unix epoch, injected where the TS injects a clock.
pub type Clock = dyn Fn() -> i64;

thread_local! {
    static SKEW_MS: Cell<i64> = const { Cell::new(0) };
}

/// Test seam for `vi.setSystemTime`: moves this thread's clock forward.
/// Nothing in the daemon calls it.
pub fn skew_clock(ms: i64) {
    SKEW_MS.with(|skew| skew.set(skew.get() + ms));
}

/// `Date.now()`.
pub fn now_ms() -> i64 {
    let skew = SKEW_MS.with(Cell::get);
    skew + match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(elapsed) => i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX),
        Err(before) => -i64::try_from(before.duration().as_millis()).unwrap_or(i64::MAX),
    }
}

/// `new Date(ms).toISOString()`: millisecond precision, trailing `Z`.
pub fn iso_string(ms: i64) -> String {
    match Timestamp::from_millisecond(ms) {
        Ok(timestamp) => timestamp.strftime("%Y-%m-%dT%H:%M:%S%.3fZ").to_string(),
        // JS throws RangeError for a date out of range; keep the failure visible.
        Err(_) => "Invalid Date".to_string(),
    }
}

/// `Date.parse(iso)` for the ISO strings the daemon stores; `None` is `NaN`.
pub fn parse_ms(iso: &str) -> Option<i64> {
    iso.parse::<Timestamp>()
        .ok()
        .map(|timestamp| timestamp.as_millisecond())
}
