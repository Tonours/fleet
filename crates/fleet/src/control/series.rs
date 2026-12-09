//! The Activity panel's data: the `series` reply, its validation, the
//! sparklines and the rows. Pure apart from `fetch_series`.

use crate::board::render::clean;
use crate::board::style::{Part, Tone, tone};
use crate::client::{self, ClientError};
use serde_json::{Value, json};
use std::fmt;
use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::rc::Rc;

/// Hourly entries per metric: the 24 UTC hours ending with the current one.
pub const HOURS: usize = 24;
/// The panel's title turns stale when its last good reply is older than this.
pub const SERIES_STALE_MS: i64 = 125_000;

const LABEL_WIDTH: usize = 10;
const BLOCKS: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
const UNSUPPORTED: &str = "series is not served by this daemon; run fleet-service update";

/// Why a `series` fetch failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SeriesError {
    /// The daemon answered `unknown_method`: it predates `series`.
    Unsupported,
    Unreachable(String),
    Timeout(String),
    Failed(String),
}

impl fmt::Display for SeriesError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported => f.write_str(UNSUPPORTED),
            Self::Unreachable(cause) | Self::Timeout(cause) | Self::Failed(cause) => {
                f.write_str(cause)
            }
        }
    }
}

/// A validated `series` reply: five arrays of 24 entries, oldest first.
#[derive(Debug, Clone, PartialEq)]
pub struct Series {
    pub from: String,
    pub wakes: Vec<Option<f64>>,
    pub ticks_ok: Vec<Option<f64>>,
    pub ticks_failed: Vec<Option<f64>>,
    pub tokens: Vec<Option<f64>>,
    pub socket_ms: Vec<Option<f64>>,
}

fn entries(reply: &Value, key: &str) -> Result<Vec<Option<f64>>, SeriesError> {
    let malformed = || SeriesError::Failed("malformed series".to_string());
    let list = reply
        .get(key)
        .and_then(Value::as_array)
        .filter(|list| list.len() == HOURS)
        .ok_or_else(malformed)?;
    list.iter()
        .map(|entry| match entry {
            Value::Null => Ok(None),
            Value::Number(number) => number
                .as_f64()
                .filter(|value| value.is_finite() && *value >= 0.0)
                .map(Some)
                .ok_or_else(malformed),
            _ => Err(malformed()),
        })
        .collect()
}

impl Series {
    /// The reply is valid only with `from` and five arrays of exactly 24
    /// entries, each `null` or a non-negative number.
    pub fn from_value(reply: &Value) -> Result<Self, SeriesError> {
        let from = reply
            .get("from")
            .and_then(Value::as_str)
            .ok_or_else(|| SeriesError::Failed("malformed series".to_string()))?;
        Ok(Self {
            from: from.to_string(),
            wakes: entries(reply, "wakes")?,
            ticks_ok: entries(reply, "ticksOk")?,
            ticks_failed: entries(reply, "ticksFailed")?,
            tokens: entries(reply, "tokens")?,
            socket_ms: entries(reply, "socketMs")?,
        })
    }
}

pub type SeriesFuture = Pin<Box<dyn Future<Output = Result<Series, SeriesError>>>>;
pub type SeriesFn = Rc<dyn Fn(&Path, Option<u64>) -> SeriesFuture>;

/// The owner-only `series` method of the daemon behind `socket`. It reads the
/// reply's `code` itself, so `unknown_method` is `Unsupported`.
pub fn fetch_series(socket: &Path, timeout_ms: Option<u64>) -> SeriesFuture {
    let socket = socket.to_path_buf();
    let timeout = timeout_ms.unwrap_or(5_000);
    Box::pin(async move {
        let body = json!({ "method": "series" });
        let reply =
            match tokio::task::spawn_blocking(move || client::request(&socket, &body, timeout))
                .await
            {
                Ok(reply) => reply,
                Err(error) => Err(ClientError::Failed(error.to_string())),
            }
            .map_err(|error| match error {
                ClientError::Unreachable(cause) => SeriesError::Unreachable(cause),
                ClientError::Timeout(cause) => SeriesError::Timeout(cause),
                ClientError::Failed(cause) => SeriesError::Failed(cause),
            })?;
        if reply.get("ok") != Some(&Value::Bool(true)) {
            return Err(
                if reply.get("code").and_then(Value::as_str) == Some("unknown_method") {
                    SeriesError::Unsupported
                } else {
                    SeriesError::Failed(match reply.get("error") {
                        _ if reply.get("code").and_then(Value::as_str) == Some("unavailable") => {
                            crate::board::run::refusal_text(&reply)
                        }
                        Some(Value::String(text)) => text.clone(),
                        Some(other) => other.to_string(),
                        None => "undefined".to_string(),
                    })
                },
            );
        }
        Series::from_value(reply.get("result").unwrap_or(&Value::Null))
    })
}

