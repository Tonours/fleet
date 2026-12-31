//! Free-form bot message posting (`fleet say`) with broadcast/group mention
//! neutralization, bot-only auth, and lost-response reconciliation.

use super::Slack;
use super::api::SlackError;
use super::redact::redact;
use super::review_request::timestamp;
use super::writer::{Built, CHECK_WAIT_MS, Delivery, HISTORY_PAGES_MAX};
use crate::config::schema::is_slack_conversation;
use crate::daemon::asks::MAX_ASK_BYTES;
use crate::json::sha256_hex;
use crate::storage::db::{NewSlackSay, SlackSayRecord};
use crate::time::{iso_string, parse_ms};
use regex::Regex;
use serde_json::json;
use std::cell::RefCell;
use std::collections::HashSet;
use std::sync::LazyLock;

pub const MAX_SAY_CHARS: usize = 40_000;
pub const SAY_DEDUP_MS: i64 = 10 * 60_000;
const SAY_EVENT_TYPE: &str = "fleet_say";
const MAX_KEY_LEN: usize = 128;
const FLOOR_SKEW_SECS: i64 = 3600;

static PERMALINK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^https://[a-z0-9-]+(?:\.enterprise)?\.slack\.com/archives/([CGD][A-Z0-9]{2,20})/p([0-9]{10})([0-9]{6})/?(?:\?([^#]*))?(?:#.*)?$",
    )
    .expect("valid pattern")
});
static TS_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[0-9]{10}\.[0-9]{6}$").expect("valid pattern"));
static SPECIAL_TAG: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)<!\s*(channel|here|everyone|group)(?:\|[^<>]*)?>").expect("valid pattern")
});
static SUBTEAM_TAG: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)<!\s*subteam\^[^<>|]+(?:\|([^<>]*))?>").expect("valid pattern")
});
static RAW_BROADCAST_TAG: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)<(!\s*(?:channel|here|everyone|group|subteam)\b)").expect("valid pattern")
});
static BARE_BROADCAST: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)@(channel|here|everyone)").expect("valid pattern"));

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SayTarget {
    pub channel: String,
    pub thread_ts: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SayResult {
    pub channel: String,
    pub ts: String,
    pub thread_ts: Option<String>,
    pub permalink: String,
}

enum SayReconcile {
    Adopted(String),
    Absent,
    Pending(String),
}

struct InFlightGuard<'a> {
    set: &'a RefCell<HashSet<String>>,
    key: String,
}

impl Drop for InFlightGuard<'_> {
    fn drop(&mut self) {
        self.set.borrow_mut().remove(&self.key);
    }
}

/// Parses a Slack target: a message permalink (honoring `?thread_ts=`),
/// `[slack:]<channel>:<ts>`, or a bare `[slack:]<channel>` conversation ID.
pub fn parse_target(raw: &str) -> Option<SayTarget> {
    let raw = raw.trim();
    if let Some(found) = PERMALINK.captures(raw) {
        let channel = found[1].to_string();
        if !is_slack_conversation(&channel) {
            return None;
        }
        let msg_ts = format!("{}.{}", &found[2], &found[3]);
        let mut query_thread_ts: Option<String> = None;
        let mut query_cid: Option<String> = None;
        if let Some(query) = found.get(4) {
            for pair in query.as_str().split('&') {
                if pair.is_empty() {
                    continue;
                }
                let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
                match k {
                    "thread_ts" => {
                        if query_thread_ts.is_some() || !TS_RE.is_match(v) {
                            return None;
                        }
                        query_thread_ts = Some(v.to_string());
                    }
                    "cid" => {
                        if query_cid.is_some() || v != channel {
                            return None;
                        }
                        query_cid = Some(v.to_string());
                    }
                    _ => {}
                }
            }
        }
        return Some(SayTarget {
            channel,
            thread_ts: Some(query_thread_ts.unwrap_or(msg_ts)),
        });
    }
    let stripped = raw.strip_prefix("slack:").unwrap_or(raw);
    if let Some((channel, ts)) = stripped.split_once(':') {
        if is_slack_conversation(channel) && TS_RE.is_match(ts) {
            return Some(SayTarget {
                channel: channel.to_string(),
                thread_ts: Some(ts.to_string()),
            });
        }
        return None;
    }
    if is_slack_conversation(stripped) {
        return Some(SayTarget {
            channel: stripped.to_string(),
            thread_ts: None,
        });
    }
    None
}

