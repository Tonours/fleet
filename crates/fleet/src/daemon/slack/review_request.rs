//! A confirmed first request is never scheduled on the retrying writer.
//! Resolve an audience without opening a DM. Only a reserved send may open one.
use super::{Slack, api::SlackError};
use crate::config::schema::is_slack_conversation;
use crate::json::sha256_hex;
use crate::storage::db::review_requests::{Audience, ReviewRequest};
use serde_json::{Value, json};
use std::collections::BTreeMap;

const READ_MS: u64 = 8000;
const POST_MS: u64 = 15000;
const EVENT: &str = "fleet_review_request";

pub(crate) struct Route<'a> {
    slack: &'a Slack,
    token: String,
    pub target: Audience,
}

pub(crate) enum Post {
    Delivered(String),
    Refused,
    Unknown,
}

pub(crate) fn timestamp(s: &str) -> bool {
    s.split_once('.').is_some_and(|(secs, frac)| {
        (1..=12).contains(&secs.len())
            && frac.len() == 6
            && secs.bytes().chain(frac.bytes()).all(|b| b.is_ascii_digit())
            && secs.parse::<i64>().is_ok_and(|n| n > 0)
    })
}

fn field<'a>(v: &'a Value, k: &str) -> Option<&'a str> {
    v[k].as_str()
        .filter(|s| !s.trim().is_empty() && s.len() <= 256)
}

impl Slack {
    pub(crate) fn follows_reviews(&self) -> bool {
        self.config.review_followup && !self.stopped.get()
    }
    pub(crate) fn review_routes(&self) -> BTreeMap<String, String> {
        if self.stopped.get() {
            return BTreeMap::new();
        }
        let mut counts = BTreeMap::new();
        for id in self.config.users.values() {
            *counts.entry(id).or_insert(0usize) += 1;
        }
        let mut routes = BTreeMap::new();
        if let Some(channel) = &self.config.review_request_channel {
            routes.insert("channel".to_owned(), channel.clone());
        }
        for (login, id) in &self.config.users {
            if id != &self.config.owner && counts[id] == 1 {
                routes.insert(format!("dm:{login}"), id.clone());
            }
        }
        routes
    }

    // Match the writer's recovery on the next explicit action. Never retry
    // this call or clear an identity that another call already refreshed.
    fn review_error(&self, token: &str, error: &SlackError) {
        if let SlackError::Auth(code) = error
            && !super::writer::scope_missing(code)
            && self.token.borrow().as_deref() == Some(token)
        {
            self.drop_token();
            self.auth_failed();
        }
    }

    async fn review_identity(&self, token: &str) -> Option<Value> {
        let auth = self
            .api
            .json_with_limit(token, "auth.test", &json!({}), READ_MS)
            .await
            .inspect_err(|err| self.review_error(token, err))
            .ok()?;
        for key in ["team_id", "bot_id", "user_id", "team"] {
            field(&auth, key)?;
        }
        Some(auth)
    }

    pub(crate) async fn review_route(&self, key: &str) -> Option<Route<'_>> {
        let id = self.review_routes().remove(key)?;
        let token = self.bot_token().await?;
        let auth = self.review_identity(&token).await?;
        let team = field(&auth, "team_id")?;
        let dm = key.starts_with("dm:");
        let (name, private, shared) = if dm {
            let reply = self
                .api
                .form_with_limit(&token, "users.info", &json!({"user":id}), READ_MS)
                .await
                .inspect_err(|err| self.review_error(&token, err))
                .ok()?;
            let u = &reply["user"];
            if u["id"] != id
                || u["team_id"] != team
                || u["deleted"] != false
                || u["is_bot"] != false
                || u["is_stranger"] == true
                || u["is_app_user"] == true
                || auth["user_id"] == id
            {
                return None;
            }
            (
                field(u, "real_name")
                    .or_else(|| field(u, "name"))?
                    .to_owned(),
                true,
                false,
            )
        } else {
            let reply = self
                .api
                .form_with_limit(
                    &token,
                    "conversations.info",
                    &json!({"channel":id}),
                    READ_MS,
                )
                .await
                .inspect_err(|err| self.review_error(&token, err))
                .ok()?;
            let c = &reply["channel"];
            if c["id"] != id
                || c["is_archived"] != false
                || c["is_member"] != true
                || c["is_im"] == true
                || c["is_mpim"] == true
                || (c["is_channel"] != true && c["is_group"] != true)
            {
                return None;
            }
            (
                field(c, "name")?.to_owned(),
                c["is_private"].as_bool()?,
                c["is_shared"].as_bool()?
                    || c["is_ext_shared"] == true
                    || c["is_org_shared"] == true,
            )
        };
        Some(Route {
            slack: self,
            token,
            target: Audience {
                key: key.into(),
                kind: if dm { "dm" } else { "channel" }.into(),
                id,
                name,
                private,
                shared,
                team: team.into(),
                workspace: field(&auth, "team")?.into(),
                bot: field(&auth, "bot_id")?.into(),
                sender: field(&auth, "user_id")?.into(),
            },
        })
    }

    // Read only the original route. A missing, incomplete or ambiguous result
    // provides no evidence that the first post failed.
    pub(crate) async fn find_review(
        &self,
        r: &ReviewRequest,
        exact: Option<&str>,
    ) -> Option<String> {
        self.find_message(r, exact, None).await
    }
    pub(crate) async fn find_message(
        &self,
        r: &ReviewRequest,
        exact: Option<&str>,
        follow: Option<&str>,
    ) -> Option<String> {
        let target = &r.proposal.audience;
        let channel = r.channel.as_deref()?;
        let token = self.bot_token().await?;
        let auth = self.review_identity(&token).await?;
        if auth["team_id"] != target.team
            || auth["bot_id"] != target.bot
            || auth["user_id"] != target.sender
        {
            return None;
        }
        let start = r.dispatched? / 1000;
        let mut params = json!({"channel":channel, "include_all_metadata":true,"inclusive":true,
            "oldest":(start-60).to_string(),"latest":(start+75).to_string(),"limit":100});
        if let Some(ts) = exact {
            params["oldest"] = json!(ts);
            params["latest"] = json!(ts);
            params["limit"] = json!(1);
        }
        let mut found = None;
        let marker = sha256_hex(follow.unwrap_or(&r.operation));
        let method = if follow.is_some() {
            params = json!({"channel":channel,"ts":r.ts.as_deref()?,"include_all_metadata":true,"limit":100});
            "conversations.replies"
        } else {
            "conversations.history"
        };
        for _ in 0..3 {
            let response = self
                .api
                .form_with_limit(&token, method, &params, READ_MS)
                .await
                .inspect_err(|err| self.review_error(&token, err))
                .ok()?;
            for msg in response["messages"].as_array()? {
                let meta = &msg["metadata"];
                if (follow.is_none() || msg["thread_ts"] == r.ts.as_deref()?)
                    && msg["bot_id"] == target.bot
                    && msg["user"] == target.sender
                    && (msg["channel"].is_null() || msg["channel"] == channel)
                    && meta["event_type"] == EVENT
                    && meta["event_payload"]["request"] == marker
                {
                    let ts = field(msg, "ts")?;
                    if !timestamp(ts) || exact.is_some_and(|t| t != ts) || found.is_some() {
                        return None;
                    }
                    found = Some(ts.to_owned());
                }
            }
            // A channel and exact timestamp identify a single message.
            // Still require its sender and metadata before accepting it.
            if exact.is_some() {
                return found;
            }
            let cursor = response["response_metadata"]["next_cursor"]
                .as_str()
                .unwrap_or("");
            if cursor.is_empty() {
                return if response["has_more"] == true {
                    None
                } else {
                    found
                };
            }
            params["cursor"] = json!(cursor);
        }
        None
    }
}

