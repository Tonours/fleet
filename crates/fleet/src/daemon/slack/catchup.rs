//! A bounded catch-up after the socket says hello: owner messages sent while the daemon was
//! stopped or reconnecting are read back from the history of the owner DM. A fresh one is
//! handled as if it had just arrived, an older one is stored as done and answered with a note
//! to send it again. The `(channel, ts)` key of the inbox keeps a message already received, or
//! already caught up, from running twice.
use super::api::SlackError;
use super::reaction::slack_ms;
use super::{Accepted, Request, Slack};
use crate::storage::db::SlackInboxState;
use serde_json::{Value, json};
use std::rc::Rc;

/// A missed message younger than this still runs.
const FRESH_MS: i64 = 10 * 60_000;
/// The furthest back one catch-up reads, whatever the last stored message.
const LOOKBACK_MS: i64 = 60 * 60_000;
/// The newest messages one history call returns.
const PAGE: u32 = 50;
const LATE: &str = "fleet was offline when you sent this, so it did not run. Send it again.";

/// A Slack timestamp for a moment in milliseconds.
fn stamp(ms: i64) -> String {
    format!("{}.{:06}", ms / 1000, (ms % 1000) * 1000)
}

impl Slack {
    /// Where a catch-up starts: taken when the socket says hello, before a live message can
    /// move it.
    pub(super) fn catch_up_mark(&self) -> Option<String> {
        match self.storage.slack_inbox_latest_dm() {
            Ok(mark) => mark,
            Err(error) => {
                self.fatal(&error);
                None
            }
        }
    }

    /// Reads the owner DM once from the newest message stored. A failure is logged and left
    /// to the next reconnect.
    pub async fn catch_up(self: &Rc<Self>) {
        self.catch_up_from(self.catch_up_mark()).await;
    }

    async fn dm_for_catch_up(&self, token: &str) -> Result<String, SlackError> {
        if let Some(dm) = self.dm.borrow().clone() {
            return Ok(dm);
        }
        let body = json!({ "users": self.config.owner });
        let opened = self.api.call(token, "conversations.open", &body).await?;
        let dm = opened
            .pointer("/channel/id")
            .and_then(Value::as_str)
            .ok_or_else(|| SlackError::Other("no_dm".to_string()))?
            .to_string();
        *self.dm.borrow_mut() = Some(dm.clone());
        Ok(dm)
    }

    pub(super) async fn catch_up_from(self: &Rc<Self>, mark: Option<String>) {
        let now = (self.now)();
        let floor = now - LOOKBACK_MS;
        let oldest = match mark {
            Some(ts) if slack_ms(&ts).is_some_and(|ms| ms > floor) => ts,
            _ => stamp(floor),
        };
        let fetched = match self.reader().await {
            Ok((token, _)) => match self.dm_for_catch_up(&token).await {
                Ok(channel) => {
                    let body = json!({"channel": channel, "oldest": oldest, "limit": PAGE});
                    self.api
                        .history(&token, &body)
                        .await
                        .map(|page| (channel, page))
                }
                Err(error) => Err(error),
            },
            Err(error) => Err(error),
        };
        let (channel, page) = match fetched {
            Ok(fetched) => fetched,
            Err(error) => {
                self.dropped("catch-up history", &error);
                return;
            }
        };
        let messages = page.get("messages").and_then(Value::as_array);
        // History is newest first: handle the oldest missed message first.
        for message in messages.into_iter().flatten().rev() {
            if self.stopped.get() {
                return;
            }
            let Some(mut event) = message.as_object().cloned() else {
                continue;
            };
            let ts = event.get("ts").and_then(Value::as_str).unwrap_or_default();
            let fresh = slack_ms(ts).is_some_and(|ms| now - ms <= FRESH_MS);
            let thread = event
                .get("thread_ts")
                .and_then(Value::as_str)
                .filter(|thread| *thread != ts)
                .unwrap_or(ts)
                .to_string();
            event.insert("type".to_string(), json!("message"));
            event.insert("channel".to_string(), json!(channel));
            event.insert("channel_type".to_string(), json!("im"));
            let envelope = json!({"type": "events_api", "payload": {"event": event}});
            let accepted = self.accept(&envelope);
            if fresh {
                self.follow(accepted).await;
            } else if let Accepted::Inbox { channel, ts } = accepted {
                let done = self
                    .storage
                    .set_slack_inbox_state(&channel, &ts, SlackInboxState::Done);
                if let Err(error) = done {
                    self.fatal(&error);
                    return;
                }
                self.enqueue(Request::Unreact {
                    channel: channel.clone(),
                    ts,
                    name: "eyes",
                });
                self.reply_plain(&channel, &thread, LATE, None);
            }
        }
    }
}
