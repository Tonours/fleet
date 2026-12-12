//! Tells a reviewer that the owner's PR fixed their review: a reply under the PR's
//! announcement in `tech_pr_channel`, else a DM. The text is `slack.fixed_notice_text`.
use super::Slack;
use super::api::SlackError;
use super::writer::{Built, Delivery, Recorded, ambiguous, notice_item};
use crate::storage::db::{FixedNotice, ReviewerSlack, SlackKind, StorageError};
use crate::time::iso_string;
use serde_json::{Value, json};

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

fn recorded(route: &'static str, sent: Recorded) -> Outcome {
    match sent {
        Recorded::Sent | Recorded::Adopted => Outcome::Sent(route),
        Recorded::Pending => Outcome::Retry,
        Recorded::Failed(error) if ambiguous(&error) => Outcome::Retry,
        Recorded::Failed(error) => failed(&error),
    }
}

/// `<url|repo#N>`, the short repo name.
fn pr_link(notice: &FixedNotice) -> String {
    let name = notice.repo.rsplit('/').next().unwrap_or(&notice.repo);
    format!("<{}|{name}#{}>", notice.url, notice.number)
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

    /// An earlier attempt of this notice left on either route, whatever the route is now:
    /// it is checked first, so a route change never sends the notice a second time.
    async fn settle_held_fixed(
        &self,
        notice: &FixedNotice,
    ) -> Result<Option<Outcome>, StorageError> {
        let prefix = format!("fixed:{}#{}:{}:", notice.repo, notice.number, notice.event);
        let thread_tag = format!("{prefix}thread");
        let dm_tag = format!("{prefix}{}:dm", notice.reviewer);
        let held = self.storage.slack_sending_keys()?;
        for (kind, item, _) in held {
            let Some((_, tag)) = item.split_once('/') else {
                continue;
            };
            if kind != SlackKind::Notice || (tag != thread_tag && tag != dm_tag) {
                continue;
            }
            let route = if tag == thread_tag {
                "replied in tech-pr"
            } else {
                "dm"
            };
            match self.settle_held_notice(&item).await? {
                Some(Recorded::Pending) => return Ok(Some(Outcome::Retry)),
                Some(settled) => return Ok(Some(recorded(route, settled))),
                None => {}
            }
        }
        Ok(None)
    }

    async fn send_fixed(&self, notice: &FixedNotice) -> Result<Outcome, StorageError> {
        if let Some(outcome) = self.settle_held_fixed(notice).await? {
            return Ok(outcome);
        }
        if self.storage.owns_review(&notice.repo, notice.number)? {
            return Ok(Outcome::Retry);
        }
        // One reply per round, even if its announcement is gone since: the round's other
        // reviewers share it.
        if self
            .storage
            .fixed_replied(&notice.repo, notice.number, &notice.event)?
        {
            return Ok(Outcome::Sent("replied in tech-pr"));
        }
        if let Some(channel) = &self.config.tech_pr_channel
            && let Some((ts, linked)) =
                self.storage
                    .tech_pr_message_for(channel, &notice.repo, notice.number)?
        {
            // A message announcing several PRs gets one reply per PR, its link first.
            let reply = &self.config.fixed_notice_text;
            let text = if linked > 1 {
                let shown = notice.url.trim_start_matches("https://");
                format!("<{}|{shown}> {reply}", notice.url)
            } else {
                reply.clone()
            };
            let body = json!({ "thread_ts": ts, "text": text });
            let tag = format!(
                "fixed:{}#{}:{}:thread",
                notice.repo, notice.number, notice.event
            );
            let item = notice_item(Some(ts.as_str()), &tag);
            let sent = self.deliver_recorded(&item, channel, body).await?;
            match recorded("replied in tech-pr", sent) {
                // A thread Slack refuses (archived, gone, not a member) falls back to the DM.
                Outcome::Skipped(_) => {}
                outcome => return Ok(outcome),
            }
        }
        let user = match self.reviewer_user(notice).await? {
            Ok(user) => user,
            Err(outcome) => return Ok(outcome),
        };
        let channel = match self
            .call_once(notice, "conversations.open", json!({ "users": user }))
            .await?
        {
            Ok(response) => match response.pointer("/channel/id").and_then(Value::as_str) {
                Some(channel) => channel.to_string(),
                None => return Ok(Outcome::Skipped("no dm channel".to_string())),
            },
            Err(outcome) => return Ok(outcome),
        };
        let text = format!("{} {}", pr_link(notice), self.config.fixed_notice_text);
        let tag = format!(
            "fixed:{}#{}:{}:{}:dm",
            notice.repo, notice.number, notice.event, notice.reviewer
        );
        let sent = self
            .deliver_recorded(&notice_item(None, &tag), &channel, json!({ "text": text }))
            .await?;
        Ok(recorded("dm", sent))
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
        let fresh = iso_string((self.now)() - crate::daemon::prs::REVIEWER_MISSING_MS);
        let cached = self
            .storage
            .reviewer_slack(&login, &fresh)?
            .unwrap_or_default();
        if let Some(user) = &cached.slack {
            return Ok(Ok(user.clone()));
        }
        let Some(email) = notice.email.clone().or(cached.email.clone()) else {
            let reason = cached.missing.unwrap_or_else(|| "no email".to_string());
            return Ok(Err(Outcome::Skipped(reason)));
        };
        let at = iso_string((self.now)());
        match self
            .call_once(notice, "users.lookupByEmail", json!({ "email": email }))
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
        notice: &FixedNotice,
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
        Ok(
            match self
                .deliver_guarded(&build, &|| {
                    !self
                        .storage
                        .owns_review(&notice.repo, notice.number)
                        .unwrap_or(true)
                })
                .await?
            {
                Delivery::Sent { response, .. } => Ok(response),
                Delivery::Failed(error) => Err(failed(&error)),
                Delivery::Skipped => Err(Outcome::Retry),
            },
        )
    }
}