pub fn validate_key(key: &str) -> Result<(), String> {
    let valid = (1..=MAX_KEY_LEN).contains(&key.len())
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b':'));
    if valid {
        Ok(())
    } else {
        Err(format!(
            "say refused: key must be 1 to {MAX_KEY_LEN} ASCII letters, digits, or . _ - :"
        ))
    }
}

fn neutralize_bare_broadcasts(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut last = 0;
    for m in BARE_BROADCAST.find_iter(input) {
        let start = m.start();
        let end = m.end();
        let after_alnum = bytes.get(end).is_some_and(u8::is_ascii_alphanumeric);
        let before = start.checked_sub(1).map(|i| bytes[i]);
        let before_is_alnum = before.is_some_and(|b| b.is_ascii_alphanumeric());
        let before_is_email_underscore = before == Some(b'_')
            && start >= 2
            && bytes[start - 2].is_ascii_alphanumeric()
            && bytes.get(end) == Some(&b'.')
            && bytes.get(end + 1).is_some_and(u8::is_ascii_alphabetic);
        if after_alnum || before_is_alnum || before_is_email_underscore {
            continue;
        }
        out.push_str(&input[last..start]);
        out.push_str("@\u{200B}");
        out.push_str(&input[start + 1..end]);
        last = end;
    }
    out.push_str(&input[last..]);
    out
}

/// Neutralizes `@channel`, `@here`, `@everyone`, and Slack broadcast/user-group
/// tags (`<!channel>`, `<!here>`, `<!everyone>`, `<!group>`, `<!subteam^...>`)
/// with a zero-width space so Slack never triggers broadcast or group
/// notifications. Runs to a fixed point so nested sequences cannot re-form a
/// live token.
pub fn neutralize_mentions(text: &str) -> String {
    let mut out = text.to_string();
    for _ in 0..4 {
        let step1 = SPECIAL_TAG.replace_all(&out, |caps: &regex::Captures| {
            format!("@\u{200B}{}", &caps[1])
        });
        let step2 = SUBTEAM_TAG.replace_all(&step1, |caps: &regex::Captures| {
            match caps.get(1).map(|m| m.as_str().trim()) {
                Some(label) if !label.is_empty() => {
                    let clean = label.strip_prefix('@').unwrap_or(label);
                    format!("@\u{200B}{clean}")
                }
                _ => "@\u{200B}subteam".to_string(),
            }
        });
        let step3 = RAW_BROADCAST_TAG.replace_all(&step2, "<\u{200B}$1");
        let step4 = neutralize_bare_broadcasts(&step3);
        if step4 == out {
            break;
        }
        out = step4;
    }
    out
}

/// Only errors that guarantee Slack rejected the request before publishing may
/// clear the `sending` row immediately. Unclassified errors (such as
/// `unknown_error` or `internal_error`) stay `sending` so retry reconciles.
fn definite_rejection(error: &SlackError) -> bool {
    match error {
        SlackError::Auth(_) | SlackError::Gone(_) | SlackError::RateLimited { .. } => true,
        SlackError::Transient(_) => false,
        SlackError::Other(code) => matches!(
            code.as_str(),
            "not_in_channel"
                | "is_archived"
                | "msg_too_long"
                | "no_text"
                | "thread_not_found"
                | "restricted_action"
                | "restricted_action_read_only_channel"
                | "restricted_action_thread_only_channel"
                | "restricted_action_non_threadable_channel"
                | "cannot_reply_to_message"
                | "cant_post_in_channel"
                | "invalid_arguments"
                | "invalid_metadata_schema"
                | "metadata_too_large"
                | "no_permission"
                | "ekm_access_denied"
        ),
    }
}

