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
        // The review runs even when Slack refuses the message that would carry it.
        let anchor = self.anchor_in_dm(&text).await?;
        let return_url = shortcut.response.filter(|_| {
            anchor
                .as_ref()
                .is_none_or(|(dm, _)| *dm != shortcut.channel)
                && (self.now)() < shortcut.received_at + 30 * 60_000
        });
        let answer = return_url.clone();
        if anchor.is_some()
            && let Some(url) = &return_url
        {
            let _ = self.api.respond(url, &json!({"response_type":"ephemeral","text":"Demande reçue. Le suivi est dans ton DM Fleet."})).await;
        }
        let created_at = iso_string((self.now)());
        let origin = match &anchor {
            Some((dm, ts)) => ReviewOrigin {
                channel: dm.clone(),
                root_ts: ts.clone(),
                request_ts: ts.clone(),
                created_at,
                again: false,
                retry: None,
            },
            None => ReviewOrigin::local(created_at),
        };
        let started = (self.actions.review)(json!({"repo":repo,"number":number}), origin).await;
        let followed = started.as_ref().is_ok_and(|s| !s.thread.is_empty());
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
        if let Some((channel, thread_ts)) = anchor {
            self.enqueue(Request::Reply {
                channel,
                thread_ts,
                parts: vec![message],
                style: ReplyStyle::Plain,
                ack: None,
                private: false,
            });
            return Ok(());
        }
        (self.log)(&format!("slack: shortcut without owner dm: {message}"));
        if let Some(url) = answer {
            let text = if followed {
                "Review lancée. Ton DM Fleet ne répond pas : suis-la dans Fleet ou sur la PR."
                    .to_string()
            } else {
                message
            };
            let _ = self
                .api
                .respond(&url, &json!({"response_type":"ephemeral","text":text}))
                .await;
        }
        Ok(())
    }

    /// Posts the message a review hangs on in the owner's DM; `None` when Slack refuses it.
    async fn anchor_in_dm(&self, text: &str) -> Result<Option<(String, String)>, StorageError> {
        let Some(dm) = self.dm_channel().await? else {
            return Ok(None);
        };
        let body = json!({"channel":dm,"text":text,"unfurl_links":false,"unfurl_media":false});
        let build = || {
            Ok(Some(Built {
                method: "chat.postMessage",
                body: body.clone(),
                rev: 0,
                closed: false,
            }))
        };
        Ok(match self.deliver(&build).await? {
            Delivery::Sent { response, .. } => {
                response["ts"].as_str().map(|ts| (dm, ts.to_string()))
            }
            Delivery::Failed(error) => {
                self.dropped("shortcut", &error);
                None
            }
            Delivery::Skipped => None,
        })
    }
}
