use super::Slack;
use super::api::SlackError;
use super::writer::{Build, Built, Delivery};
use crate::storage::db::{SlackWatch, StorageError};
use crate::time::{iso_string, parse_ms};
use serde_json::json;

const LAST_WINDOW_MS: i64 = 60_000;
fn warning_text(minutes: u32) -> String {
    format!("fleet has not checked in for {minutes} min: the daemon may be down.")
}

const INVALID_ID: &str = "invalid_scheduled_message_id";

const LIST_PAGES_MAX: usize = 10;

impl Slack {
    async fn delete_scheduled(&self, channel: &str, id: &str) -> Result<bool, StorageError> {
        let build: Build<'_> = &|| {
            Ok(Some(Built {
                method: "chat.deleteScheduledMessage",
                body: json!({ "channel": channel, "scheduled_message_id": id }),
                rev: 0,
                closed: false,
            }))
        };
        Ok(match self.deliver(build).await? {
            Delivery::Sent { .. } => true,
            Delivery::Failed(SlackError::Other(code)) if code == INVALID_ID => true,
            Delivery::Failed(error) => {
                self.dropped("watch delete", &error);
                false
            }
            Delivery::Skipped => false,
        })
    }

    async fn forget_watch(&self, watch: &SlackWatch) -> Result<bool, StorageError> {
        let gone = self
            .delete_scheduled(&watch.channel, &watch.message_id)
            .await?;
        if gone {
            self.storage.clear_slack_watch()?;
        }
        Ok(gone)
    }

    /// Every scheduled warning of ours, across all pages; `None` when the
    /// listing is incomplete.
    async fn list_ours(
        &self,
        channel: &str,
        text: &str,
    ) -> Result<Option<Vec<(i64, String)>>, StorageError> {
        let mut ours = Vec::new();
        let mut cursor = String::new();
        for _ in 0..LIST_PAGES_MAX {
            let build: Build<'_> = &|| {
                let mut body = json!({ "channel": channel });
                if !cursor.is_empty() {
                    body["cursor"] = json!(cursor);
                }
                Ok(Some(Built {
                    method: "chat.scheduledMessages.list",
                    body,
                    rev: 0,
                    closed: false,
                }))
            };
            let response = match self.deliver(build).await? {
                Delivery::Sent { response, .. } => response,
                Delivery::Failed(error) => {
                    self.dropped("watch list", &error);
                    return Ok(None);
                }
                Delivery::Skipped => return Ok(None),
            };
            ours.extend(
                response["scheduled_messages"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|message| message["text"] == text)
                    .filter_map(|message| {
                        Some((
                            message["post_at"].as_i64()? * 1000,
                            message["id"].as_str()?.to_string(),
                        ))
                    }),
            );
            match response["response_metadata"]["next_cursor"].as_str() {
                Some(next) if !next.is_empty() => cursor = next.to_string(),
                _ => return Ok(Some(ours)),
            }
        }
        (self.log)("slack: watch list dropped: too many pages");
        Ok(None)
    }

    async fn delete_others(
        &self,
        channel: &str,
        ours: &[(i64, String)],
        keep: Option<&str>,
    ) -> Result<bool, StorageError> {
        let mut clean = true;
        for (_, id) in ours.iter().filter(|(_, id)| Some(id.as_str()) != keep) {
            clean &= self.delete_scheduled(channel, id).await?;
        }
        Ok(clean)
    }

    /// Deletes every scheduled warning of ours but `keep`; a failure is retried next round.
    async fn clean_ours(
        &self,
        channel: &str,
        text: &str,
        keep: Option<&str>,
    ) -> Result<(), StorageError> {
        let clean = match self.list_ours(channel, text).await? {
            Some(ours) => self.delete_others(channel, &ours, keep).await?,
            None => false,
        };
        self.watch_dirty.set(!clean);
        Ok(())
    }

    async fn adopt_scheduled(
        &self,
        channel: &str,
        text: &str,
        now: i64,
    ) -> Result<Option<bool>, StorageError> {
        let Some(ours) = self.list_ours(channel, text).await? else {
            return Ok(None);
        };
        let Some((post_at, id)) = ours
            .iter()
            .filter(|(at, _)| at - now > LAST_WINDOW_MS)
            .max()
            .cloned()
        else {
            self.watch_dirty
                .set(!self.delete_others(channel, &ours, None).await?);
            return Ok(Some(false));
        };
        self.watch_dirty
            .set(!self.delete_others(channel, &ours, Some(&id)).await?);
        self.storage.set_slack_watch(&SlackWatch {
            channel: channel.to_string(),
            message_id: id,
            post_at: iso_string(post_at),
        })?;
        Ok(Some(true))
    }

    pub(super) async fn watch(&self) -> Result<(), StorageError> {
        let Some(minutes) = self.config.silent_after else {
            return Ok(());
        };
        let window = i64::from(minutes) * 60_000;
        let now = (self.now)();
        if let Some(watch) = self.storage.slack_watch()? {
            let left = parse_ms(&watch.post_at).map_or(0, |at| at - now);
            if left <= LAST_WINDOW_MS {
                self.storage.clear_slack_watch()?;
            } else if left * 2 >= window {
                if self.watch_dirty.get()
                    && let Some(channel) = self.dm_channel().await?
                {
                    self.clean_ours(&channel, &warning_text(minutes), Some(&watch.message_id))
                        .await?;
                }
                return Ok(());
            } else if !self.forget_watch(&watch).await? {
                return Ok(());
            }
        }
        let Some(channel) = self.dm_channel().await? else {
            return Ok(());
        };
        let text = warning_text(minutes);
        match self.adopt_scheduled(&channel, &text, now).await? {
            Some(true) | None => return Ok(()),
            Some(false) => {}
        }
        let post_at = (now + window) / 1000 * 1000;
        let build: Build<'_> = &|| {
            Ok(Some(Built {
                method: "chat.scheduleMessage",
                body: json!({
                    "channel": channel,
                    "post_at": post_at / 1000,
                    "text": text,
                }),
                rev: 0,
                closed: false,
            }))
        };
        match self.deliver_with(build, false).await? {
            Delivery::Sent { response, .. } => match response["scheduled_message_id"].as_str() {
                Some(id) => {
                    self.storage.set_slack_watch(&SlackWatch {
                        channel: channel.clone(),
                        message_id: id.to_string(),
                        post_at: iso_string(post_at),
                    })?;
                    self.clean_ours(&channel, &text, Some(id)).await?;
                }
                None => (self.log)("slack: watch dropped: no scheduled_message_id"),
            },
            Delivery::Failed(error) => self.dropped("watch", &error),
            Delivery::Skipped => {}
        }
        Ok(())
    }

    pub(super) async fn unwatch(&self) -> Result<(), StorageError> {
        if let Some(watch) = self.storage.slack_watch()? {
            self.forget_watch(&watch).await?;
        }
        let Some(minutes) = self.config.silent_after else {
            return Ok(());
        };
        if let Some(channel) = self.dm_channel().await? {
            let text = warning_text(minutes);
            self.clean_ours(&channel, &text, None).await?;
        }
        Ok(())
    }
}
