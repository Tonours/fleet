//! Gets past a deadline of the code under test without waiting for it.

use std::future::Future;
use std::time::{Duration, Instant};

/// Runs `pending` on the real clock until `begun` holds, then on a paused one,
/// which jumps to the next deadline as soon as only waits are left. For work
/// that never ends by itself: the clock does not wait for another process.
pub async fn skip_to_deadline<T>(pending: impl Future<Output = T>, begun: impl Fn() -> bool) -> T {
    let skip = async {
        let limit = Instant::now() + Duration::from_secs(10);
        while !begun() {
            assert!(Instant::now() < limit, "the work did not begin in time");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        tokio::time::pause();
    };
    let (value, ()) = tokio::join!(pending, skip);
    tokio::time::resume();
    value
}