fn time_floor_ts(now_ms: i64) -> String {
    let secs = (now_ms / 1000).saturating_sub(FLOOR_SKEW_SECS).max(0);
    format!("{secs:010}.000000")
}

fn ts_key(ts: &str) -> Option<(u64, u32)> {
    let (secs, micros) = ts.split_once('.')?;
    Some((secs.parse().ok()?, micros.parse().ok()?))
}

fn newer_ts(a: Option<String>, b: String) -> String {
    match a {
        Some(prev) if ts_key(&prev) > ts_key(&b) => prev,
        _ => b,
    }
}

impl Slack {
    /// Posts `text` verbatim via the Fleet bot token (`xoxb-...`), neutralizing
    /// broadcast/group mentions and refusing secrets. Reconciles lost responses
    /// against Slack history so retries never publish a duplicate.
    pub async fn post_verbatim(
        &self,
        target: &SayTarget,
        text: &str,
        key: Option<&str>,
        may_send: &dyn Fn() -> Result<(), String>,
    ) -> Result<SayResult, String> {
        if text.trim().is_empty() {
            return Err("say refused: text must not be empty".to_string());
        }
        if redact(text) != text {
            return Err("say refused: text contains a secret or token".to_string());
        }
        if let Some(key) = key {
            validate_key(key)?;
        }
        if text.chars().count() > MAX_SAY_CHARS {
            return Err(format!(
                "say refused: text exceeds {MAX_SAY_CHARS} characters"
            ));
        }
        if text.len() > MAX_ASK_BYTES {
            return Err(format!("say refused: text exceeds {MAX_ASK_BYTES} bytes"));
        }
        let clean_text = neutralize_mentions(text);
        if self.stopped.get() {
            return Err("say: slack is stopping".to_string());
        }
        may_send()?;
        if self.storage.paused().map_err(|e| e.to_string())? {
            return Err("say refused: fleet is paused".to_string());
        }

        let text_hash = sha256_hex(&format!(
            "{}\0{}\0{clean_text}",
            target.channel,
            target.thread_ts.as_deref().unwrap_or("")
        ));
        let dedup_key = match key {
            Some(k) => format!("key:{k}"),
            None => format!("auto:{text_hash}"),
        };
        if !self.say_in_flight.borrow_mut().insert(dedup_key.clone()) {
            return Err("say refused: this message is already being sent".to_string());
        }
        let _guard = InFlightGuard {
            set: &self.say_in_flight,
            key: dedup_key.clone(),
        };

        if let Some(existing) = self
            .storage
            .slack_say(&dedup_key)
            .map_err(|e| e.to_string())?
        {
            if let Some(k) = key
                && (existing.channel != target.channel
                    || existing.thread_ts != target.thread_ts
                    || existing.text_hash != text_hash)
            {
                return Err(format!(
                    "say refused: key {k} was already used for a different message"
                ));
            }
            if existing.state == "sent" {
                let active = key.is_some()
                    || existing
                        .posted_at
                        .as_deref()
                        .and_then(parse_ms)
                        .is_some_and(|at| (self.now)() - at < SAY_DEDUP_MS);
                if active {
                    let ts = existing
                        .ts
                        .ok_or_else(|| "say: recorded post lacks ts".to_string())?;
                    let permalink = match existing.permalink {
                        Some(link) => link,
                        None => {
                            let link = self
                                .resolve_say_permalink(
                                    &existing.channel,
                                    &ts,
                                    existing.thread_ts.as_deref(),
                                    key.is_some(),
                                )
                                .await?;
                            self.storage
                                .set_slack_say_permalink(&dedup_key, &link)
                                .map_err(|e| e.to_string())?;
                            link
                        }
                    };
                    return Ok(SayResult {
                        channel: existing.channel,
                        ts,
                        thread_ts: existing.thread_ts,
                        permalink,
                    });
                }
            } else {
                match self.reconcile_say(&existing, key.is_some()).await? {
                    SayReconcile::Adopted(ts) => {
                        let at = iso_string((self.now)());
                        self.storage
                            .record_slack_say_sent(&dedup_key, &existing.channel, &ts, &at)
                            .map_err(|e| e.to_string())?;
                        self.say_checks.borrow_mut().remove(&dedup_key);
                        let active = key.is_some()
                            || parse_ms(&existing.started_at)
                                .is_some_and(|started| (self.now)() - started < SAY_DEDUP_MS);
                        if active {
                            let permalink = self
                                .resolve_say_permalink(
                                    &existing.channel,
                                    &ts,
                                    existing.thread_ts.as_deref(),
                                    key.is_some(),
                                )
                                .await?;
                            self.storage
                                .set_slack_say_permalink(&dedup_key, &permalink)
                                .map_err(|e| e.to_string())?;
                            return Ok(SayResult {
                                channel: existing.channel,
                                ts,
                                thread_ts: existing.thread_ts,
                                permalink,
                            });
                        }
                    }
                    SayReconcile::Absent => {
                        self.storage
                            .delete_slack_say(&dedup_key)
                            .map_err(|e| e.to_string())?;
                        self.say_checks.borrow_mut().remove(&dedup_key);
                    }
                    SayReconcile::Pending(reason) => return Err(reason),
                }
            }
        }

        may_send()?;
        if self.storage.paused().map_err(|e| e.to_string())? {
            return Err("say refused: fleet is paused".to_string());
        }
        let seq = self.say_seq.get().wrapping_add(1);
        self.say_seq.set(seq);
        let now = (self.now)();
        let attempt = sha256_hex(&format!("{dedup_key}:{now}:{seq}"));
        let last_post = self
            .storage
            .last_slack_post_ts(&target.channel)
            .map_err(|e| e.to_string())?;
        let floor_ts = newer_ts(last_post, time_floor_ts(now));
        let started_at = iso_string(now);
        self.storage
            .begin_slack_say(&NewSlackSay {
                dedup_key: &dedup_key,
                channel: &target.channel,
                thread_ts: target.thread_ts.as_deref(),
                text_hash: &text_hash,
                attempt: &attempt,
                floor_ts: Some(&floor_ts),
                started_at: &started_at,
            })
            .map_err(|e| e.to_string())?;

        let mut body = json!({
            "channel": target.channel,
            "text": clean_text,
            "mrkdwn": false,
            "link_names": false,
            "unfurl_links": false,
            "unfurl_media": false,
            "metadata": {
                "event_type": SAY_EVENT_TYPE,
                "event_payload": { "attempt": attempt },
            },
        });
        if let Some(thread_ts) = &target.thread_ts {
            body["thread_ts"] = json!(thread_ts);
        }
        let build = || {
            Ok(Some(Built {
                method: "chat.postMessage",
                body: body.clone(),
                rev: 0,
                closed: false,
            }))
        };
        let leave =
            || !self.stopped.get() && !self.storage.paused().unwrap_or(true) && may_send().is_ok();
        match self
            .deliver_guarded(&build, &leave)
            .await
            .map_err(|e| e.to_string())?
        {
            Delivery::Sent {
                response, sent_at, ..
            } => {
                let posted_channel = response["channel"]
                    .as_str()
                    .filter(|c| !c.is_empty())
                    .unwrap_or(&target.channel);
                let Some(posted_ts) = response["ts"].as_str().filter(|ts| timestamp(ts)) else {
                    self.say_checks
                        .borrow_mut()
                        .insert(dedup_key.clone(), (self.mono)());
                    return Err("say: Slack returned no valid message timestamp".to_string());
                };
                self.storage
                    .record_slack_say_sent(&dedup_key, posted_channel, posted_ts, &sent_at)
                    .map_err(|e| e.to_string())?;
                self.say_checks.borrow_mut().remove(&dedup_key);
                let permalink = self
                    .resolve_say_permalink(
                        posted_channel,
                        posted_ts,
                        target.thread_ts.as_deref(),
                        key.is_some(),
                    )
                    .await?;
                self.storage
                    .set_slack_say_permalink(&dedup_key, &permalink)
                    .map_err(|e| e.to_string())?;
                Ok(SayResult {
                    channel: posted_channel.to_string(),
                    ts: posted_ts.to_string(),
                    thread_ts: target.thread_ts.clone(),
                    permalink,
                })
            }
            Delivery::Failed(error) => {
                if definite_rejection(&error) {
                    self.storage
                        .delete_slack_say(&dedup_key)
                        .map_err(|e| e.to_string())?;
                    self.say_checks.borrow_mut().remove(&dedup_key);
                } else {
                    self.say_checks
                        .borrow_mut()
                        .insert(dedup_key.clone(), (self.mono)());
                }
                Err(format!("say: {error}"))
            }
            Delivery::Skipped => {
                self.storage
                    .delete_slack_say(&dedup_key)
                    .map_err(|e| e.to_string())?;
                self.say_checks.borrow_mut().remove(&dedup_key);
                may_send()?;
                if self.storage.paused().map_err(|e| e.to_string())? {
                    return Err("say refused: fleet is paused".to_string());
                }
                Err("say: slack is stopping".to_string())
            }
        }
    }

