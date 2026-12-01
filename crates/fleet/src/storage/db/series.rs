//! The owner's hourly activity series: 24 UTC hours picked from the daemon's clock.
//!
//! Each metric is dated by the column its write makes final, and an hour
//! without a row for it is `null`, never `0`.
use super::*;
use crate::health::HOUR_MS;

const HOURS: usize = 24;

/// The four queries, in reply order: wakes, ticks, tokens, socket latency.
/// The first three take the window as ISO text bounds, the last as hour integers.
#[doc(hidden)]
pub const SERIES_QUERIES: [&str; 4] = [
    "SELECT substr(started_at, 1, 13), count(*), NULL FROM wakes
        WHERE started_at >= ?1 AND started_at < ?2 GROUP BY 1",
    "SELECT substr(ended_at, 1, 13),
            nullif(sum(outcome = 'ok'), 0),
            nullif(sum(outcome IN ('error', 'timeout', 'spawn-failed', 'output-too-large')), 0)
        FROM ticks WHERE ended_at >= ?1 AND ended_at < ?2 GROUP BY 1",
    "SELECT substr(ended_at, 1, 13), sum(input_tokens + output_tokens), NULL FROM sessions
        WHERE kind = 'one-shot' AND input_tokens IS NOT NULL
        AND ended_at >= ?1 AND ended_at < ?2 GROUP BY 1",
    "SELECT hour, sum(duration_us), sum(calls) FROM health_buckets
        WHERE hour >= ?1 AND hour < ?2 AND substr(key, 1, 7) = 'socket.'
        AND key NOT IN ('socket.ask', 'socket.ask-thread') GROUP BY hour",
];

fn blank() -> Vec<Value> {
    vec![Value::Null; HOURS]
}

impl Storage {
    /// The reply of `series`: `from` and 24 hourly entries per metric.
    pub fn series(&self, now_ms: i64) -> Result<Value, StorageError> {
        let first = now_ms.div_euclid(HOUR_MS) * HOUR_MS - (HOURS as i64 - 1) * HOUR_MS;
        let last = first + HOURS as i64 * HOUR_MS;
        let (from, until) = (iso_string(first), iso_string(last));
        let labels: Vec<String> = (0..HOURS as i64)
            .map(|hour| iso_string(first + hour * HOUR_MS)[..13].to_string())
            .collect();
        let slot = |label: &str| labels.iter().position(|known| known == label);
        self.with("read series", |conn| {
            let mut wakes = blank();
            let mut ok = blank();
            let mut failed = blank();
            let mut tokens = blank();
            let mut socket = blank();
            let rows = |sql: &str| {
                query_all(conn, sql, params![from, until], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, Option<i64>>(1)?,
                        row.get::<_, Option<i64>>(2)?,
                    ))
                })
            };
            for (label, count, _) in rows(SERIES_QUERIES[0])? {
                if let Some(at) = slot(&label) {
                    wakes[at] = count.into();
                }
            }
            for (label, passed, broke) in rows(SERIES_QUERIES[1])? {
                if let Some(at) = slot(&label) {
                    ok[at] = passed.into();
                    failed[at] = broke.into();
                }
            }
            for (label, sum, _) in rows(SERIES_QUERIES[2])? {
                if let Some(at) = slot(&label) {
                    tokens[at] = sum.into();
                }
            }
            let latency = query_all(conn, SERIES_QUERIES[3], params![first, last], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, i64>(2)?,
                ))
            })?;
            for (hour, micros, calls) in latency {
                let at = ((hour - first) / HOUR_MS) as usize;
                if calls > 0 && at < HOURS {
                    socket[at] = (micros as f64 / calls as f64 / 1000.0).into();
                }
            }
            Ok(serde_json::json!({
                "from": from,
                "wakes": wakes,
                "ticksOk": ok,
                "ticksFailed": failed,
                "tokens": tokens,
                "socketMs": socket,
            }))
        })
    }
}
