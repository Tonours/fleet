//! The PR recap: which of the owner's PRs are ready to announce and not yet announced.
use super::prs::{SeenPr, clean_text, pr_red};
use super::slack::quiet::{local_minute_today, zone_of};
use crate::storage::db::{EventKind, OwnerEvent, TechPrScan};
use crate::time::parse_ms;
use jiff::Timestamp;
use jiff::civil::Weekday;
use serde_json::{Value, json};
use std::collections::HashSet;

const MINUTE_MS: i64 = 60_000;
/// A recap whose window ends this long before its delivery limit still has time to be posted.
const POST_MARGIN_MS: i64 = 30 * MINUTE_MS;
/// The last slot of the day may be delivered this long after it.
const LAST_LIMIT_MS: i64 = 180 * MINUTE_MS;
/// A scan must have started this recently for a recap to be computed from it.
const SCAN_FRESH_MS: i64 = 5 * MINUTE_MS;
/// A search older than this is not evaluated: the next pass tries again.
pub const SEARCH_FRESH_MS: i64 = 2 * MINUTE_MS;
/// How long a PR whose mergeability is `UNKNOWN` is waited for.
pub const UNKNOWN_WAIT_MS: i64 = 10 * MINUTE_MS;
/// The most ready PRs one message lists.
const MAX_READY: usize = 20;
/// The most lines the morning point lists.
const MAX_POINT: usize = 10;
const TITLE_CHARS: usize = 80;
/// A PR opened longer ago than this may have been announced before Fleet's channel history.
const HISTORY_MS: i64 = 30 * 24 * 60 * 60_000;
/// Subjects of recap reports start with this.
pub const SUBJECT_PREFIX: &str = "pr-recap:";

/// Whether `event` is a PR recap report.
pub fn is_recap(event: &OwnerEvent) -> bool {
    event.kind == EventKind::Report && event.subject.starts_with(SUBJECT_PREFIX)
}

/// The recap settings the PR observer needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// Local minutes of the day of the slots.
    pub at: Vec<u16>,
    /// The announcement channel (`[slack] tech_pr_channel`).
    pub channel: String,
    pub timezone: String,
}

/// One scheduled recap time of a working day.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Slot {
    /// `<local date>T<HH:MM>`.
    pub label: String,
    pub start: i64,
    /// The computation window is `[start, end)`.
    pub end: i64,
    /// A recorded recap is not posted from this instant on.
    pub limit: i64,
}

impl Slot {
    pub fn subject(&self) -> String {
        format!("{SUBJECT_PREFIX}{}", self.label)
    }

    pub fn time(&self) -> &str {
        self.label.split_once('T').map_or("", |(_, time)| time)
    }
}

/// The slot whose computation window holds `now`, if it is a working day (Monday to Friday
/// in `timezone`). `at` may be unsorted.
pub fn slot_at(now: i64, timezone: &str, at: &[u16]) -> Option<Slot> {
    let local = Timestamp::from_millisecond(now)
        .ok()?
        .to_zoned(zone_of(timezone));
    if matches!(local.weekday(), Weekday::Saturday | Weekday::Sunday) {
        return None;
    }
    let mut minutes = at.to_vec();
    minutes.sort_unstable();
    minutes.dedup();
    let starts: Vec<i64> = minutes
        .iter()
        .map(|minute| local_minute_today(now, timezone, *minute))
        .collect();
    minutes.iter().enumerate().find_map(|(index, minute)| {
        let start = starts[index];
        let limit = starts
            .get(index + 1)
            .copied()
            .unwrap_or(start + LAST_LIMIT_MS);
        let end = limit - POST_MARGIN_MS;
        (start <= now && now < end).then(|| Slot {
            label: format!("{}T{:02}:{:02}", local.date(), minute / 60, minute % 60),
            start,
            end,
            limit,
        })
    })
}

/// The start of the last slot of the previous working day (Monday to Friday in `timezone`),
/// where the morning point begins. Dates are calendar dates, so a daylight-saving change
/// between the two days moves nothing. `at` may be unsorted; `None` without slots.
pub fn point_since(now: i64, timezone: &str, at: &[u16]) -> Option<i64> {
    let zone = zone_of(timezone);
    let last = *at.iter().max()?;
    let mut day = Timestamp::from_millisecond(now)
        .ok()?
        .to_zoned(zone.clone())
        .date();
    loop {
        day = day.yesterday().ok()?;
        if !matches!(day.weekday(), Weekday::Saturday | Weekday::Sunday) {
            break;
        }
    }
    let hour = i8::try_from(last / 60).ok()?;
    let minute = i8::try_from(last % 60).ok()?;
    day.at(hour, minute, 0, 0)
        .to_zoned(zone)
        .ok()
        .map(|zoned| zoned.timestamp().as_millisecond())
}

/// The subject prefix shared by every recap of the local day of `slot`.
pub fn day_prefix(slot: &Slot) -> String {
    let date = slot.label.split_once('T').map_or("", |(date, _)| date);
    format!("{SUBJECT_PREFIX}{date}T")
}