impl Route<'_> {
    pub(crate) fn available(&self) -> bool {
        !self.slack.stopped.get()
    }

    /// The first confirmation opened a DM. A reminder must only inspect it.
    pub(crate) async fn matches_conversation(&self, channel: &str) -> bool {
        if self.target.kind == "channel" {
            return self.target.id == channel;
        }
        if !self.available() || !channel.starts_with('D') || !is_slack_conversation(channel) {
            return false;
        }
        let result = self
            .slack
            .api
            .form_with_limit(
                &self.token,
                "conversations.info",
                &json!({"channel":channel}),
                READ_MS,
            )
            .await
            .inspect_err(|err| self.slack.review_error(&self.token, err));
        result.is_ok_and(|reply| {
            let c = &reply["channel"];
            c["id"] == channel
                && c["is_im"] == true
                && c["user"] == self.target.id
                && c["is_archived"] != true
        })
    }

    pub(crate) async fn open(&self) -> Option<String> {
        if !self.available() {
            return None;
        }
        if self.target.kind == "channel" {
            return Some(self.target.id.clone());
        }
        let reply = self
            .slack
            .api
            .json_with_limit(
                &self.token,
                "conversations.open",
                &json!({"users":self.target.id,"return_im":true}),
                READ_MS,
            )
            .await
            .inspect_err(|err| self.slack.review_error(&self.token, err))
            .ok()?;
        let c = &reply["channel"];
        let id = field(c, "id")?;
        (id.starts_with('D')
            && is_slack_conversation(id)
            && c["is_im"] == true
            && c["user"] == self.target.id)
            .then(|| id.into())
    }

    pub(crate) async fn post(&self, channel: &str, text: &str, key: &str) -> Post {
        self.send_review(channel, text, key, None).await
    }
    pub(crate) async fn send_review(
        &self,
        channel: &str,
        text: &str,
        key: &str,
        parent: Option<&str>,
    ) -> Post {
        let mut body = json!({"channel":channel,"text":text,"mrkdwn":false,"link_names":false,
          "unfurl_links":false,"unfurl_media":false,
          "metadata":{"event_type":EVENT,"event_payload":{"request":sha256_hex(key)}}});
        if let Some(parent) = parent {
            body["thread_ts"] = json!(parent);
            body["reply_broadcast"] = json!(false);
        }
        match self
            .slack
            .api
            .json_with_limit(&self.token, "chat.postMessage", &body, POST_MS)
            .await
            .inspect_err(|err| self.slack.review_error(&self.token, err))
        {
            Ok(v) if v["channel"] == channel && v["ts"].as_str().is_some_and(timestamp) => {
                Post::Delivered(v["ts"].as_str().unwrap().into())
            }
            Err(SlackError::Auth(_)) => Post::Refused,
            Err(SlackError::Gone(code) | SlackError::Other(code))
                if matches!(
                    code.as_str(),
                    "channel_not_found"
                        | "not_in_channel"
                        | "is_archived"
                        | "msg_too_long"
                        | "restricted_action"
                        | "access_denied"
                ) =>
            {
                Post::Refused
            }
            _ => Post::Unknown,
        }
    }
}
