//! The link of a `@fleet ticket` discussion's ticket, posted once in the thread of the
//! mention. The text holds only Linear's identifier and URL.
use super::api::SlackError;
use super::writer::{Recorded, ambiguous, notice_item};
use super::{Request, Slack, TicketResult};
use crate::storage::db::{SlackKind, StorageError};
use crate::time::iso_string;
use regex::Regex;
use serde_json::json;
use std::sync::LazyLock;

static KEY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Z][A-Z0-9]{0,9}-[0-9]{1,9}$").expect("valid pattern"));

/// A ticket reply not settled after this long is dropped.
const TICKET_TTL_MS: i64 = 24 * 60 * 60 * 1000;

/// The public reply for `key`: `None` unless Linear's identifier is `key` and its URL is
/// a plain Linear issue URL of `key`. The link drops the URL's title slug, so nothing but
/// the workspace and the key reaches the thread.
pub fn ticket_reply(key: &str, identifier: &str, url: &str) -> Option<String> {
    if identifier != key || !KEY.is_match(key) {
        return None;
    }
    let link = Regex::new(&format!(
        r"^https://linear\.app/([A-Za-z0-9_-]+)/issue/{}(/[A-Za-z0-9_-]*)?$",
        regex::escape(key)
    ))
    .expect("valid pattern");
    let workspace = link.captures(url)?.get(1)?.as_str().to_string();
    Some(format!(
        "Ticket Linear : <https://linear.app/{workspace}/issue/{key}|{key}>"
    ))
}

static REPLY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^Ticket Linear : <https://linear\.app/[A-Za-z0-9_-]+/issue/([A-Z][A-Z0-9]{0,9}-[0-9]{1,9})\|([A-Z][A-Z0-9]{0,9}-[0-9]{1,9})>$",
    )
    .expect("valid pattern")
});

/// The key of a text that is exactly one of Fleet's ticket replies.
pub fn ticket_reply_key(text: &str) -> Option<String> {
    let found = REPLY.captures(text)?;
    (found[1] == found[2]).then(|| found[1].to_string())
}

fn item(root: &str, thread: &str) -> String {
    notice_item(Some(root), &format!("ticket:{thread}"))
}

impl Slack {
    fn now_iso(&self) -> String {
        iso_string((self.now)())
    }

    /// Settles the ticket replies pending for over a day, with no Slack call.
    pub(super) fn expire_tickets(&self) -> Result<(), StorageError> {
        let before = iso_string((self.now)() - TICKET_TTL_MS);
        let expired = self
            .storage
            .expire_slack_tickets(&before, &self.now_iso())?;
        if expired > 0 {
            (self.log)(&format!(
                "slack: {expired} ticket reply(ies) dropped after a day"
            ));
        }
        Ok(())
    }

    /// For a ticket reply `item`, whether it may still leave: its row is pending and the
    /// sweep would not expire it ([`crate::storage::db::SlackTicket::open_since`]), as the sweep may settle it
    /// while the writer waits. `None` for any
    /// other item.
    pub(super) fn ticket_may_leave(&self, item: &str) -> Option<bool> {
        let (_, thread) = item.split_once("/ticket:")?;
        let open_since = iso_string((self.now)() - TICKET_TTL_MS);
        Some(
            self.storage
                .slack_ticket(thread)
                .ok()
                .flatten()
                .is_some_and(|row| row.state == "pending" && row.open_since(&open_since)),
        )
    }

    /// Reads a pending ticket discussion's result; a link to post goes to the writer.
    pub(super) async fn stage_ticket(&self, thread: &str) -> Result<(), StorageError> {
        if !self
            .storage
            .slack_ticket(thread)?
            .is_some_and(|row| row.state == "pending")
        {
            return Ok(());
        }
        match (self.actions.ticket_result)(thread.to_string()).await {
            TicketResult::Waiting => {}
            TicketResult::None => {
                self.storage
                    .settle_slack_ticket(thread, "unavailable", &self.now_iso())?;
            }
            TicketResult::Post {
                key,
                identifier,
                url,
            } => self.enqueue(Request::TicketPost {
                thread: thread.to_string(),
                key,
                identifier,
                url,
            }),
        }
        Ok(())
    }

    /// Posts the link once: a row whose first send began and left no send line was sent
    /// (or verifiably dropped) before a restart, and is not sent again.
    pub(super) async fn post_ticket(
        &self,
        thread: &str,
        key: &str,
        identifier: &str,
        url: &str,
    ) -> Result<(), StorageError> {
        let Some(row) = self.storage.slack_ticket(thread)? else {
            return Ok(());
        };
        if row.state != "pending" {
            return Ok(());
        }
        let Some(text) = ticket_reply(key, identifier, url) else {
            (self.log)(&format!(
                "slack: ticket {key} of thread {thread} not posted, Linear's link does not match"
            ));
            self.storage
                .settle_slack_ticket(thread, "unavailable", &self.now_iso())?;
            return Ok(());
        };
        let item = item(&row.root_ts, thread);
        let held = self
            .storage
            .slack_sending(SlackKind::Notice, &item, "")?
            .is_some();
        if row.attempted_at.is_some() && !held {
            self.storage
                .settle_slack_ticket(thread, "done", &self.now_iso())?;
            return Ok(());
        }
        self.storage.attempt_slack_ticket(thread, &self.now_iso())?;
        let body = json!({
            "thread_ts": row.root_ts,
            "text": text,
            "unfurl_links": false,
            "unfurl_media": false,
        });
        let sent = self.deliver_recorded(&item, &row.channel, body).await?;
        let settle = match &sent {
            Recorded::Sent | Recorded::Adopted => Some("done"),
            Recorded::Failed(error) if ambiguous(error) => None,
            // A rate limit (a stop cut its wait) or a missing token sent nothing: retry.
            Recorded::Failed(SlackError::Auth(_) | SlackError::RateLimited { .. })
            | Recorded::Pending => None,
            Recorded::Failed(_) => Some("unavailable"),
        };
        match settle {
            Some(state) => {
                self.storage
                    .settle_slack_ticket(thread, state, &self.now_iso())?;
            }
            // Nothing in flight: the send verifiably did not happen, so it may run again.
            None if self
                .storage
                .slack_sending(SlackKind::Notice, &item, "")?
                .is_none() =>
            {
                self.storage.clear_slack_ticket_attempt(thread)?;
            }
            None => {}
        }
        Ok(())
    }
}