/// Whether the announcement scan is finished, reaches `slot_start` and started less than
/// five minutes before `now`. A finished scan has equal bounds, the time it started, in
/// Slack's `seconds.micros` form.
pub fn scan_fresh(scan: Option<&TechPrScan>, slot_start: i64, now: i64) -> bool {
    let Some(scan) = scan else {
        return false;
    };
    let Some(started) = scan
        .latest
        .split_once('.')
        .map_or(scan.latest.as_str(), |(seconds, _)| seconds)
        .parse::<i64>()
        .ok()
        .map(|seconds| seconds * 1000)
    else {
        return false;
    };
    scan.oldest == scan.latest && started >= slot_start && now - started < SCAN_FRESH_MS
}

/// One PR of the ready list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ready<'a> {
    pub pr: &'a SeenPr,
    /// Opened before Fleet's channel history: its announcement may not be stored.
    pub predates_history: bool,
}

/// Whether `pr` is the owner's, open, not a draft, green, conflict free and linked from no
/// stored message of the announcement channel (`announced` holds `(repo lowercased, number)`).
pub fn is_ready(pr: &SeenPr, announced: &HashSet<(String, i64)>) -> bool {
    pr.mergeable == "MERGEABLE" && is_ready_but_mergeable(pr, announced)
}

/// Whether `pr` meets every condition of [`is_ready`] but mergeability.
pub fn is_ready_but_mergeable(pr: &SeenPr, announced: &HashSet<(String, i64)>) -> bool {
    pr.own
        && !pr.draft
        && pr.rollup.as_deref() == Some("SUCCESS")
        && !announced.contains(&(pr.repo.to_lowercase(), pr.number))
}

/// The ready PRs of a search, in its order.
pub fn ready<'a>(
    prs: &'a [SeenPr],
    announced: &HashSet<(String, i64)>,
    now: i64,
) -> Vec<Ready<'a>> {
    prs.iter()
        .filter(|pr| is_ready(pr, announced))
        .map(|pr| Ready {
            pr,
            predates_history: pr
                .created_at
                .is_some_and(|created| now - created > HISTORY_MS),
        })
        .collect()
}

/// A recap report body, ready for `record_report`.
#[derive(Debug, Clone, PartialEq)]
pub struct Message {
    pub text: String,
    pub items: Vec<Value>,
}

fn cut(title: &str) -> String {
    if title.chars().count() <= TITLE_CHARS {
        return title.to_string();
    }
    format!("{}…", title.chars().take(TITLE_CHARS).collect::<String>())
}

fn item(section: &str, url: Option<&str>, label: &str, note: &str) -> Value {
    json!({ "section": section, "url": url, "label": label, "note": note })
}

/// A PR merged or closed since the point began, as GitHub dates it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Closed {
    pub repo: String,
    pub branch: String,
    pub fork: bool,
    pub number: i64,
    pub url: String,
    pub title: String,
    pub closed_at: i64,
    pub merged: bool,
}

/// The closed-PR search: `total` is GitHub's `issueCount`, `prs` the first 30.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClosedSearch {
    pub total: i64,
    pub prs: Vec<Closed>,
}

pub const CLOSED_QUERY: &str = "query($q: String!) { search(query: $q, type: ISSUE, first: 30) { issueCount nodes { ... on PullRequest { number url title headRefName isCrossRepository closedAt merged repository { nameWithOwner } } } } }";

pub fn parse_closed(text: &str) -> Result<ClosedSearch, String> {
    let value: Value = serde_json::from_str(text).map_err(|error| error.to_string())?;
    if let Some(errors) = value.get("errors") {
        return Err(errors.to_string());
    }
    let search = value
        .pointer("/data/search")
        .ok_or_else(|| "no search in the answer".to_string())?;
    let total = search
        .get("issueCount")
        .and_then(Value::as_i64)
        .ok_or_else(|| "no issueCount in the answer".to_string())?;
    let text_at = |node: &Value, key: &str| node.get(key).and_then(Value::as_str).map(String::from);
    let prs = search
        .get("nodes")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice)
        .iter()
        .filter_map(|node| {
            Some(Closed {
                repo: node
                    .pointer("/repository/nameWithOwner")?
                    .as_str()?
                    .to_string(),
                branch: text_at(node, "headRefName").unwrap_or_default(),
                fork: node["isCrossRepository"] == true,
                number: node.get("number")?.as_i64()?,
                url: text_at(node, "url")?,
                title: clean_text(&text_at(node, "title").unwrap_or_default(), 200),
                closed_at: parse_ms(&text_at(node, "closedAt")?)?,
                merged: node.get("merged").and_then(Value::as_bool).unwrap_or(false),
            })
        })
        .collect();
    Ok(ClosedSearch { total, prs })
}

/// What an open PR of the owner asks of them now, from this pass's answer alone: feedback to
/// handle (changes requested, an unresolved thread or an inline comment), approved, or red CI.
pub fn open_state(pr: &SeenPr) -> Option<&'static str> {
    if !pr.own {
        return None;
    }
    if pr.review_changes
        || pr.open_threads > 0
        || pr.feedback.iter().any(|item| item.what == "inline")
        || pr.review_inline_unknown
    {
        Some("feedback to handle")
    } else if pr.review_complete && !pr.review_approvals.is_empty() {
        Some("approved")
    } else if pr_red(pr) {
        Some("red CI")
    } else {
        None
    }
}

