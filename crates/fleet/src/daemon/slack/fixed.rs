//! Tells a reviewer that the owner's PR fixed their review: a reply under the PR's
//! #tech-pr announcement, else a DM.
use super::Slack;
use super::api::SlackError;
use super::writer::{Built, Delivery};
use crate::storage::db::{FixedNotice, ReviewerSlack, StorageError};
use crate::time::iso_string;
use serde_json::{Value, json};

pub(super) const FIXED_REPLY: &str = "C'est fixé :white_check_mark:";

enum Outcome {
    Sent(&'static str),
    Skipped(String),
    Retry,
}

fn failed(error: &SlackError) -> Outcome {
    match error {
        SlackError::RateLimited { .. } | SlackError::Transient(_) => Outcome::Retry,
        SlackError::Auth(code) if code.starts_with("missing_scope") => {
            Outcome::Skipped("missing_scope".to_string())
        }
        SlackError::Auth(_) => Outcome::Retry,
        SlackError::Gone(code) | SlackError::Other(code) => Outcome::Skipped(code.clone()),
    }
}

impl Slack {
    pub(super) async fn fixed_notice(
        &self,
        repo: &str,
        number: i64,
        reviewer: &str,
        event: &str,
    ) -> Result<(), StorageError> {
        let Some(notice) = self.storage.fixed_notice(repo, number, reviewer, event)? else {
            return Ok(());
        };
        if notice.state != "due" || !self.config.fixed_notice {
            return Ok(());
        }
        let outcome = self.send_fixed(&notice).await?;
        let at = iso_string((self.now)());
        let line = format!(
            "slack: fixed notice for {}#{} to {}",
            notice.repo, notice.number, notice.reviewer
        );
        match outcome {
            Outcome::Sent(route) => {
                self.storage
                    .set_fixed_notice(&notice, "sent", None, Some(route), &at)?;
                (self.log)(&format!("{line}: {route}"));
            }
            Outcome::Skipped(reason) => {
                self.storage
                    .set_fixed_notice(&notice, "skipped", None, Some(&reason), &at)?;
                (self.log)(&format!("{line}: skipped ({reason})"));
            }
            Outcome::Retry => {}
        }
        Ok(())
    }

    async fn send_fixed(&self, notice: &FixedNotice) -> Result<Outcome, StorageError> {
        if let Some(channel) = &self.config.tech_pr_channel
            && let Some(ts) =
                self.storage
                    .tech_pr_message_for(channel, &notice.repo, notice.number)?
        {
            let body = json!({ "channel": channel, "thread_ts": ts, "text": FIXED_REPLY });
            return Ok(match self.call_once("chat.postMessage", body).await? {
                Ok(_) => Outcome::Sent("replied in tech-pr"),
                Err(outcome) => outcome,
            });
        }
        let user = match self.reviewer_user(notice).await? {
            Ok(user) => user,
            Err(outcome) => return Ok(outcome),
        };
        let channel = match self
            .call_once("conversations.open", json!({ "users": user }))
            .await?
        {
            Ok(response) => match response.pointer("/channel/id").and_then(Value::as_str) {
                Some(channel) => channel.to_string(),
                None => return Ok(Outcome::Skipped("no dm channel".to_string())),
            },
            Err(outcome) => return Ok(outcome),
        };
        let name = notice.repo.rsplit('/').next().unwrap_or(&notice.repo);
        let text = format!("C'est fixé sur <{}|{name}#{}>", notice.url, notice.number);
        Ok(
            match self
                .call_once(
                    "chat.postMessage",
                    json!({ "channel": channel, "text": text }),
                )
                .await?
            {
                Ok(_) => Outcome::Sent("dm"),
                Err(outcome) => outcome,
            },
        )
    }

    /// The reviewer's Slack user: the `[slack.users]` override, else the one cached, else
    /// the one Slack finds for their verified email.
    async fn reviewer_user(
        &self,
        notice: &FixedNotice,
    ) -> Result<Result<String, Outcome>, StorageError> {
        let login = notice.reviewer.to_lowercase();
        if let Some(user) = self.config.users.get(&login) {
            return Ok(Ok(user.clone()));
        }
        let cached = self.storage.reviewer_slack(&login)?.unwrap_or_default();
        if let Some(user) = &cached.slack {
            return Ok(Ok(user.clone()));
        }
        let Some(email) = notice.email.clone().or(cached.email.clone()) else {
            let reason = cached.missing.unwrap_or_else(|| "no email".to_string());
            return Ok(Err(Outcome::Skipped(reason)));
        };
        let at = iso_string((self.now)());
        match self
            .call_once("users.lookupByEmail", json!({ "email": email }))
            .await?
        {
            Ok(response) => {
                let Some(user) = response.pointer("/user/id").and_then(Value::as_str) else {
                    return Ok(Err(Outcome::Skipped("no slack user".to_string())));
                };
                let found = ReviewerSlack {
                    email: Some(email),
                    slack: Some(user.to_string()),
                    missing: None,
                };
                self.storage.save_reviewer_slack(&login, &found, &at)?;
                Ok(Ok(user.to_string()))
            }
            Err(Outcome::Skipped(code)) if code == "users_not_found" => {
                let found = ReviewerSlack {
                    email: Some(email),
                    slack: None,
                    missing: Some("no slack user for the email".to_string()),
                };
                self.storage.save_reviewer_slack(&login, &found, &at)?;
                Ok(Err(Outcome::Skipped(code)))
            }
            Err(outcome) => Ok(Err(outcome)),
        }
    }

    async fn call_once(
        &self,
        method: &'static str,
        body: Value,
    ) -> Result<Result<Value, Outcome>, StorageError> {
        let build = || {
            Ok(Some(Built {
                method,
                body: body.clone(),
                rev: 0,
                closed: false,
            }))
        };
        Ok(match self.deliver_with(&build, false).await? {
            Delivery::Sent { response, .. } => Ok(response),
            Delivery::Failed(error) => Err(failed(&error)),
            Delivery::Skipped => Err(Outcome::Retry),
        })
    }
}
