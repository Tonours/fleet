use super::api::ResponseUrl;
use super::intent::pr_links;
use super::writer::{Built, Delivery};
use super::{ReplyStyle, Request, ReviewOrigin, Slack};
use crate::config::schema::is_slack_conversation;
use crate::storage::db::StorageError;
use crate::time::iso_string;
use serde_json::{Value, json};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewShortcut {
    target: Option<(String, i64)>,
    channel: String,
    ts: String,
    use_id: String,
    link: String,
    response: Option<ResponseUrl>,
    received_at: i64,
}

pub(super) struct SourceReturn {
    pub channel: String,
    pub ts: String,
    pub response: ResponseUrl,
    pub expires_at: i64,
}

pub(super) fn one_pr(text: &str) -> Option<(String, i64)> {
    let mut links = pr_links(text);
    for (repo, _) in &mut links {
        *repo = repo.to_ascii_lowercase();
    }
    links.sort();
    links.dedup();
    (links.len() == 1).then(|| links.remove(0))
}

impl ReviewShortcut {
    pub(super) fn parse(value: &Value, now: i64) -> Option<Self> {
        let team = value.pointer("/team/id")?.as_str()?;
        let channel = value.pointer("/channel/id")?.as_str()?;
        let ts = value["message_ts"].as_str()?;
        let (seconds, fraction) = ts.split_once('.')?;
        if !is_slack_conversation(channel)
            || seconds.is_empty()
            || seconds.len() > 16
            || fraction.is_empty()
            || fraction.len() > 6
            || !seconds
                .bytes()
                .chain(fraction.bytes())
                .all(|b| b.is_ascii_digit())
        {
            return None;
        }
        let text = value
            .pointer("/message/text")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let response = value["response_url"]
            .as_str()
            .and_then(|url| ResponseUrl::parse(url, team));
        let domain = value
            .pointer("/team/domain")
            .and_then(Value::as_str)
            .filter(|domain| {
                !domain.is_empty()
                    && domain.len() <= 63
                    && domain
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-')
            });
        let link = domain
            .map(|domain| {
                format!(
                    "https://{domain}.slack.com/archives/{channel}/p{}",
                    ts.replace('.', "")
                )
            })
            .unwrap_or_else(|| "Message Slack d'origine".into());
        Some(Self {
            target: (text.len() <= 96 * 1024).then(|| one_pr(text)).flatten(),
            channel: channel.into(),
            ts: ts.into(),
            use_id: ["action_ts", "trigger_id"]
                .iter()
                .filter_map(|key| value[*key].as_str())
                .find(|id| !id.is_empty() && id.len() <= 128)?
                .into(),
            link,
            response,
            received_at: now,
        })
    }
}

impl Slack {
    pub(super) fn expire_source_returns(&self) {
        let now = (self.now)();
        self.source_returns.borrow_mut().retain(|_, entries| {
            entries.retain(|entry| entry.expires_at > now);
            !entries.is_empty()
        });
    }

    pub(super) async fn follow_shortcut(
        &self,
        shortcut: ReviewShortcut,
    ) -> Result<(), StorageError> {
        let Some((repo, number)) = shortcut.target else {
            if let Some(url) = &shortcut.response {
                let _ = self.api.respond(url, &json!({"response_type":"ephemeral","text":"Choisis un message contenant exactement une PR GitHub."})).await;
            }
            return Ok(());
        };
        let Some(dm) = self.dm_channel().await? else {
            return Ok(());
        };
        // Slack may deliver one use of the shortcut twice, and each delivery would start a review.
        if !self.storage.claim_reaction_trigger(
            &shortcut.channel,
            &shortcut.ts,
            &format!("shortcut-{}", shortcut.use_id),
        )? {
            return Ok(());
        }
        let text = format!(
            "Review de https://github.com/{repo}/pull/{number}\n{}",
            shortcut.link
        );
        let body = json!({"channel":dm,"text":text,"unfurl_links":false,"unfurl_media":false});
        let build = || {
            Ok(Some(Built {
                method: "chat.postMessage",
                body: body.clone(),
                rev: 0,
                closed: false,
            }))
        };
        let response = match self.deliver(&build).await? {
            Delivery::Sent { response, .. } => response,
            _ => return Ok(()),
        };
        let Some(anchor) = response["ts"].as_str() else {
            return Ok(());
        };
        let return_url = shortcut.response.filter(|_| {
            shortcut.channel != dm && (self.now)() < shortcut.received_at + 30 * 60_000
        });
        if let Some(url) = &return_url {
            let _ = self.api.respond(url, &json!({"response_type":"ephemeral","text":"Demande reçue. Le suivi est dans ton DM Fleet."})).await;
        }
        let started = (self.actions.review)(
            json!({"repo":repo,"number":number}),
            ReviewOrigin {
                channel: dm.clone(),
                root_ts: anchor.into(),
                request_ts: anchor.into(),
                created_at: iso_string((self.now)()),
                again: false,
                retry: None,
            },
        )
        .await;
        let message = match started {
            Ok(started) => {
                if !started.thread.is_empty() {
                    self.storage.attach_slack_review_source(
                        &started.thread,
                        &shortcut.channel,
                        &shortcut.ts,
                    )?;
                    self.expire_source_returns();
                    let mut returns = self.source_returns.borrow_mut();
                    if returns.values().map(Vec::len).sum::<usize>() < 64
                        && let Some(response) = return_url
                    {
                        let entries = returns.entry(started.thread.clone()).or_default();
                        entries.retain(|entry| {
                            entry.channel != shortcut.channel || entry.ts != shortcut.ts
                        });
                        entries.push(SourceReturn {
                            channel: shortcut.channel,
                            ts: shortcut.ts,
                            response,
                            expires_at: shortcut.received_at + 30 * 60_000,
                        });
                    }
                    self.enqueue(Request::Review {
                        thread: started.thread,
                    });
                }
                started.label
            }
            Err(reason) => format!("Review non démarrée : {reason}"),
        };
        self.enqueue(Request::Reply {
            channel: dm,
            thread_ts: anchor.into(),
            parts: vec![message],
            style: ReplyStyle::Plain,
            ack: None,
            private: false,
        });
        Ok(())
    }
}