/// The morning point: lines in order (merged or closed, then feedback, approved, red CI), at
/// most [`MAX_POINT`], then how many were left out.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Point {
    pub items: Vec<Value>,
    /// The closed-PR search failed twice: the list is missing and the message says so.
    pub closed_failed: bool,
}

/// `closed` is `None` when its search failed; only PRs closed at `since` or later count.
pub fn point(closed: Option<&ClosedSearch>, since: i64, open: &[SeenPr]) -> Point {
    let line = |section: &str, repo: &str, number: i64, url: &str, title: &str, note: &str| {
        item(
            section,
            Some(url),
            &format!("{repo}#{number} {}", cut(title)),
            note,
        )
    };
    let mut seen: HashSet<&str> = HashSet::new();
    let mut lines: Vec<(&str, Value)> = Vec::new();
    // Closed PRs GitHub counted but the page did not hold are only counted.
    let mut uncounted = 0;
    if let Some(closed) = closed {
        let kept: Vec<&Closed> = closed
            .prs
            .iter()
            .filter(|pr| pr.closed_at >= since && seen.insert(&pr.url))
            .collect();
        uncounted = usize::try_from(closed.total)
            .unwrap_or(0)
            .saturating_sub(closed.prs.len());
        lines.extend(kept.iter().map(|pr| {
            let note = if pr.merged { "merged" } else { "closed" };
            (
                "moved",
                line("moved", &pr.repo, pr.number, &pr.url, &pr.title, note),
            )
        }));
    }
    for wanted in ["feedback to handle", "approved", "red CI"] {
        for pr in open {
            if open_state(pr) == Some(wanted) && seen.insert(&pr.url) {
                let value = line("attention", &pr.repo, pr.number, &pr.url, &pr.title, wanted);
                lines.push(("attention", value));
            }
        }
    }
    let total = lines.len() + uncounted;
    let mut items: Vec<Value> = lines
        .iter()
        .take(MAX_POINT)
        .map(|(_, value)| value.clone())
        .collect();
    if total > items.len()
        && let Some((section, _)) = lines.get(items.len().saturating_sub(1))
    {
        items.push(item(
            section,
            None,
            &format!("{} more", total - items.len()),
            "",
        ));
    }
    Point {
        items,
        closed_failed: closed.is_none(),
    }
}

/// The recap message, morning point first. `None` when both parts are empty.
pub fn message(
    ready: &[Ready<'_>],
    unknown: usize,
    open_total: i64,
    read: i64,
    point: &Point,
) -> Option<Message> {
    if ready.is_empty() && point.items.is_empty() {
        return None;
    }
    let mut items: Vec<Value> = point.items.clone();
    items.extend(ready.iter().take(MAX_READY).map(|entry| {
        let note = if entry.predates_history {
            "announcement may predate Fleet's channel history"
        } else {
            ""
        };
        item(
            "ready",
            Some(&entry.pr.url),
            &format!(
                "{}#{} {}",
                entry.pr.repo,
                entry.pr.number,
                cut(&entry.pr.title)
            ),
            note,
        )
    }));
    if ready.len() > MAX_READY {
        items.push(item(
            "footer",
            None,
            &format!("{} more", ready.len() - MAX_READY),
            "",
        ));
    }
    if point.closed_failed {
        items.push(item(
            "footer",
            None,
            "merged and closed PRs could not be read from GitHub",
            "",
        ));
    }
    if open_total > read {
        items.push(item(
            "footer",
            None,
            &format!("{open_total} open PRs, only {read} read: the list may be incomplete"),
            "",
        ));
    }
    if unknown > 0 {
        items.push(item(
            "footer",
            None,
            &format!("{unknown} PR(s) left out: GitHub has not computed their mergeability"),
            "",
        ));
    }
    // Plain lines for surfaces that do not render `items`. `<` and `>` are swapped so a title
    // cannot become a Slack mention in a notification text.
    let text = items
        .iter()
        .map(|entry| {
            let field = |key: &str| entry[key].as_str().unwrap_or_default();
            let mut line = field("label")
                .replace('<', "\u{2039}")
                .replace('>', "\u{203a}");
            if let Some(url) = entry["url"].as_str() {
                line = format!("{line} {url}");
            }
            if !field("note").is_empty() {
                line = format!("{line} ({})", field("note"));
            }
            line
        })
        .collect::<Vec<_>>()
        .join("\n");
    Some(Message { text, items })
}

/// The body of the report that carries `message` for `slot`.
pub fn body(slot: &Slot, message: &Message, avoid: &str) -> Value {
    json!({
        "agent": "fleet",
        "trigger": format!("PR recap {}", slot.time()),
        "text": message.text,
        "items": message.items,
        "expires": slot.limit,
        "avoid": avoid,
    })
}
