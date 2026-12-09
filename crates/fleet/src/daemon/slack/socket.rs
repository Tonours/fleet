use super::api::{SlackError, TokenKind};
use super::{Slack, SlackReason, SlackStatus};
use futures_util::{FutureExt, SinkExt, StreamExt};
use serde_json::{Value, json};
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message;

const FIRST_BACKOFF_S: u64 = 1;
const MAX_BACKOFF_S: u64 = 60;
const CLOSE_MS: u64 = 2_000;
const CONNECT_S: u64 = 30;
const IDLE_S: u64 = 30;
const MAX_FIELD: usize = 32;

pub(super) fn clean(text: Option<&str>) -> String {
    let kept: String = text
        .unwrap_or("")
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.')
        .take(MAX_FIELD)
        .collect();
    if kept.is_empty() {
        "-".to_string()
    } else {
        kept
    }
}

impl Slack {
    pub fn status(&self) -> String {
        self.status.get().to_string()
    }

    pub fn bot_user(&self) -> Option<String> {
        self.bot_user.borrow().clone()
    }

    pub(super) fn set_status(&self, status: SlackStatus) {
        if self.status.get() == status {
            return;
        }
        match status {
            SlackStatus::Connected => {
                self.forget("disconnect");
                (self.log)("slack: connected");
            }
            SlackStatus::Disconnected(reason) => {
                self.once(
                    "disconnect",
                    &format!("slack: disconnected: {}", reason.as_str()),
                );
            }
            SlackStatus::Off | SlackStatus::Connecting => {}
        }
        self.status.set(status);
    }

    pub(super) fn auth_failed(&self) {
        self.set_status(SlackStatus::Disconnected(SlackReason::Auth));
        self.reauth.notify_one();
    }

    pub(super) async fn resolve_bot_user(&self, token: &str) -> Result<String, SlackError> {
        if let Some(id) = self.bot_user() {
            return Ok(id);
        }
        let who = self.api.auth_test(token).await?;
        let id = who
            .get("user_id")
            .and_then(Value::as_str)
            .ok_or_else(|| SlackError::Other("no_bot_user".to_string()))?
            .to_string();
        *self.bot_user.borrow_mut() = Some(id.clone());
        Ok(id)
    }

    async fn session(self: &Rc<Self>, backoff: &Cell<u64>) -> SlackReason {
        let Some(bot) = self.bot_token().await else {
            return SlackReason::NoToken;
        };
        let Some(app) = self
            .keychain_token(TokenKind::App, &self.config.app_keychain)
            .await
        else {
            return SlackReason::NoToken;
        };
        let fail = |error: SlackError| match error {
            SlackError::Auth(_) => SlackReason::Auth,
            SlackError::RateLimited {
                retry_after: Some(seconds),
            } => {
                backoff.set(backoff.get().max(seconds));
                SlackReason::Network
            }
            _ => SlackReason::Network,
        };
        if let Err(error) = self.resolve_bot_user(&bot).await {
            return fail(error);
        }
        let opened = match self.api.connections_open(&app).await {
            Ok(value) => value,
            Err(error) => return fail(error),
        };
        let Some(url) = opened.get("url").and_then(Value::as_str) else {
            return SlackReason::Network;
        };
        let Ok(Ok((mut socket, _))) =
            tokio::time::timeout(Duration::from_secs(CONNECT_S), connect_async(url)).await
        else {
            return SlackReason::Network;
        };
        self.reauth.notified().now_or_never();
        let mut pinged = false;
        let reason = loop {
            let frame = tokio::select! {
                () = self.stop_wake.notified() => break SlackReason::Network,
                () = self.reauth.notified() => break SlackReason::Auth,
                frame = tokio::time::timeout(Duration::from_secs(IDLE_S), socket.next()) => frame,
            };
            let Ok(frame) = frame else {
                if pinged || socket.send(Message::Ping(Vec::new().into())).await.is_err() {
                    break SlackReason::Network;
                }
                pinged = true;
                continue;
            };
            pinged = false;
            let text = match frame {
                Some(Ok(Message::Text(text))) => text,
                Some(Ok(Message::Ping(_))) => {
                    if socket.flush().await.is_err() {
                        break SlackReason::Network;
                    }
                    continue;
                }
                Some(Ok(Message::Close(_)) | Err(_)) | None => break SlackReason::Network,
                Some(Ok(_)) => continue,
            };
            let Ok(envelope) = serde_json::from_str::<Value>(text.as_str()) else {
                continue;
            };
            if let Some(id) = envelope.get("envelope_id").and_then(Value::as_str) {
                if self.stopped.get() {
                    break SlackReason::Network;
                }
                let accepted = self.accept(&envelope);
                let this = Rc::clone(self);
                self.incoming
                    .borrow_mut()
                    .retain(|task| !task.is_finished());
                self.incoming
                    .borrow_mut()
                    .push(tokio::task::spawn_local(async move {
                        this.follow(accepted).await
                    }));
                let ack = json!({ "envelope_id": id }).to_string();
                if socket.send(Message::text(ack)).await.is_err() {
                    break SlackReason::Network;
                }
            }
            match envelope.get("type").and_then(Value::as_str) {
                Some("hello") => {
                    backoff.set(FIRST_BACKOFF_S);
                    self.set_status(SlackStatus::Connected);
                    let this = Rc::clone(self);
                    let mark = self.catch_up_mark();
                    self.incoming
                        .borrow_mut()
                        .push(tokio::task::spawn_local(async move {
                            this.catch_up_from(mark).await
                        }));
                }
                Some("disconnect") => break SlackReason::SlackAsked,
                _ => {}
            }
        };
        let _ = tokio::time::timeout(Duration::from_millis(CLOSE_MS), socket.close(None)).await;
        reason
    }

    pub(super) async fn run_reader(self: &Rc<Self>) {
        let backoff = Cell::new(FIRST_BACKOFF_S);
        loop {
            if self.stopped.get() {
                return;
            }
            self.set_status(SlackStatus::Connecting);
            let reason = self.session(&backoff).await;
            if self.stopped.get() {
                return;
            }
            if reason == SlackReason::Auth {
                self.drop_token();
            }
            self.set_status(SlackStatus::Disconnected(reason));
            let wait = backoff.get();
            tokio::select! {
                () = (self.sleep)(Duration::from_secs(wait)) => {}
                () = self.stop_wake.notified() => return,
            }
            backoff.set((wait * 2).min(MAX_BACKOFF_S));
        }
    }
}
