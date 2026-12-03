//! Discovery of human PR announcements, read by the board and the recap.
//! It only reads the channel; the one post is the fixed notice (see `fixed`), a reply in
//! the thread of an announced PR whose review the owner fixed.
use super::Slack;
use super::api::SlackError;
use super::writer::{Built, Delivery};
use crate::daemon::daemon::PRUNE_AGE_MS;
use crate::daemon::prs::POLL_MS;
use crate::storage::db::{StorageError, TechPrMessage, TechPrScan};
use regex::Regex;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::sync::LazyLock;

/// How far back the announcement channel is read and kept.
pub(crate) const WINDOW_MS: i64 = PRUNE_AGE_MS - 60 * 60_000;
const PAGE_MS: i64 = 60_000;
static PR_URL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"https://github\.com/([A-Za-z0-9_.-]+)/([A-Za-z0-9_.-]+)/pull/([1-9][0-9]*)")
        .expect("valid PR link pattern")
});

fn links(text: &str) -> Vec<(String, i64)> {
    PR_URL
        .captures_iter(text)
        .filter_map(|c| {
            let matched = c.get(0)?;
            if matched.start() > 0
                && !text[..matched.start()]
                    .chars()
                    .next_back()
                    .is_some_and(|c| c.is_whitespace() || "<(".contains(c))
            {
                return None;
            }
            let tail = &text[matched.end()..];
            let sentence_end = tail.starts_with('.')
                && tail[1..]
                    .chars()
                    .next()
                    .is_none_or(|c| c.is_whitespace() || ">)".contains(c));
            if !sentence_end
                && !tail
                    .chars()
                    .next()
                    .is_none_or(|c| c.is_whitespace() || ">|/?#),".contains(c))
            {
                return None;
            }
            let number = c[3].parse::<i64>().ok()?;
            Some((format!("{}/{}", &c[1], &c[2]).to_ascii_lowercase(), number))
        })
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

fn timestamp(now: i64) -> String {
    format!("{}.{:06}", now / 1000, (now % 1000) * 1000)
}

fn message(channel: &str, value: &Value, now: i64) -> Option<TechPrMessage> {
    if value.get("bot_id").is_some()
        || value["subtype"]
            .as_str()
            .is_some_and(|subtype| !["file_share", "thread_broadcast"].contains(&subtype))
        || value["user"].as_str().is_none_or(str::is_empty)
    {
        return None;
    }
    let ts = value["ts"].as_str()?;
    let (seconds, fraction) = ts.split_once('.')?;
    if seconds.is_empty()
        || fraction.is_empty()
        || ts.len() > 24
        || !seconds
            .bytes()
            .chain(fraction.bytes())
            .all(|c| c.is_ascii_digit())
    {
        return None;
    }
    if seconds.parse::<i64>().ok()?.saturating_mul(1000) < now.saturating_sub(WINDOW_MS) {
        return None;
    }
    let prs = links(value["text"].as_str()?);
    (!prs.is_empty()).then(|| TechPrMessage {
        channel: channel.to_string(),
        ts: ts.to_string(),
        prs,
    })
}

impl Slack {
    async fn discover_tech_pr(&self, channel: &str) -> Result<(), StorageError> {
        let now = (self.now)();
        let mut scan = self
            .storage
            .tech_pr_scan(channel)?
            .unwrap_or_else(|| TechPrScan {
                channel: channel.to_string(),
                oldest: timestamp(now - WINDOW_MS),
                latest: timestamp(now),
                cursor: String::new(),
                next_at: 0,
            });
        if now < scan.next_at {
            return Ok(());
        }
        if scan.oldest == scan.latest {
            scan.latest = timestamp(now);
        }
        let build = || {
            Ok(Some(Built {
                method: "conversations.history",
                body: json!({"channel":channel,"oldest":scan.oldest,"latest":scan.latest,"inclusive":true,"limit":100,"cursor":scan.cursor}),
                rev: 0,
                closed: false,
            }))
        };
        let response = match self.deliver_deferred(&build).await? {
            Delivery::Sent { response, .. } => response,
            Delivery::Failed(error) => {
                if matches!(&error, SlackError::Other(code) if code == "invalid_cursor") {
                    // Keep both bounds: replaying this window cannot lose a page.
                    scan.cursor.clear();
                }
                scan.next_at = now.saturating_add(match &error {
                    SlackError::RateLimited { retry_after } => {
                        i64::try_from(retry_after.unwrap_or(60))
                            .unwrap_or(i64::MAX)
                            .saturating_mul(1000)
                            .max(PAGE_MS)
                    }
                    _ => POLL_MS as i64,
                });
                self.storage.save_tech_pr_page(&scan, &[])?;
                self.dropped("tech pr history", &error);
                return Ok(());
            }
            Delivery::Skipped => return Ok(()),
        };
        let Some(messages) = response["messages"].as_array() else {
            self.once(
                "tech pr history malformed",
                "slack: tech pr history dropped: no messages",
            );
            scan.next_at = now.saturating_add(POLL_MS as i64);
            self.storage.save_tech_pr_page(&scan, &[])?;
            return Ok(());
        };
        let cursor = response
            .pointer("/response_metadata/next_cursor")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if cursor.is_empty() && response["has_more"] == true {
            self.once(
                "tech pr history incomplete",
                "slack: tech pr history dropped: missing cursor",
            );
            scan.next_at = now.saturating_add(POLL_MS as i64);
            self.storage.save_tech_pr_page(&scan, &[])?;
            return Ok(());
        }
        let messages: Vec<_> = messages
            .iter()
            .filter_map(|m| message(channel, m, now))
            .collect();
        scan.cursor = cursor.to_string();
        if cursor.is_empty() {
            scan.oldest = scan.latest.clone();
        }
        scan.next_at = now.saturating_add(if cursor.is_empty() {
            POLL_MS as i64
        } else {
            PAGE_MS
        });
        self.storage.save_tech_pr_page(&scan, &messages)
    }

    pub(super) async fn sync_tech_pr(&self) -> Result<(), StorageError> {
        let Some(channel) = self.config.tech_pr_channel.as_deref() else {
            return Ok(());
        };
        self.discover_tech_pr(channel).await?;
        self.storage
            .prune_tech_pr_messages(((self.now)() - WINDOW_MS) / 1000)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_pr_links_plain_slack_suffixes_and_invalid_neighbors() {
        assert_eq!(
            links(
                "<https://github.com/O/R/pull/7|title (o/r#7)> https://github.com/o/r/pull/7/files#x https://github.com/o/r/pull/70?q=1"
            ),
            vec![("o/r".into(), 7), ("o/r".into(), 70)]
        );
        assert_eq!(
            links("https://github.com/o/r/pull/7 https://github.com/o/r/pull/8."),
            vec![("o/r".into(), 7), ("o/r".into(), 8)]
        );
        for text in [
            "https://github.com.evil/o/r/pull/7",
            "https://github.com/o/r/pull/7evil",
            "https://github.com/o/r/pull/7.8",
            "https://github.com/o/r/pull/0",
            "https://github.com/o/r/pull/99999999999999999999",
            "evilhttps://github.com/o/r/pull/7",
        ] {
            assert!(links(text).is_empty(), "{text}");
        }
    }
}
