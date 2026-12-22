//! The owner's :eyes: reaction on a message with PR links starts its reviews as a mention
//! would. Only live `reaction_added` events count: reactions are never read from history.
use super::api::{SlackError, TokenKind};
use super::intent::pr_links;
use super::router::field;
use super::{Accepted, Ack, Request, Slack};
use crate::storage::db::{SlackInboxKind, SlackInboxRow, SlackInboxState, StorageError};
use crate::time::iso_string;
use serde_json::{Value, json};

/// An event older than this is a replay after an outage, not a fresh reaction.
const FRESH_MS: i64 = 10 * 60_000;

/// A Slack timestamp (`seconds.fraction`) in milliseconds.
pub(super) fn slack_ms(ts: &str) -> Option<i64> {
    let (seconds, fraction) = ts.split_once('.')?;
    if seconds.is_empty()
        || seconds.len() > 12
        || fraction.is_empty()
        || fraction.len() > 6
        || !seconds
            .bytes()
            .chain(fraction.bytes())
            .all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let millis = format!("{fraction:0<3}")[..3].parse::<i64>().ok()?;
    Some(seconds.parse::<i64>().ok()? * 1000 + millis)
}

impl Slack {
    fn reaction_channel(&self, channel: &str) -> bool {
        self.config.tech_pr_channel.as_deref() == Some(channel)
            || self
                .config
                .review_reaction_channels
                .iter()
                .any(|listed| listed == channel)
    }

    /// Records the moment the trigger was first enabled, so an event from before it is a replay.
    pub(super) fn arm_reactions(&self) {
        if self.config.tech_pr_channel.is_none() && self.config.review_reaction_channels.is_empty()
        {
            return;
        }
        if let Err(error) = self.storage.reaction_enabled_at((self.now)()) {
            self.fatal(&error);
        }
    }

    pub(super) fn accept_reaction(&self, event: &Value) -> Accepted {
        let plain = |pointer: &str| field(Some(event), pointer);
        let (Some(channel), Some(ts), Some(event_ts)) = (
            plain("/item/channel"),
            plain("/item/ts"),
            plain("/event_ts"),
        ) else {
            return Accepted::Nothing;
        };
        if plain("/user") != Some(&self.config.owner)
            || plain("/reaction") != Some("eyes")
            || plain("/item/type") != Some("message")
            || !self.reaction_channel(channel)
        {
            return Accepted::Nothing;
        }
        let now = (self.now)();
        let (Some(at), Some(_)) = (slack_ms(event_ts), slack_ms(ts)) else {
            return Accepted::Nothing;
        };
        if now - at > FRESH_MS {
            return Accepted::Nothing;
        }
        let claimed = self.storage.reaction_enabled_at(now).and_then(|enabled| {
            if at < enabled {
                return Ok(false);
            }
            self.storage.claim_reaction_trigger(channel, ts, event_ts)
        });
        match claimed {
            Ok(true) => Accepted::Reaction {
                channel: channel.to_string(),
                ts: ts.to_string(),
            },
            Ok(false) => Accepted::Nothing,
            Err(error) => {
                self.fatal(&error);
                Accepted::Nothing
            }
        }
    }

    async fn reacted_message(&self, channel: &str, ts: &str) -> Result<Option<Value>, SlackError> {
        let (token, _) = self.reader().await?;
        let page = self
            .api
            .replies(
                &token,
                &json!({
                    "channel": channel,
                    "ts": ts,
                    "oldest": ts,
                    "latest": ts,
                    "inclusive": true,
                    "limit": 1,
                }),
            )
            .await?;
        Ok(page
            .get("messages")
            .and_then(Value::as_array)
            .and_then(|messages| messages.iter().find(|message| message["ts"] == ts))
            .cloned())
    }

    pub(super) async fn follow_reaction(
        &self,
        channel: &str,
        ts: &str,
    ) -> Result<(), StorageError> {
        let message = match self.reacted_message(channel, ts).await {
            Ok(message) => message,
            Err(error) => {
                (self.log)(&format!("slack: reaction message unreadable: {error}"));
                return Ok(());
            }
        };
        let Some(message) = message else {
            return Ok(());
        };
        let text = message["text"].as_str().unwrap_or_default();
        if pr_links(text).is_empty() {
            return Ok(());
        }
        let thread = message["thread_ts"]
            .as_str()
            .filter(|thread| *thread != ts)
            .map(str::to_string);
        let row = SlackInboxRow {
            channel: channel.to_string(),
            ts: ts.to_string(),
            thread_ts: thread.clone(),
            kind: SlackInboxKind::Command,
            target: Some("review".to_string()),
            text: text.to_string(),
            state: SlackInboxState::Running,
            created_at: iso_string((self.now)()),
        };
        let root = thread.as_deref().unwrap_or(ts);
        let targets: Vec<&str> = std::iter::once(ts)
            .chain((root != ts).then_some(root))
            .collect();
        // The bot's :eyes: goes on before the owner's comes off and before the
        // start, so the message never shows no reviewer while it runs.
        for target in &targets {
            self.enqueue(Request::React {
                channel: channel.to_string(),
                ts: target.to_string(),
                name: "eyes",
            });
        }
        self.enqueue(Request::OwnerUnreact {
            channel: channel.to_string(),
            ts: ts.to_string(),
        });
        match self.start_from("review", &row, root, true).await {
            Ok(started) => self.reply_plain(channel, root, &format!("Started {started}"), None),
            Err(error) => {
                for target in &targets {
                    self.enqueue(Request::Unreact {
                        channel: channel.to_string(),
                        ts: target.to_string(),
                        name: "eyes",
                    });
                }
                self.reply_plain(
                    channel,
                    root,
                    &format!("Not started: {error}"),
                    Some(Ack {
                        channel: channel.to_string(),
                        ts: ts.to_string(),
                        ok: false,
                        status: false,
                    }),
                )
            }
        }
        Ok(())
    }

    /// Removes the owner's own :eyes: with the optional user token; without one it stays.
    pub(super) async fn remove_owner_eyes(&self, channel: &str, ts: &str) {
        let Some(token) = self
            .keychain_token(TokenKind::User, &self.config.user_keychain)
            .await
        else {
            return;
        };
        let removed = self
            .api
            .call(
                &token,
                "reactions.remove",
                &json!({ "channel": channel, "timestamp": ts, "name": "eyes" }),
            )
            .await;
        match removed {
            Ok(_) => {}
            Err(SlackError::Other(code)) if code == "no_reaction" => {}
            Err(SlackError::Auth(code)) => self.once(
                "owner eyes",
                &format!("slack: owner eyes not removed: user token refused: {code}"),
            ),
            Err(error) => self.dropped("owner eyes", &error),
        }
    }
}