    async fn resolve_say_permalink(
        &self,
        channel: &str,
        ts: &str,
        thread_ts: Option<&str>,
        explicit_key: bool,
    ) -> Result<String, String> {
        let build = || {
            Ok(Some(Built {
                method: "chat.getPermalink",
                body: json!({ "channel": channel, "message_ts": ts }),
                rev: 0,
                closed: false,
            }))
        };
        if let Ok(Delivery::Sent { response, .. }) = self.deliver_with(&build, false).await
            && let Some(link) = response["permalink"]
                .as_str()
                .filter(|url| url.starts_with("https://"))
        {
            return Ok(link.to_string());
        }
        if let Some(team_url) = self.team_url().await.map_err(|e| e.to_string())? {
            let base = team_url.trim_end_matches('/');
            let compact = ts.replace('.', "");
            return Ok(match thread_ts {
                Some(root) => {
                    format!("{base}/archives/{channel}/p{compact}?thread_ts={root}&cid={channel}")
                }
                None => format!("{base}/archives/{channel}/p{compact}"),
            });
        }
        let hint = if explicit_key {
            "retry with the same --key to retrieve it without reposting"
        } else {
            "retry within 10m to retrieve it without reposting"
        };
        Err(format!(
            "say: message was posted ({channel}:{ts}) but its permalink could not be resolved; {hint}"
        ))
    }

