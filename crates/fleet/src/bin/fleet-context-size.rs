//! `fleet-context-size`: the context size of each harness session, read from
//! its transcripts.
//!
//! Intentional difference: `--since` accepts the ISO 8601 forms `Date.parse`
//! reads (`YYYY`, `YYYY-MM`, `YYYY-MM-DD` as UTC; date-time with an offset or
//! `Z`, or local time without one), not every format V8 tolerates.

use fleet::args::parse_string_options;
use fleet::config::schema::ConfiguredHomes;
use fleet::harness::transcripts::{read_context_size, resolve_homes};
use jiff::Timestamp;
use jiff::civil::DateTime;
use jiff::tz::TimeZone;
use std::path::Path;
use std::process::exit;

const KINDS: [&str; 3] = ["claude", "codex", "pi"];

fn usage(message: &str) -> ! {
    eprint!(
        "{message}\nusage: context-size --harness claude|codex|pi --cwd <dir> [--home <dir>] [--since <iso>]\n"
    );
    exit(2);
}

/// `Date.parse` of an ISO date, in ms; `None` for NaN.
fn parse_date(text: &str) -> Option<f64> {
    let text = text.trim();
    let date_only = |candidate: &str| -> Option<i64> {
        let padded = match candidate.len() {
            4 => format!("{candidate}-01-01"),
            7 => format!("{candidate}-01"),
            _ => candidate.to_string(),
        };
        let date: jiff::civil::Date = padded.parse().ok()?;
        let timestamp = date
            .at(0, 0, 0, 0)
            .to_zoned(TimeZone::UTC)
            .ok()?
            .timestamp();
        Some(timestamp.as_millisecond())
    };
    if !text.contains('T') {
        return date_only(text).map(|ms| ms as f64);
    }
    if let Ok(timestamp) = text.parse::<Timestamp>() {
        return Some(timestamp.as_millisecond() as f64);
    }
    let local: DateTime = text.parse().ok()?;
    let zoned = local.to_zoned(TimeZone::system()).ok()?;
    Some(zoned.timestamp().as_millisecond() as f64)
}

fn main() {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let values = match parse_string_options(&argv, &["harness", "cwd", "home", "since"]) {
        Ok(values) => values,
        Err(message) => usage(&message),
    };
    let kind = match values.get("harness") {
        Some(kind) if !kind.is_empty() && KINDS.contains(&kind.as_str()) => kind.as_str(),
        _ => usage("--harness must be claude, codex or pi"),
    };
    let cwd = match values.get("cwd") {
        Some(cwd) if Path::new(cwd).is_absolute() => cwd.as_str(),
        _ => usage("--cwd must be an absolute path"),
    };
    let home = values.get("home");
    if let Some(home) = home
        && !Path::new(home).is_absolute()
    {
        usage("--home must be an absolute path");
    }
    let since_ms = match values.get("since") {
        None => 0.0,
        Some(since) => match parse_date(since) {
            Some(ms) => ms,
            None => usage("--since must be an ISO date"),
        },
    };
    let mut configured = ConfiguredHomes::default();
    if let Some(home) = home {
        match kind {
            "claude" => configured.claude = Some(home.clone()),
            "codex" => configured.codex = Some(home.clone()),
            _ => configured.pi = Some(home.clone()),
        }
    }
    let homes = resolve_homes(&configured, None);
    match read_context_size(kind, cwd, since_ms, &homes, None) {
        None => {
            eprintln!("no transcript with a context size for {kind} in {cwd}");
            exit(1);
        }
        Some(size) => match serde_json::to_string(&size) {
            Ok(json) => println!("{json}"),
            Err(error) => {
                eprintln!("{error}");
                exit(1);
            }
        },
    }
}
