//! Cron expressions: parsing and matching a wall-clock minute.

use regex::Regex;
use std::collections::BTreeSet;
use std::sync::OnceLock;

const FIELD_RANGES: [(u64, u64); 5] = [(0, 59), (0, 23), (1, 31), (1, 12), (0, 7)];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cron {
    pub minutes: BTreeSet<u64>,
    pub hours: BTreeSet<u64>,
    pub days: BTreeSet<u64>,
    pub months: BTreeSet<u64>,
    pub weekdays: BTreeSet<u64>,
    pub any_day: bool,
    pub any_weekday: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WallMinute {
    pub minute: u64,
    pub hour: u64,
    pub day: u64,
    pub month: u64,
    pub weekday: u64,
}

fn item_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| {
        // Literal pattern, valid by construction.
        Regex::new(r"^(?:\*|([0-9]+)(?:-([0-9]+))?)(?:/([0-9]+))?$").expect("cron item regex")
    })
}

/// A number the way JS reads it: too large to fit saturates, which every
/// comparison below treats like the huge float it would be.
fn number(text: &str) -> u64 {
    text.parse().unwrap_or(u64::MAX)
}

fn field(text: &str, (min, max): (u64, u64)) -> Option<BTreeSet<u64>> {
    let mut values = BTreeSet::new();
    for item in text.split(',') {
        let captures = item_pattern().captures(item)?;
        let from = captures.get(1).map(|m| number(m.as_str()));
        let to = captures.get(2).map(|m| number(m.as_str()));
        let step = captures.get(3).map(|m| number(m.as_str()));
        let every = step.unwrap_or(1);
        if every == 0 {
            return None;
        }
        let low = from.unwrap_or(min);
        let high = match (to, from, step) {
            (Some(to), _, _) => to,
            (None, None, _) | (None, Some(_), Some(_)) => max,
            (None, Some(_), None) => low,
        };
        if low < min || low > high || high > max {
            return None;
        }
        let mut value = low;
        while value <= high {
            values.insert(value);
            match value.checked_add(every) {
                Some(next) => value = next,
                None => break,
            }
        }
    }
    Some(values)
}

pub fn parse_cron(expression: &str) -> Option<Cron> {
    let texts: Vec<&str> = expression.split_whitespace().collect();
    if texts.len() != FIELD_RANGES.len() {
        return None;
    }
    let mut sets = Vec::with_capacity(texts.len());
    for (text, range) in texts.iter().zip(FIELD_RANGES) {
        sets.push(field(text, range)?);
    }
    let mut sets = sets.into_iter();
    // Five sets exist: the length was checked above.
    let (minutes, hours, days, months, mut weekdays) = (
        sets.next()?,
        sets.next()?,
        sets.next()?,
        sets.next()?,
        sets.next()?,
    );
    if weekdays.remove(&7) {
        weekdays.insert(0);
    }
    Some(Cron {
        minutes,
        hours,
        days,
        months,
        weekdays,
        any_day: texts[2].starts_with('*'),
        any_weekday: texts[4].starts_with('*'),
    })
}

pub fn cron_matches(cron: &Cron, at: &WallMinute) -> bool {
    if !cron.minutes.contains(&at.minute)
        || !cron.hours.contains(&at.hour)
        || !cron.months.contains(&at.month)
    {
        return false;
    }
    let day = cron.days.contains(&at.day);
    let weekday = cron.weekdays.contains(&at.weekday);
    if cron.any_day || cron.any_weekday {
        return day && weekday;
    }
    day || weekday
}