    fn settle_absent(&self, dedup_key: &str, explicit_key: bool) -> SayReconcile {
        let since = self
            .say_checks
            .borrow()
            .get(dedup_key)
            .copied()
            .unwrap_or(self.started_mono);
        if (self.mono)() - since < CHECK_WAIT_MS {
            let window = if explicit_key {
                "retry shortly with the same --key"
            } else {
                "retry within 10m"
            };
            SayReconcile::Pending(format!(
                "say refused: previous send outcome is still uncertain; {window} to verify without duplicating"
            ))
        } else {
            SayReconcile::Absent
        }
    }

    async fn reconcile_say(
        &self,
        existing: &SlackSayRecord,
        explicit_key: bool,
    ) -> Result<SayReconcile, String> {
        let Some(bot_id) = self.own_bot_id().await.map_err(|e| e.to_string())? else {
            return Ok(SayReconcile::Pending(
                "say refused: previous send outcome is unknown and bot identity could not be checked"
                    .to_string(),
            ));
        };
        let oldest = existing
            .floor_ts
            .clone()
            .or_else(|| parse_ms(&existing.started_at).map(time_floor_ts));
        let mut cursor: Option<String> = None;
        let mut root_mismatch = false;
        for _ in 0..HISTORY_PAGES_MAX {
            let build = || {
                let mut body = json!({
                    "channel": existing.channel,
                    "include_all_metadata": true,
                    "limit": 100,
                });
                if let Some(root) = &existing.thread_ts {
                    body["ts"] = json!(root);
                }
                if let Some(oldest) = &oldest {
                    body["oldest"] = json!(oldest);
                }
                if let Some(cursor) = &cursor {
                    body["cursor"] = json!(cursor);
                }
                Ok(Some(Built {
                    method: if existing.thread_ts.is_some() {
                        "conversations.replies"
                    } else {
                        "conversations.history"
                    },
                    body,
                    rev: 0,
                    closed: false,
                }))
            };
            let response = match self
                .deliver_with(&build, false)
                .await
                .map_err(|e| e.to_string())?
            {
                Delivery::Sent { response, .. } => response,
                Delivery::Failed(SlackError::Other(code) | SlackError::Gone(code))
                    if existing.thread_ts.is_some()
                        && (code == "thread_not_found" || code == "message_not_found") =>
                {
                    return Ok(self.settle_absent(&existing.dedup_key, explicit_key));
                }
                Delivery::Failed(error) => {
                    return Ok(SayReconcile::Pending(format!(
                        "say refused: previous send outcome is unknown and Slack history could not be checked: {error}"
                    )));
                }
                Delivery::Skipped => {
                    return Ok(SayReconcile::Pending("say: slack is stopping".to_string()));
                }
            };
            let Some(messages) = response["messages"].as_array() else {
                return Ok(SayReconcile::Pending(
                    "say refused: previous send outcome is unknown and Slack returned unreadable history"
                        .to_string(),
                ));
            };
            if let Some(expected_root) = existing.thread_ts.as_deref()
                && let Some(actual_root) =
                    messages.first().and_then(|msg| msg["thread_ts"].as_str())
                && actual_root != expected_root
            {
                root_mismatch = true;
            }
            let found = messages.iter().find(|message| {
                let payload = &message["metadata"]["event_payload"];
                message["metadata"]["event_type"] == SAY_EVENT_TYPE
                    && payload["attempt"] == existing.attempt.as_str()
                    && message["bot_id"] == bot_id.as_str()
            });
            if let Some(ts) = found
                .and_then(|message| message["ts"].as_str())
                .filter(|ts| timestamp(ts))
            {
                return Ok(SayReconcile::Adopted(ts.to_string()));
            }
            match response["response_metadata"]["next_cursor"]
                .as_str()
                .filter(|next| !next.is_empty())
            {
                Some(next) => cursor = Some(next.to_string()),
                None if response["has_more"] == true => {
                    return Ok(SayReconcile::Pending(
                        "say refused: previous send outcome is unknown and Slack history pagination is incomplete"
                            .to_string(),
                    ));
                }
                None => {
                    if root_mismatch {
                        return Ok(SayReconcile::Pending(
                            "say refused: previous send outcome is uncertain because the target timestamp is not the thread root; check the thread and resend against the root ts with a new --key"
                                .to_string(),
                        ));
                    }
                    return Ok(self.settle_absent(&existing.dedup_key, explicit_key));
                }
            }
        }
        Ok(SayReconcile::Pending(
            "say refused: previous send outcome is unknown after reading the history page cap; check the channel, then resend with a new --key"
                .to_string(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_target_handles_permalinks_channel_ts_and_bare_channels() {
        assert_eq!(
            parse_target("https://acme.slack.com/archives/C0123ABCD/p1796749589800259"),
            Some(SayTarget {
                channel: "C0123ABCD".into(),
                thread_ts: Some("1796749589.800259".into()),
            })
        );
        assert_eq!(
            parse_target(
                "https://acme.enterprise.slack.com/archives/C0123ABCD/p1796749589800259?thread_ts=1796749000.000100&cid=C0123ABCD"
            ),
            Some(SayTarget {
                channel: "C0123ABCD".into(),
                thread_ts: Some("1796749000.000100".into()),
            })
        );
        assert_eq!(
            parse_target("C0123ABCD:1796749589.800259"),
            Some(SayTarget {
                channel: "C0123ABCD".into(),
                thread_ts: Some("1796749589.800259".into()),
            })
        );
        assert_eq!(
            parse_target("slack:G0123ABCD:1796749589.800259"),
            Some(SayTarget {
                channel: "G0123ABCD".into(),
                thread_ts: Some("1796749589.800259".into()),
            })
        );
        assert_eq!(
            parse_target("C0123ABCD"),
            Some(SayTarget {
                channel: "C0123ABCD".into(),
                thread_ts: None,
            })
        );
        assert_eq!(
            parse_target("slack:D0123ABCD"),
            Some(SayTarget {
                channel: "D0123ABCD".into(),
                thread_ts: None,
            })
        );
        for bad in [
            "",
            "#tech-pr",
            "tech-pr",
            "X0123ABCD",
            "C0123ABCD:not-a-ts",
            "https://evil.example.com/archives/C0123ABCD/p1796749589800259",
            "https://acme.slack.com/archives/C0123ABCD/p1796749589800259?thread_ts=bad",
            "https://acme.slack.com/archives/C0123ABCD/p1796749589800259?thread_ts=1796749000.000100&thread_ts=1796749000.000200",
            "https://acme.slack.com/archives/C0123ABCD/p1796749589800259?cid=C99999999",
            "https://acme.slack.com/archives/C0123ABCD/p1796749589800259?cid=C0123ABCD&cid=C0123ABCD",
        ] {
            assert_eq!(parse_target(bad), None, "{bad}");
        }
    }

    #[test]
    fn neutralize_mentions_blocks_broadcasts_and_groups_while_preserving_normal_text() {
        assert_eq!(
            neutralize_mentions("Hello @channel and @here and @everyone!"),
            "Hello @\u{200B}channel and @\u{200B}here and @\u{200B}everyone!"
        );
        assert_eq!(
            neutralize_mentions("_@channel_ @channel @here @everyone @channel @here"),
            "_@\u{200B}channel_ @\u{200B}channel @\u{200B}here @\u{200B}everyone @\u{200B}channel @\u{200B}here"
        );
        assert_eq!(
            neutralize_mentions(
                "Deploy done @channel. @here... now\n@everyone.\nhello @channel.com"
            ),
            "Deploy done @\u{200B}channel. @\u{200B}here... now\n@\u{200B}everyone.\nhello @\u{200B}channel.com"
        );
        assert_eq!(
            neutralize_mentions(
                "Ping <!channel> <!here|here> <!everyone> <!group> <!subteam^S123|@backend> <!subteam^S456>"
            ),
            "Ping @\u{200B}channel @\u{200B}here @\u{200B}everyone @\u{200B}group @\u{200B}backend @\u{200B}subteam"
        );
        assert_eq!(
            neutralize_mentions(
                "Nested <!chan<!channel>nel> and unclosed <!channel and <!group and <!subteam^S123"
            ),
            "Nested <!chan@\u{200B}channelnel> and unclosed <\u{200B}!channel and <\u{200B}!group and <\u{200B}!subteam^S123"
        );
        let unchanged = "PR #123 ready — cc <@U01234> in <#C01234>, contact ops@here.example.com and foo_@here.example.com and https://github.com/o/r/pull/1\nLine 2\n";
        assert_eq!(neutralize_mentions(unchanged), unchanged);
    }

    #[test]
    fn validate_key_bounds_characters() {
        assert!(validate_key("recap-2026:1_a.b").is_ok());
        assert!(validate_key("").is_err());
        assert!(validate_key("has space").is_err());
        assert!(validate_key("a/b").is_err());
        assert!(validate_key(&"a".repeat(129)).is_err());
    }
}
