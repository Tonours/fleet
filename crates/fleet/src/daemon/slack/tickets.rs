//! The link of a `@fleet ticket` discussion's ticket, posted once in the thread of the
//! mention. The text holds only Linear's identifier and URL.
use super::api::SlackError;
use super::chief::{owner_only, read_thread};
use super::writer::{Recorded, ambiguous, notice_item};
use super::{
    FixCreateOutcome, FixLookup, OwnerOnlyFn, Request, Slack, TakeFix, TicketDraft, TicketResult,
};
use crate::daemon::linear::{FIX_LATE, fix_deadline};
use crate::storage::db::{SlackKind, SlackTicket, StorageError, TicketFix};
use crate::time::iso_string;
use regex::Regex;
use serde_json::json;
use std::rc::Rc;
use std::sync::LazyLock;

static KEY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Z][A-Z0-9]{0,9}-[0-9]{1,9}$").expect("valid pattern"));

/// A ticket reply not settled after this long is dropped.
const TICKET_TTL_MS: i64 = 24 * 60 * 60 * 1000;

/// A create Linear may still commit is declared absent only on a miss this long after the
/// first.
const FIX_MISS_GAP_MS: i64 = 10 * 60 * 1000;

const FIX_NO_DRAFT: &str = "Not started: the discussion gave no ticket.";
const FIX_REFUSED: &str = "Not started: Linear refused to create the ticket.";
const FIX_ABSENT: &str = "Not started: Linear did not create the ticket; send @fleet fix again.";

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
        let Some(row) = self
            .storage
            .slack_ticket(thread)?
            .filter(|row| row.state == "pending")
        else {
            return Ok(());
        };
        if let Some(fix) = &row.fix {
            return self.stage_fix(&row, fix).await;
        }
        // A start waits for this read, which may report a ticket after the row expires.
        let Some(_reading) = self.hold_ticket(&row.channel, &row.root_ts) else {
            return Ok(());
        };
        match (self.actions.ticket_result)(thread.to_string()).await {
            TicketResult::Waiting => {}
            TicketResult::Retry { key } => self.storage.hold_slack_ticket_key(thread, &key)?,
            TicketResult::None => {
                self.storage
                    .settle_slack_ticket(thread, "unavailable", &self.now_iso())?;
            }
            TicketResult::Unposted { key } => {
                self.storage.hold_slack_ticket_key(thread, &key)?;
                self.storage
                    .settle_slack_ticket(thread, "unavailable", &self.now_iso())?;
            }
            TicketResult::Post {
                key,
                identifier,
                url,
            } => {
                self.storage.hold_slack_ticket_key(thread, &key)?;
                self.enqueue(Request::TicketPost {
                    thread: thread.to_string(),
                    key,
                    identifier,
                    url,
                });
            }
        }
        Ok(())
    }

    /// One step of a keyless fix's row. Each transition is one guarded write, and what
    /// follows it runs only when that write changed the row, so a step a restart cut
    /// never runs twice.
    async fn stage_fix(&self, row: &SlackTicket, fix: &TicketFix) -> Result<(), StorageError> {
        if fix.reply.is_some() {
            return self.post_fix(row, fix);
        }
        if fix.take_at.is_some() {
            let key = fix.key.as_deref().unwrap_or("the ticket");
            let text = format!(
                "Not sure Fleet took {key}: a restart cut the fix. Check it in Linear, then send @fleet fix in the thread if needed."
            );
            return self.reply_fix(row, &text);
        }
        match fix.create.as_deref() {
            None => self.create_fix(row, fix).await,
            Some("pending") => self.recover_fix(row, fix).await,
            Some("created") => self.take_created(row, fix).await,
            // Found and absent rows store their reply with their state.
            Some(_) => {
                self.storage
                    .settle_slack_ticket(&row.thread, "unavailable", &self.now_iso())?;
                Ok(())
            }
        }
    }

    /// Stores `text` as the fix's reply and sends it.
    fn reply_fix(&self, row: &SlackTicket, text: &str) -> Result<(), StorageError> {
        let changed = self
            .storage
            .fix_replied(&row.thread, text, &self.now_iso())?;
        self.fix_said(row, changed, text)
    }

    /// Stores that the fix's issue does not exist, with the reply `text`, and sends it.
    fn absent_fix(&self, row: &SlackTicket, text: &str) -> Result<(), StorageError> {
        let changed = self
            .storage
            .fix_absent(&row.thread, text, &self.now_iso())?;
        self.fix_said(row, changed, text)
    }

    /// Sends a fix's reply privately, once: only the sweep whose write stored it.
    fn fix_said(&self, row: &SlackTicket, changed: bool, text: &str) -> Result<(), StorageError> {
        if !changed {
            return Ok(());
        }
        self.say(&row.channel, &row.root_ts, text);
        match self.storage.slack_ticket(&row.thread)? {
            Some(row) if row.state == "pending" => match &row.fix {
                Some(fix) => self.post_fix(&row, fix),
                None => Ok(()),
            },
            _ => Ok(()),
        }
    }

    /// The public link of a replied fix, from the values stored with it.
    fn post_fix(&self, row: &SlackTicket, fix: &TicketFix) -> Result<(), StorageError> {
        match (&fix.key, &fix.url) {
            (Some(key), Some(url)) => self.enqueue(Request::TicketPost {
                thread: row.thread.clone(),
                key: key.clone(),
                identifier: key.clone(),
                url: url.clone(),
            }),
            _ => {
                self.storage
                    .settle_slack_ticket(&row.thread, "unavailable", &self.now_iso())?;
            }
        }
        Ok(())
    }

    fn fix_late(&self, fix: &TicketFix) -> bool {
        fix_deadline(&fix.since).is_none_or(|deadline| (self.now)() >= deadline)
    }

    /// Creates the drafted issue under an id stored before Linear is asked.
    async fn create_fix(&self, row: &SlackTicket, fix: &TicketFix) -> Result<(), StorageError> {
        let thread = row.thread.as_str();
        let refuse = |text: &str| self.reply_fix(row, text);
        if self.fix_late(fix) {
            return refuse(FIX_LATE);
        }
        let draft = match (self.actions.fix_ticket.draft)(thread.to_string()).await {
            TicketDraft::Waiting => return Ok(()),
            TicketDraft::None => return refuse(FIX_NO_DRAFT),
            TicketDraft::Draft(draft) => draft,
        };
        let team = match (self.actions.fix_ticket.preflight)(draft.clone(), fix.since.clone()).await
        {
            Err(text) => return refuse(&text),
            Ok(None) => return Ok(()),
            Ok(Some(team)) => team,
        };
        let issue = crate::ids::uuid_v4();
        if !self.storage.begin_fix_create(thread, &issue)? {
            return Ok(());
        }
        match (self.actions.fix_ticket.create)(issue, team, draft, fix.since.clone()).await {
            FixCreateOutcome::Created(created) => {
                if !self.storage.fix_created(thread, &created)? {
                    return Ok(());
                }
                match self.storage.slack_ticket(thread)? {
                    Some(row) if row.state == "pending" => match &row.fix {
                        Some(fix) => self.take_created(&row, fix).await,
                        None => Ok(()),
                    },
                    _ => Ok(()),
                }
            }
            FixCreateOutcome::Refused => self.absent_fix(row, FIX_REFUSED),
            FixCreateOutcome::Stopped(text) => self.absent_fix(row, &text),
            // The next sweeps look the issue up by its id.
            FixCreateOutcome::Unknown => Ok(()),
        }
    }

    /// Settles a create whose answer was lost, by reading the issue under its stored id.
    async fn recover_fix(&self, row: &SlackTicket, fix: &TicketFix) -> Result<(), StorageError> {
        let thread = row.thread.as_str();
        let Some(issue) = fix.issue.clone() else {
            self.storage
                .settle_slack_ticket(thread, "unavailable", &self.now_iso())?;
            return Ok(());
        };
        match (self.actions.fix_ticket.lookup)(issue).await {
            // Without the create's answer the take has nothing to check the issue against.
            FixLookup::Found { key, url } => {
                let text = format!(
                    "Fleet created {key} but lost Linear's answer: read it, then send @fleet fix in the thread."
                );
                let changed = self
                    .storage
                    .fix_found(thread, &key, &url, &text, &self.now_iso())?;
                self.fix_said(row, changed, &text)
            }
            FixLookup::Missing => match &fix.missed_at {
                None => {
                    self.storage.fix_missed(thread, &self.now_iso())?;
                    Ok(())
                }
                Some(first) if *first <= iso_string((self.now)() - FIX_MISS_GAP_MS) => {
                    self.absent_fix(row, FIX_ABSENT)
                }
                Some(_) => Ok(()),
            },
            FixLookup::Unknown => Ok(()),
        }
    }

    /// Takes the issue Fleet created, checked against the create's answer.
    async fn take_created(&self, row: &SlackTicket, fix: &TicketFix) -> Result<(), StorageError> {
        let thread = row.thread.as_str();
        if self.fix_late(fix) {
            return self.reply_fix(row, FIX_LATE);
        }
        if !self.storage.begin_fix_take(thread, &self.now_iso())? {
            return Ok(());
        }
        let field = |value: &Option<String>| value.clone().unwrap_or_default();
        let take = TakeFix {
            issue_id: field(&fix.issue),
            team_id: field(&fix.team),
            title: field(&fix.title),
            description: field(&fix.description),
            since: fix.since.clone(),
            direct: fix.direct,
        };
        let owner_only = self.owner_check(row, fix.direct).await;
        let reply = (self.actions.fix_ticket.take)(take, owner_only).await;
        self.reply_fix(row, &reply)
    }

    /// Re-reads the whole Slack thread right before the grant: a thread someone else
    /// wrote in turns the fix to take only, stored, as does any read error.
    async fn owner_check(&self, row: &SlackTicket, direct: bool) -> OwnerOnlyFn {
        let token = if direct { self.bot_token().await } else { None };
        let (api, storage, log) = (
            self.api.clone(),
            Rc::clone(&self.storage),
            Rc::clone(&self.log),
        );
        let owner = self.config.owner.clone();
        let (channel, root, thread) =
            (row.channel.clone(), row.root_ts.clone(), row.thread.clone());
        Box::new(move || {
            Box::pin(async move {
                let only = match &token {
                    Some(token) => match read_thread(&api, token, &channel, &root, None).await {
                        Ok(read) => owner_only(&read, &owner, &root),
                        Err(error) => {
                            log(&format!(
                                "slack: thread of fix {thread} not read before its grant: {error}"
                            ));
                            false
                        }
                    },
                    None => false,
                };
                if !only {
                    log(&format!(
                        "slack: fix {thread} takes its ticket without the grant"
                    ));
                    if let Err(error) = storage.fix_take_only(&thread) {
                        log(&format!(
                            "slack: fix {thread} not turned to take only: {error}"
                        ));
                    }
                }
                only
            })
        })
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
        // Even a link that expired meanwhile or fails the check below names a ticket the
        // discussion wrote.
        self.storage.hold_slack_ticket_key(thread, key)?;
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
