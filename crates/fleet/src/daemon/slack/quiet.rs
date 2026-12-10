use crate::storage::db::{EventKind, OwnerEvent};
use jiff::Timestamp;
use jiff::tz::TimeZone;

pub fn class_of_event(event: &OwnerEvent) -> &'static str {
    match event.kind {
        EventKind::Approved => "approved",
        EventKind::Ready => "pr-ready",
        EventKind::Feedback => "feedback",
        EventKind::Red => "red",
        EventKind::Conflict => "conflict",
        EventKind::Ended => "ended",
        EventKind::Pane if event.text("why") == "idle" => "idle",
        EventKind::Pane => "blocked",
        EventKind::Thread => "thread",
        EventKind::Ticket => "ticket",
        EventKind::Budget => "budget",
        EventKind::Spend => "spend",
        EventKind::Report => "report",
    }
}

pub fn class_of_question(chain: &str) -> &'static str {
    match chain.split(':').next() {
        Some("review-failed") => "review-failed",
        Some("autofix-stopped") => "autofix-stopped",
        _ => "question",
    }
}

pub fn in_quiet(window: (u16, u16), minute: u16) -> bool {
    let (start, end) = window;
    if start <= end {
        minute >= start && minute < end
    } else {
        minute >= start || minute < end
    }
}

pub fn zone_of(timezone: &str) -> TimeZone {
    TimeZone::get(timezone).unwrap_or(TimeZone::UTC)
}

pub fn local_minute(ms: i64, timezone: &str) -> u16 {
    let Ok(timestamp) = Timestamp::from_millisecond(ms) else {
        return 0;
    };
    let local = timestamp.to_zoned(zone_of(timezone));
    u16::try_from(i16::from(local.hour()) * 60 + i16::from(local.minute())).unwrap_or(0)
}

pub fn local_minute_today(ms: i64, timezone: &str, minute: u16) -> i64 {
    let Ok(timestamp) = Timestamp::from_millisecond(ms) else {
        return ms;
    };
    let zone = zone_of(timezone);
    let hour = i8::try_from(minute / 60).unwrap_or(0);
    let minutes = i8::try_from(minute % 60).unwrap_or(0);
    timestamp
        .to_zoned(zone.clone())
        .date()
        .at(hour, minutes, 0, 0)
        .to_zoned(zone)
        .map_or(ms, |zoned| zoned.timestamp().as_millisecond())
}

pub fn last_digest_due(ms: i64, timezone: &str, minutes: &[u16]) -> i64 {
    minutes
        .iter()
        .map(|minute| last_daily_due(ms, timezone, *minute))
        .max()
        .unwrap_or(ms)
}

fn last_daily_due(ms: i64, timezone: &str, minute: u16) -> i64 {
    let today = local_minute_today(ms, timezone, minute);
    if ms >= today {
        return today;
    }
    let Ok(timestamp) = Timestamp::from_millisecond(ms) else {
        return ms;
    };
    let zone = zone_of(timezone);
    let hour = i8::try_from(minute / 60).unwrap_or(0);
    let minutes = i8::try_from(minute % 60).unwrap_or(0);
    timestamp
        .to_zoned(zone.clone())
        .date()
        .yesterday()
        .and_then(|date| date.at(hour, minutes, 0, 0).to_zoned(zone))
        .map_or(ms, |zoned| zoned.timestamp().as_millisecond())
}