/// What the Activity panel knows: the last good series and why the last
/// fetch failed. Its in-flight flag is its own, apart from the board's.
#[derive(Debug, Clone, Default)]
pub struct Activity {
    pub series: Option<Series>,
    /// When the last good reply landed.
    pub fresh_at: i64,
    pub problem: Option<SeriesError>,
    pub inflight: bool,
}

/// One cell per hour: a blank for no row, else level `1 + floor(7 v / peak)`
/// of `▁` to `█`, so a recorded 0 still draws `▁`.
pub fn spark(values: &[Option<f64>]) -> String {
    let peak = values.iter().flatten().fold(0.0_f64, |top, v| top.max(*v));
    values
        .iter()
        .map(|value| match value {
            None => ' ',
            Some(value) if peak > 0.0 => {
                BLOCKS[((value / peak * 7.0).floor() as usize).min(BLOCKS.len() - 1)]
            }
            Some(_) => BLOCKS[0],
        })
        .collect()
}

/// What a line counts, which sets the form of its peak.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    Count,
    Tokens,
    Ms,
}

/// The line's largest entry: counts as integers, tokens as is below 10 000
/// then `12k` or `1.2M`, ms to one decimal; `-` when no hour has a row.
pub fn peak_text(values: &[Option<f64>], unit: Unit) -> String {
    let Some(peak) = values.iter().flatten().copied().reduce(f64::max) else {
        return "-".to_string();
    };
    match unit {
        Unit::Ms => format!("{peak:.1}"),
        Unit::Tokens if peak >= 1e6 => format!("{:.1}M", peak / 1e6),
        Unit::Tokens if peak >= 1e4 => format!("{:.0}k", peak / 1e3),
        Unit::Count | Unit::Tokens => format!("{peak:.0}"),
    }
}

fn line(label: &str, shade: Tone, values: &[Option<f64>], unit: Unit) -> Vec<Part> {
    vec![
        tone(Tone::Dim, format!("{label:<LABEL_WIDTH$} ")),
        tone(shade, spark(values)),
        tone(Tone::Dim, format!(" {}", peak_text(values, unit))),
    ]
}

impl Activity {
    /// The panel's title and rows at `now`.
    pub fn view(&self, now: i64) -> (String, Vec<Vec<Part>>) {
        let unsupported = matches!(self.problem, Some(SeriesError::Unsupported));
        let Some(series) = self.series.as_ref().filter(|_| !unsupported) else {
            let row = match &self.problem {
                Some(SeriesError::Unsupported) => UNSUPPORTED.to_string(),
                Some(problem) => format!("series: {}", clean(&problem.to_string())),
                None => "loading".to_string(),
            };
            return (
                "Activity 24 h UTC".to_string(),
                vec![vec![tone(Tone::Dim, row)]],
            );
        };
        let stale = now - self.fresh_at > SERIES_STALE_MS;
        let title = if stale {
            "Activity 24 h UTC · stale"
        } else {
            "Activity 24 h UTC"
        };
        let rows = vec![
            line("wakes", Tone::Cyan, &series.wakes, Unit::Count),
            line("ticks ok", Tone::Green, &series.ticks_ok, Unit::Count),
            line("failed", Tone::Red, &series.ticks_failed, Unit::Count),
            line("1-shot tok", Tone::Cyan, &series.tokens, Unit::Tokens),
            line("socket ms", Tone::Yellow, &series.socket_ms, Unit::Ms),
        ];
        (title.to_string(), rows)
    }
}
