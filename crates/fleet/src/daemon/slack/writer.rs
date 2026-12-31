use super::api::SlackError;
use super::blocks::{
    EventCard, ReadyCard, closed_proposal_message, closed_question_message, digest_message,
    escaped, event_message, gone_message, home_view, plain, progress_message, proposal_message,
    question_message, ready_message, unknown_message,
};
use super::quiet;
use super::redact::redact_payload;
use super::{
    Ack, ReplyStyle, Request, Slack, content_hash, proposal_open, question_open, ready_pr,
};
use crate::config::schema::SLACK_IMMEDIATE_CLASSES;
use crate::daemon::interruptions::topic_root;
use crate::daemon::notification_groups::event_subject;
use crate::storage::db::{
    EventKind, NewSlackPost, ProposalRecord, QuestionFrom, QuestionRecord, QuestionStatus,
    SlackKind, SlackMode, SlackNotificationRoute, SlackPost, SlackSending, StorageError,
    ThreadState,
};
use crate::time::iso_string;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::time::{Duration, Instant};

const EVENT_TYPE: &str = "fleet_item";
const DIGEST_MAX: usize = 40;
const OPEN_QUESTIONS_MAX: i64 = 100;
pub(super) const CHECK_WAIT_MS: i64 = 120_000;
const ROOT_WAIT_MS: i64 = 15 * 60_000;
pub(super) const HISTORY_PAGES_MAX: usize = 10;
const PACE: Duration = Duration::from_secs(1);
const RATE_LIMIT_DEFAULT_S: u64 = 30;
const TRANSIENT_BACKOFF_S: [u64; 3] = [2, 4, 8];

/// In-memory state of the check of one send whose result Fleet never learned.
pub(super) struct Check {
    started_at: String,
    /// Slack time of the last post recorded in the channel before the attempt (`oldest`).
    floor: Option<String>,
    /// Slack time of the last message read, where the next call resumes.
    resume: Option<String>,
    /// Monotonic time the last attempt's call returned.
    since: i64,
}

pub(super) struct Loaded {
    pub message: Value,
    pub open: bool,
    pub closed: bool,
}

impl Loaded {
    fn live(message: Value) -> Self {
        Self {
            message,
            open: true,
            closed: false,
        }
    }

    fn ended(message: Value) -> Self {
        Self {
            message,
            open: false,
            closed: true,
        }
    }
}

pub(super) struct Built {
    pub(super) method: &'static str,
    pub(super) body: Value,
    pub(super) rev: i64,
    pub(super) closed: bool,
}

enum Reconciled {
    Adopted,
    Absent,
    Unknown,
}

/// What a recorded send of [`Slack::deliver_recorded`] came to.
pub(super) enum Recorded {
    Sent,
    /// The message is already in Slack, from this send or an earlier one.
    Adopted,
    /// An earlier attempt of the same send is still unresolved: nothing was sent.
    Pending,
    Failed(SlackError),
}

pub(super) enum Delivery {
    Sent {
        built: Built,
        response: Value,
        sent_at: String,
        retried: bool,
        hash: u64,
    },
    Skipped,
    Failed(SlackError),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Reaction {
    Done,
    Pending,
    Unavailable,
}

pub(super) type Build<'a> = &'a dyn Fn() -> Result<Option<Built>, StorageError>;

/// Item of a notice: `<root ts>/<tag>`, the thread root first (empty outside a thread) so
/// the check of an unresolved send reads that thread's replies.
pub(super) fn notice_item(root: Option<&str>, tag: &str) -> String {
    format!("{}/{tag}", root.unwrap_or_default())
}

/// A reply has no sender to come back to it: the sweep settles its line. The line of any
/// other notice is settled by the next attempt of its sender.
fn is_reply(item: &str) -> bool {
    item.split_once('/')
        .is_some_and(|(_, tag)| tag.starts_with("reply:"))
}

fn threaded(kind: SlackKind) -> bool {
    matches!(
        kind,
        SlackKind::Event | SlackKind::Review | SlackKind::Notice
    )
}

fn notice_root(item: &str) -> Option<&str> {
    item.split_once('/')
        .map(|(root, _)| root)
        .filter(|root| !root.is_empty())
}

fn gone() -> Loaded {
    Loaded::ended(gone_message())
}

pub(super) fn scope_missing(code: &str) -> bool {
    code.starts_with("missing_scope") || code == "not_allowed_token_type"
}

fn plain_block(text: &str) -> Value {
    json!({ "type": "section", "text": plain(text) })
}

fn preformatted_block(text: &str) -> Value {
    json!({
        "type": "rich_text",
        "elements": [{
            "type": "rich_text_preformatted",
            "elements": [{ "type": "text", "text": text }],
        }],
    })
}

fn markdown_block(text: &str) -> Value {
    let quiet = text
        .replace("<!", "<\u{200B}!")
        .replace("<@", "<\u{200B}@")
        .replace("<#", "<\u{200B}#");
    json!({ "type": "markdown", "text": quiet })
}

impl Slack {
    fn load_proposal(
        &self,
        item: &str,
        kind: SlackKind,
        open_message: impl Fn(&ProposalRecord) -> Value,
    ) -> Result<Loaded, StorageError> {
        Ok(match self.storage.proposal(item)? {
            None => gone(),
            Some(proposal) if proposal_open(&proposal, kind) => {
                Loaded::live(open_message(&proposal))
            }
            Some(proposal) => Loaded::ended(closed_proposal_message(&proposal)),
        })
    }

    fn load_item(
        &self,
        kind: SlackKind,
        item: &str,
        thread: Option<&str>,
        generation: &str,
        rev: i64,
        mode: SlackMode,
    ) -> Result<Loaded, StorageError> {
        Ok(match kind {
            SlackKind::Notice => gone(),
            SlackKind::Review => match self.review_message(item, generation)? {
                Some(message) => Loaded {
                    message,
                    open: true,
                    closed: true,
                },
                None => gone(),
            },
            SlackKind::Question => match self.storage.question(item)? {
                None => gone(),
                Some(question) if question_open(&question, generation) => {
                    Loaded::live(question_message(&question, rev))
                }
                Some(question) => {
                    let question = if question.opened.to_string() == generation {
                        question
                    } else {
                        QuestionRecord {
                            status: QuestionStatus::Withdrawn,
                            answer: None,
                            ..question
                        }
                    };
                    Loaded::ended(closed_question_message(&question))
                }
            },
            SlackKind::Proposal => {
                self.load_proposal(item, kind, |proposal| proposal_message(proposal, rev, mode))?
            }
            SlackKind::Unknown => self.load_proposal(item, kind, unknown_message)?,
            SlackKind::Ready => {
                let mut message = None;
                if let Some(id) = thread
                    && let Some(thread) = self.storage.thread(id)?
                    && let Some(pr) = ready_pr(&thread, item, generation)
                {
                    let (root, ticket) = topic_root(&self.storage, &thread)?;
                    message = Some(ready_message(&ReadyCard {
                        number: pr.number,
                        url: &pr.url,
                        ticket: ticket.as_ref(),
                        slug: &root.slug,
                        project: &root.project,
                    }));
                }
                Loaded {
                    open: message.is_some(),
                    message: message.unwrap_or_else(gone_message),
                    closed: true,
                }
            }
            SlackKind::Progress => match self.storage.thread(item)? {
                None => gone(),
                Some(found) => {
                    let open_questions = self
                        .storage
                        .questions_from_thread(item, OPEN_QUESTIONS_MAX)?
                        .iter()
                        .filter(|question| question.status == QuestionStatus::Open)
                        .count();
                    let hold = self.storage.retry_hold(item, "retry-thread", None)?;
                    let message =
                        progress_message(&found, open_questions, hold.as_deref(), rev, mode);
                    if found.state == ThreadState::Resolved {
                        Loaded::ended(message)
                    } else {
                        Loaded::live(message)
                    }
                }
            },
            SlackKind::Event => match self.storage.event(item)? {
                None => gone(),
                Some(event) => {
                    let draft = event.kind == EventKind::Ready
                        && event.body["number"].as_i64().is_some_and(|number| {
                            self.storage
                                .owner_pr(event.body["repo"].as_str().unwrap_or_default(), number)
                                .ok()
                                .flatten()
                                .is_some_and(|pr| pr.draft)
                        });
                    let thread = match &event.thread {
                        Some(id) => self.storage.thread(id)?,
                        None => None,
                    };
                    let message = event_message(
                        &EventCard {
                            verify_automation: event.closed_at.is_none()
                                && event.acted_at.is_some()
                                && self.storage.automation_needs_verification(item)?,
                            event: &event,
                            draft,
                            thread: thread.as_ref(),
                            mode,
                        },
                        rev,
                    );
                    Loaded {
                        message,
                        open: event.closed_at.is_none()
                            || matches!(
                                event.kind,
                                EventKind::Ended | EventKind::Report | EventKind::Approved
                            ),
                        closed: event.closed_at.is_some(),
                    }
                }
            },
        })
    }

    pub(super) fn load(&self, post: &SlackPost) -> Result<Loaded, StorageError> {
        self.load_item(
            post.kind,
            &post.item,
            post.thread.as_deref(),
            &post.generation,
            post.rev,
            post.mode,
        )
    }

    fn build_post(
        &self,
        kind: SlackKind,
        item: &str,
        thread: Option<&str>,
        generation: &str,
        channel: &str,
    ) -> Result<Option<Built>, StorageError> {
        if self
            .storage
            .slack_post_of(kind, item, generation)?
            .is_some()
        {
            return Ok(None);
        }
        if self.storage.desktop_quiet()? {
            let allowed = match kind {
                SlackKind::Question => self
                    .storage
                    .question_chain(item)?
                    .as_deref()
                    .is_some_and(super::super::attention::incident),
                SlackKind::Event => self
                    .storage
                    .event(item)?
                    .as_ref()
                    .is_some_and(super::super::attention::operational),
                SlackKind::Progress | SlackKind::Proposal | SlackKind::Ready => false,
                SlackKind::Unknown | SlackKind::Review | SlackKind::Notice => true,
            };
            if !allowed {
                return Ok(None);
            }
        }
        if kind == SlackKind::Event && !self.recap_may_leave(item, channel) {
            return Ok(None);
        }
        let class = match kind {
            SlackKind::Event => self
                .storage
                .event(item)?
                .map(|event| quiet::class_of_event(&event)),
            SlackKind::Question => self
                .storage
                .question_chain(item)?
                .as_deref()
                .map(quiet::class_of_question),
            SlackKind::Progress => Some("progress"),
            _ => None,
        };
        if let Some(class) = class
            && !SLACK_IMMEDIATE_CLASSES.contains(&class)
        {
            let minute = quiet::local_minute((self.now)(), &self.timezone);
            let muted = self.config.mute.iter().any(|muted| muted == class);
            let held = self
                .config
                .quiet
                .is_some_and(|window| quiet::in_quiet(window, minute));
            if muted || held {
                return Ok(None);
            }
        }
        let loaded = self.load_item(kind, item, thread, generation, 0, SlackMode::Buttons)?;
        if !loaded.open {
            return Ok(None);
        }
        let mut body = json!({
            "channel": channel,
            "text": loaded.message["text"],
            "blocks": loaded.message["blocks"],
            "unfurl_links": false,
            "unfurl_media": false,
            "metadata": {
                "event_type": EVENT_TYPE,
                "event_payload": { "kind": kind.to_string(), "item": item, "generation": generation },
            },
        });
        if kind == SlackKind::Event {
            let Some(event) = self.storage.event(item)? else {
                return Ok(None);
            };
            let subject = event_subject(&self.storage, &event)?;
            let root = if let Some(sending) = self.storage.slack_sending(kind, item, generation)? {
                if sending.channel != channel {
                    return Ok(None);
                }
                match self.storage.slack_notification_route(item)? {
                    Some(route) if route.channel == channel => route.root_ts,
                    Some(_) => return Ok(None),
                    None => None,
                }
            } else {
                let since = iso_string((self.now)() - super::super::interruptions::WINDOW_MS);
                if self.storage.slack_notification_root_pending(
                    channel,
                    &subject,
                    &iso_string((self.now)() - ROOT_WAIT_MS),
                )? {
                    return Ok(None);
                }
                self.storage
                    .slack_notification_parent(channel, &subject, &since)?
            };
            body["metadata"]["event_payload"]["subject"] = json!(subject);
            if let Some(root) = root {
                body["thread_ts"] = json!(root);
                if !channel.starts_with('D')
                    && loaded.message["blocks"]
                        .as_array()
                        .is_some_and(|blocks| blocks.iter().any(|block| block["type"] == "actions"))
                {
                    body["reply_broadcast"] = json!(true);
                }
            }
        }
        if kind == SlackKind::Review {
            let Some(origin) = self.storage.slack_review(item)? else {
                return Ok(None);
            };
            if generation == super::reviews::DIAGNOSTIC {
                if origin.channel == channel && !channel.starts_with('D') {
                    return Ok(None);
                }
            } else {
                if origin.channel != channel {
                    return Ok(None);
                }
                body["thread_ts"] = json!(origin.root_ts);
            }
            body["mrkdwn"] = json!(false);
        }
        Ok(Some(Built {
            method: "chat.postMessage",
            body,
            rev: 0,
            closed: loaded.closed,
        }))
    }

    fn build_render(&self, channel: &str, ts: &str) -> Result<Option<Built>, StorageError> {
        let Some(post) = self.storage.slack_post(channel, ts)? else {
            return Ok(None);
        };
        let loaded = self.load(&post)?;
        Ok(Some(Built {
            method: "chat.update",
            body: json!({
                "channel": channel,
                "ts": ts,
                "text": loaded.message["text"],
                "blocks": loaded.message["blocks"],
            }),
            rev: post.rev,
            closed: loaded.closed,
        }))
    }

    async fn pause(&self, duration: Duration) {
        (self.sleep)(duration).await;
    }

    async fn wait_seconds(&self, seconds: u64) -> bool {
        for _ in 0..seconds {
            if self.stopped.get() {
                return false;
            }
            self.pause(PACE).await;
        }
        true
    }

    pub(super) async fn deliver(&self, build: Build<'_>) -> Result<Delivery, StorageError> {
        self.deliver_with(build, true).await
    }

    pub(super) async fn deliver_with(
        &self,
        build: Build<'_>,
        retry_transient: bool,
    ) -> Result<Delivery, StorageError> {
        self.deliver_policy(build, retry_transient, false, None)
            .await
    }

    /// Background history must yield the writer when Slack asks us to slow down.
    pub(super) async fn deliver_deferred(
        &self,
        build: Build<'_>,
    ) -> Result<Delivery, StorageError> {
        self.deliver_policy(build, false, true, None).await
    }

    /// Like [`Self::deliver_with`], but `leave` is asked right before each request leaves,
    /// after the token lookup and the pacing wait; `false` ends the delivery as skipped.
    pub(super) async fn deliver_guarded(
        &self,
        build: Build<'_>,
        leave: &dyn Fn() -> bool,
    ) -> Result<Delivery, StorageError> {
        self.deliver_policy(build, false, false, Some(leave)).await
    }

    async fn deliver_policy(
        &self,
        build: Build<'_>,
        retry_transient: bool,
        defer_rate_limit: bool,
        leave: Option<&dyn Fn() -> bool>,
    ) -> Result<Delivery, StorageError> {
        let mut retries = 0;
        loop {
            let Some(mut built) = build()? else {
                return Ok(Delivery::Skipped);
            };
            let hash = content_hash(&built.body);
            redact_payload(&mut built.body);
            let Some(token) = self.bot_token().await else {
                return Ok(Delivery::Failed(SlackError::Auth("no_token".to_string())));
            };
            if let Some(elapsed) = self.last_call.get().map(|at| at.elapsed())
                && elapsed < PACE
            {
                self.pause(PACE.saturating_sub(elapsed)).await;
            }
            if leave.is_some_and(|leave| !leave()) {
                return Ok(Delivery::Skipped);
            }
            let sent_at = iso_string((self.now)());
            let result = if matches!(
                built.method,
                "conversations.history"
                    | "conversations.replies"
                    | "chat.getPermalink"
                    | "chat.scheduledMessages.list"
                    | "users.lookupByEmail"
            ) {
                self.api.call_form(&token, built.method, &built.body).await
            } else {
                self.api.call(&token, built.method, &built.body).await
            };
            self.last_call.set(Some(Instant::now()));
            match result {
                Ok(response) => {
                    self.forget("auth");
                    return Ok(Delivery::Sent {
                        built,
                        response,
                        sent_at,
                        retried: retries > 0,
                        hash,
                    });
                }
                Err(SlackError::RateLimited { retry_after }) => {
                    if defer_rate_limit {
                        return Ok(Delivery::Failed(SlackError::RateLimited { retry_after }));
                    }
                    let seconds = retry_after.unwrap_or(RATE_LIMIT_DEFAULT_S);
                    if !self.wait_seconds(seconds).await {
                        return Ok(Delivery::Failed(SlackError::RateLimited { retry_after }));
                    }
                    if built.method == "chat.postMessage"
                        && built.body["metadata"]["event_payload"]["kind"] == "review"
                    {
                        return Ok(Delivery::Failed(SlackError::RateLimited { retry_after }));
                    }
                }
                Err(SlackError::Transient(reason)) => {
                    let Some(backoff) = TRANSIENT_BACKOFF_S.get(retries) else {
                        return Ok(Delivery::Failed(SlackError::Transient(reason)));
                    };
                    if !retry_transient || self.stopped.get() {
                        return Ok(Delivery::Failed(SlackError::Transient(reason)));
                    }
                    retries += 1;
                    self.pause(Duration::from_secs(*backoff)).await;
                }
                Err(SlackError::Auth(code)) if scope_missing(&code) => {
                    if built.method != "reactions.add" {
                        self.once(
                            &format!("scope {}", built.method),
                            &format!(
                                "slack: {} needs a scope the app lacks; reinstall the app",
                                built.method
                            ),
                        );
                    }
                    return Ok(Delivery::Failed(SlackError::Auth(code)));
                }
                Err(SlackError::Auth(code)) => {
                    self.drop_token();
                    self.auth_failed();
                    self.once("auth", &format!("slack: auth failed: {code}"));
                    return Ok(Delivery::Failed(SlackError::Auth(code)));
                }
                Err(error) => return Ok(Delivery::Failed(error)),
            }
        }
    }

    pub(super) fn dropped(&self, label: &str, error: &SlackError) {
        match error {
            SlackError::Auth(_) => {}
            SlackError::Gone(code) | SlackError::Other(code) => {
                self.once(label, &format!("slack: {label} dropped: {code}"));
            }
            SlackError::RateLimited { .. } | SlackError::Transient(_) => {
                (self.log)(&format!("slack: {label} dropped: {error}"));
            }
        }
    }

    /// A question of a discussion started by a Slack command stays in the owner's DM.
    fn asked_from_slack(&self, item: &str) -> Result<bool, StorageError> {
        match self.storage.question(item)?.map(|question| question.from) {
            Some(QuestionFrom::Thread(thread)) => self.storage.is_slack_origin(&thread),
            _ => Ok(false),
        }
    }

    async fn target(&self) -> Result<Option<String>, StorageError> {
        if let Some(channel) = &self.config.channel {
            return Ok(Some(channel.clone()));
        }
        self.dm_channel().await
    }

    async fn lookup(
        &self,
        cache: &RefCell<Option<String>>,
        label: &str,
        method: &'static str,
        body: Value,
        pointer: &str,
    ) -> Result<Option<String>, StorageError> {
        if let Some(id) = cache.borrow().clone() {
            return Ok(Some(id));
        }
        let build = || {
            Ok(Some(Built {
                method,
                body: body.clone(),
                rev: 0,
                closed: false,
            }))
        };
        match self.deliver(&build).await? {
            Delivery::Sent { response, .. } => {
                let Some(id) = response.pointer(pointer).and_then(Value::as_str) else {
                    (self.log)(&format!("slack: {label} dropped: no id"));
                    return Ok(None);
                };
                *cache.borrow_mut() = Some(id.to_string());
                Ok(Some(id.to_string()))
            }
            Delivery::Failed(error) => {
                self.dropped(label, &error);
                Ok(None)
            }
            Delivery::Skipped => Ok(None),
        }
    }

    pub(super) async fn dm_channel(&self) -> Result<Option<String>, StorageError> {
        let body = json!({ "users": self.config.owner });
        self.lookup(&self.dm, "dm", "conversations.open", body, "/channel/id")
            .await
    }

    pub(super) async fn team_url(&self) -> Result<Option<String>, StorageError> {
        self.lookup(&self.team_url, "auth.test", "auth.test", json!({}), "/url")
            .await
    }

    async fn about(&self, channel: &str, thread_ts: &str, ts: &str) -> Result<Value, StorageError> {
        let request = match self.team_url().await? {
            Some(url) => format!(
                "<{url}archives/{channel}/p{}?thread_ts={thread_ts}&cid={channel}|Your request>",
                ts.replace('.', "")
            ),
            None => "Your request".to_string(),
        };
        Ok(json!({
            "type": "context",
            "elements": [{"type": "mrkdwn", "text": format!("{request} in <#{channel}>")}],
        }))
    }

    pub(super) async fn own_bot_id(&self) -> Result<Option<String>, StorageError> {
        self.lookup(&self.bot_id, "auth.test", "auth.test", json!({}), "/bot_id")
            .await
    }

    async fn reconcile(
        &self,
        kind: SlackKind,
        item: &str,
        thread: Option<&str>,
        generation: &str,
        sending: &SlackSending,
    ) -> Result<Reconciled, StorageError> {
        let origin = if kind == SlackKind::Review {
            let Some(origin) = self.storage.slack_review(item)? else {
                return Ok(Reconciled::Unknown);
            };
            if generation == super::reviews::DIAGNOSTIC {
                if origin.channel == sending.channel && !sending.channel.starts_with('D') {
                    return Ok(Reconciled::Unknown);
                }
                None
            } else {
                if origin.channel != sending.channel {
                    return Ok(Reconciled::Unknown);
                }
                Some(origin)
            }
        } else {
            None
        };
        let reply_root = if let Some(origin) = &origin {
            Some(origin.root_ts.clone())
        } else if kind == SlackKind::Event {
            self.storage
                .slack_notification_route(item)?
                .filter(|route| route.channel == sending.channel)
                .and_then(|route| route.root_ts)
        } else if kind == SlackKind::Notice {
            notice_root(item).map(str::to_string)
        } else {
            None
        };
        let key = (kind, item.to_string(), generation.to_string());
        let (floor, resume, since) = {
            let checks = self.checks.borrow();
            match checks
                .get(&key)
                .filter(|check| check.started_at == sending.started_at)
            {
                Some(check) => (check.floor.clone(), check.resume.clone(), check.since),
                None => (None, None, self.started_mono),
            }
        };
        if (self.mono)() - since < CHECK_WAIT_MS {
            return Ok(Reconciled::Unknown);
        }
        let Some(bot_id) = self.own_bot_id().await? else {
            return Ok(Reconciled::Unknown);
        };
        let mut last_read: Option<String> = None;
        let mut cursor: Option<String> = None;
        for _ in 0..HISTORY_PAGES_MAX {
            let build = || {
                let mut body = json!({
                    "channel": sending.channel,
                    "include_all_metadata": true,
                });
                if let Some(root) = &reply_root {
                    body["ts"] = json!(root);
                    body["limit"] = json!(100);
                    if let Some(oldest) = resume.as_ref().or(floor.as_ref()) {
                        body["oldest"] = json!(oldest);
                    }
                } else {
                    if let Some(oldest) = &floor {
                        body["oldest"] = json!(oldest);
                    }
                    if let Some(latest) = &resume {
                        body["latest"] = json!(latest);
                    }
                }
                if let Some(cursor) = &cursor {
                    body["cursor"] = json!(cursor);
                }
                Ok(Some(Built {
                    method: if reply_root.is_some() {
                        "conversations.replies"
                    } else {
                        "conversations.history"
                    },
                    body,
                    rev: 0,
                    closed: false,
                }))
            };
            let response = match self.deliver(&build).await? {
                Delivery::Sent { response, .. } => response,
                Delivery::Failed(error) => {
                    self.dropped(&format!("reconcile {kind} {item}"), &error);
                    if threaded(kind)
                        && missing_root(&error)
                        && let Some(root) = &reply_root
                    {
                        if kind == SlackKind::Event {
                            self.storage
                                .retire_slack_notification_root(&sending.channel, root)?;
                        }
                        self.checks.borrow_mut().remove(&key);
                        return Ok(Reconciled::Absent);
                    }
                    self.keep_check(&key, sending, &floor, &resume, &last_read, since);
                    return Ok(Reconciled::Unknown);
                }
                Delivery::Skipped => {
                    self.keep_check(&key, sending, &floor, &resume, &last_read, since);
                    return Ok(Reconciled::Unknown);
                }
            };
            if (kind == SlackKind::Event || reply_root.is_some())
                && !response["messages"].is_array()
            {
                self.keep_check(&key, sending, &floor, &resume, &last_read, since);
                return Ok(Reconciled::Unknown);
            }
            let kind_text = kind.to_string();
            let found = response["messages"].as_array().and_then(|messages| {
                messages.iter().find(|message| {
                    let payload = &message["metadata"]["event_payload"];
                    message["metadata"]["event_type"] == EVENT_TYPE
                        && payload["kind"] == kind_text.as_str()
                        && payload["item"] == item
                        && payload["generation"] == generation
                        && message["bot_id"] == bot_id.as_str()
                        && reply_root
                            .as_ref()
                            .is_none_or(|root| message["thread_ts"] == root.as_str())
                })
            });
            if kind == SlackKind::Notice && found.is_some() {
                self.storage.end_slack_sending(kind, item, generation)?;
                self.checks.borrow_mut().remove(&key);
                return Ok(Reconciled::Adopted);
            }
            if let Some(ts) = found.and_then(|message| message["ts"].as_str()) {
                self.storage.insert_slack_post(&NewSlackPost {
                    channel: sending.channel.clone(),
                    ts: ts.to_string(),
                    kind,
                    item: item.to_string(),
                    thread: thread.map(str::to_string),
                    generation: generation.to_string(),
                    posted_at: iso_string((self.now)()),
                })?;
                if kind == SlackKind::Review {
                    let at = iso_string((self.now)());
                    self.storage
                        .slack_mark_rendered(&sending.channel, ts, 0, &at, Some(&at))?;
                }
                self.checks.borrow_mut().remove(&key);
                return Ok(Reconciled::Adopted);
            }
            if let Some(ts) = response["messages"]
                .as_array()
                .and_then(|messages| messages.last())
                .and_then(|message| message["ts"].as_str())
            {
                last_read = Some(ts.to_string());
            }
            match response["response_metadata"]["next_cursor"]
                .as_str()
                .filter(|next| !next.is_empty())
            {
                Some(next) => cursor = Some(next.to_string()),
                None if (kind == SlackKind::Event
                    || kind == SlackKind::Notice
                    || reply_root.is_some()
                    || (kind == SlackKind::Review && generation == super::reviews::DIAGNOSTIC))
                    && response["has_more"] == true =>
                {
                    self.keep_check(&key, sending, &floor, &resume, &last_read, since);
                    return Ok(Reconciled::Unknown);
                }
                None => {
                    self.checks.borrow_mut().remove(&key);
                    return Ok(Reconciled::Absent);
                }
            }
        }
        self.keep_check(&key, sending, &floor, &resume, &last_read, since);
        (self.log)(&format!("slack: reconcile {kind} {item}: history page cap"));
        Ok(Reconciled::Unknown)
    }

    /// Keeps where this call stopped, so the next call resumes from the last message read.
    fn keep_check(
        &self,
        key: &(SlackKind, String, String),
        sending: &SlackSending,
        floor: &Option<String>,
        resume: &Option<String>,
        last_read: &Option<String>,
        since: i64,
    ) {
        self.checks.borrow_mut().insert(
            key.clone(),
            Check {
                started_at: sending.started_at.clone(),
                floor: floor.clone(),
                resume: last_read.clone().or_else(|| resume.clone()),
                since,
            },
        );
    }

    /// Records the end of an attempt's call for a send left uncertain: its lower bound is
    /// `floor`, the last post kept in the channel when the send began, and the check waits
    /// from now on the monotonic clock.
    fn note_attempt(
        &self,
        kind: SlackKind,
        item: &str,
        generation: &str,
        floor: Option<String>,
    ) -> Result<(), StorageError> {
        let Some(sending) = self.storage.slack_sending(kind, item, generation)? else {
            return Ok(());
        };
        let key = (kind, item.to_string(), generation.to_string());
        let since = (self.mono)();
        let mut checks = self.checks.borrow_mut();
        if let Some(check) = checks
            .get_mut(&key)
            .filter(|check| check.started_at == sending.started_at)
        {
            check.since = since;
            return Ok(());
        }
        checks.insert(
            key,
            Check {
                floor,
                started_at: sending.started_at,
                resume: None,
                since,
            },
        );
        Ok(())
    }

    fn drop_check(&self, kind: SlackKind, item: &str, generation: &str) {
        self.checks
            .borrow_mut()
            .remove(&(kind, item.to_string(), generation.to_string()));
    }

    /// How many sends have a check in progress.
    pub fn checks_pending(&self) -> usize {
        self.checks.borrow().len()
    }

    async fn settle_sending(
        &self,
        kind: SlackKind,
        item: &str,
        generation: &str,
    ) -> Result<(), StorageError> {
        if kind == SlackKind::Notice && !is_reply(item) {
            return Ok(());
        }
        let Some(sending) = self.storage.slack_sending(kind, item, generation)? else {
            return Ok(());
        };
        if self
            .storage
            .slack_post_of(kind, item, generation)?
            .is_some()
        {
            self.drop_check(kind, item, generation);
            return self.storage.end_slack_sending(kind, item, generation);
        }
        let thread = matches!(kind, SlackKind::Progress | SlackKind::Review).then_some(item);
        if let Reconciled::Absent = self
            .reconcile(kind, item, thread, generation, &sending)
            .await?
        {
            self.storage.end_slack_sending(kind, item, generation)?;
            self.drop_check(kind, item, generation);
        }
        Ok(())
    }

    pub(super) async fn post(
        &self,
        kind: SlackKind,
        item: &str,
        thread: Option<&str>,
        generation: &str,
    ) -> Result<(), StorageError> {
        self.post_outcome(kind, item, thread, generation)
            .await
            .map(|_| ())
    }

    pub(super) async fn post_outcome(
        &self,
        kind: SlackKind,
        item: &str,
        thread: Option<&str>,
        generation: &str,
    ) -> Result<PostOutcome, StorageError> {
        let label = format!("post {kind} {item}");
        if self
            .storage
            .slack_post_of(kind, item, generation)?
            .is_some()
        {
            return Ok(PostOutcome::Continue);
        }
        if let Some(sending) = self.storage.slack_sending(kind, item, generation)? {
            match self
                .reconcile(kind, item, thread, generation, &sending)
                .await?
            {
                Reconciled::Adopted | Reconciled::Unknown => return Ok(PostOutcome::Continue),
                Reconciled::Absent => {
                    self.storage.end_slack_sending(kind, item, generation)?;
                    self.drop_check(kind, item, generation);
                }
            }
        }
        if kind == SlackKind::Review {
            if !generation.is_empty() && generation != super::reviews::DIAGNOSTIC {
                return Ok(PostOutcome::Continue);
            }
            if generation.is_empty() && !self.prepare_review_post(item).await? {
                return Ok(PostOutcome::Deferred);
            }
        }
        let channel = if kind == SlackKind::Review {
            match self.storage.slack_review(item)? {
                Some(origin) if generation == super::reviews::DIAGNOSTIC => {
                    let target = self.target().await?;
                    if target.as_deref() == Some(origin.channel.as_str())
                        && !origin.channel.starts_with('D')
                    {
                        self.dm_channel().await?
                    } else {
                        target
                    }
                }
                Some(origin) => Some(origin.channel),
                None => None,
            }
        } else if kind == SlackKind::Question && self.asked_from_slack(item)? {
            self.dm_channel().await?
        } else {
            self.target().await?
        };
        let Some(channel) = channel else {
            return Ok(PostOutcome::Continue);
        };
        let build = || {
            let built = self.build_post(kind, item, thread, generation, &channel)?;
            if let Some(built) = &built {
                if kind == SlackKind::Event {
                    let body = &built.body;
                    self.storage.begin_slack_notification_sending(
                        item,
                        &SlackNotificationRoute {
                            channel: channel.clone(),
                            subject: body["metadata"]["event_payload"]["subject"]
                                .as_str()
                                .unwrap_or_default()
                                .to_string(),
                            root_ts: body["thread_ts"].as_str().map(str::to_string),
                            created_at: iso_string((self.now)()),
                        },
                    )?;
                } else {
                    self.storage.begin_slack_sending(
                        kind,
                        item,
                        generation,
                        &channel,
                        &iso_string((self.now)()),
                    )?;
                }
            }
            Ok(built)
        };
        let leave = || kind != SlackKind::Event || self.recap_may_leave(item, &channel);
        let floor = self.storage.last_slack_post_ts(&channel)?;
        let delivered = self.deliver_guarded(&build, &leave).await?;
        match delivered {
            Delivery::Sent {
                built,
                response,
                sent_at,
                hash,
                ..
            } => {
                self.drop_check(kind, item, generation);
                let (Some(channel), Some(ts)) =
                    (response["channel"].as_str(), response["ts"].as_str())
                else {
                    (self.log)(&format!("slack: {label} dropped: no ts"));
                    return Ok(PostOutcome::Continue);
                };
                self.storage.insert_slack_post(&NewSlackPost {
                    channel: channel.to_string(),
                    ts: ts.to_string(),
                    kind,
                    item: item.to_string(),
                    thread: thread.map(str::to_string),
                    generation: generation.to_string(),
                    posted_at: sent_at.clone(),
                })?;
                if kind == SlackKind::Progress && !built.closed {
                    self.rendered
                        .borrow_mut()
                        .insert((channel.to_string(), ts.to_string()), hash);
                }
                if built.closed {
                    self.storage
                        .slack_mark_rendered(channel, ts, 0, &sent_at, Some(&sent_at))?;
                }
            }
            Delivery::Failed(error) => {
                if kind == SlackKind::Event
                    && missing_root(&error)
                    && let Some(route) = self.storage.slack_notification_route(item)?
                    && let Some(root) = route.root_ts
                {
                    self.storage
                        .retire_slack_notification_root(&route.channel, &root)?;
                }
                if kind == SlackKind::Review && generation.is_empty() && missing_root(&error) {
                    self.orphaned.borrow_mut().insert(item.to_string());
                }
                if ambiguous(&error) {
                    self.note_attempt(kind, item, generation, floor)?;
                } else {
                    self.storage.end_slack_sending(kind, item, generation)?;
                    self.drop_check(kind, item, generation);
                }
                self.dropped(&label, &error);
            }
            Delivery::Skipped => {
                // Nothing left, or the last request got an explicit refusal: no mark to keep.
                if kind == SlackKind::Event {
                    self.storage.end_slack_sending(kind, item, generation)?;
                    self.drop_check(kind, item, generation);
                } else {
                    self.note_attempt(kind, item, generation, floor)?;
                }
            }
        }
        Ok(PostOutcome::Continue)
    }

    /// Checks the unresolved attempt of the notice `item` against Slack. `Some` when the
    /// notice is already in Slack or must wait for the check; `None` when nothing is held
    /// or the check found no message, so the notice may be sent.
    pub(super) async fn settle_held_notice(
        &self,
        item: &str,
    ) -> Result<Option<Recorded>, StorageError> {
        let kind = SlackKind::Notice;
        let Some(sending) = self.storage.slack_sending(kind, item, "")? else {
            return Ok(None);
        };
        Ok(
            match self.reconcile(kind, item, None, "", &sending).await? {
                Reconciled::Adopted => {
                    self.storage.end_slack_sending(kind, item, "")?;
                    Some(Recorded::Adopted)
                }
                Reconciled::Unknown => Some(Recorded::Pending),
                Reconciled::Absent => {
                    self.storage.end_slack_sending(kind, item, "")?;
                    self.drop_check(kind, item, "");
                    None
                }
            },
        )
    }

    /// Posts `body` to `channel` as the notice `item`: a `slack_sending` line first, the
    /// message tagged for the check, no retry inside the call. An attempt whose outcome is
    /// unknown keeps its line and is checked against Slack before anything is sent again.
    pub(super) async fn deliver_recorded(
        &self,
        item: &str,
        channel: &str,
        mut body: Value,
    ) -> Result<Recorded, StorageError> {
        let kind = SlackKind::Notice;
        if let Some(settled) = self.settle_held_notice(item).await? {
            return Ok(settled);
        }
        body["channel"] = json!(channel);
        body["metadata"] = json!({
            "event_type": EVENT_TYPE,
            "event_payload": { "kind": kind.to_string(), "item": item, "generation": "" },
        });
        let build = || {
            self.storage
                .begin_slack_sending(kind, item, "", channel, &iso_string((self.now)()))?;
            Ok(Some(Built {
                method: "chat.postMessage",
                body: body.clone(),
                rev: 0,
                closed: false,
            }))
        };
        let floor = self.storage.last_slack_post_ts(channel)?;
        let may_send = || {
            if let Some(open) = self.ticket_may_leave(item) {
                return open;
            }
            let Some((_, pr)) = item.split_once("/fixed:") else {
                return true;
            };
            let Some((repo, number)) = pr.split(':').next().and_then(|s| s.rsplit_once('#')) else {
                return false;
            };
            number
                .parse()
                .is_ok_and(|n| !self.storage.owns_review(repo, n).unwrap_or(true))
        };
        Ok(match self.deliver_guarded(&build, &may_send).await? {
            Delivery::Sent { .. } => {
                self.storage.end_slack_sending(kind, item, "")?;
                self.drop_check(kind, item, "");
                Recorded::Sent
            }
            Delivery::Failed(error) => {
                if ambiguous(&error) {
                    self.note_attempt(kind, item, "", floor)?;
                } else {
                    self.storage.end_slack_sending(kind, item, "")?;
                    self.drop_check(kind, item, "");
                }
                Recorded::Failed(error)
            }
            Delivery::Skipped => {
                self.storage.end_slack_sending(kind, item, "")?;
                self.drop_check(kind, item, "");
                Recorded::Pending
            }
        })
    }

    /// Whether the event `item` may be posted to `channel` now. A PR recap is a report whose
    /// subject starts with `pr-recap:`; it is only true until its `expires`, and it never
    /// goes to the announcement channel of its time (`avoid`) or the current one.
    fn recap_may_leave(&self, item: &str, channel: &str) -> bool {
        let event = match self.storage.event(item) {
            Ok(Some(event)) => event,
            Ok(None) => return true,
            Err(_) => return false,
        };
        if !crate::daemon::recap::is_recap(&event) {
            return true;
        }
        !super::super::interruptions::expired_report(&event, (self.now)())
            && event.body["avoid"].as_str() != Some(channel)
            && self.config.tech_pr_channel.as_deref() != Some(channel)
    }

    async fn render(&self, channel: &str, ts: &str) -> Result<(), StorageError> {
        let label = format!("update {ts}");
        match self.deliver(&|| self.build_render(channel, ts)).await? {
            Delivery::Sent {
                built,
                sent_at,
                retried,
                hash,
                ..
            } => {
                self.storage.slack_mark_rendered(
                    channel,
                    ts,
                    built.rev,
                    &sent_at,
                    built.closed.then_some(sent_at.as_str()),
                )?;
                if retried {
                    self.storage.slack_set_unsure(channel, ts, &sent_at)?;
                }
                let post = self.storage.slack_post(channel, ts)?;
                if built.closed {
                    self.rendered
                        .borrow_mut()
                        .remove(&(channel.into(), ts.into()));
                } else if post
                    .as_ref()
                    .is_some_and(|post| post.kind == SlackKind::Progress)
                {
                    self.rendered
                        .borrow_mut()
                        .insert((channel.to_string(), ts.to_string()), hash);
                }
                if post.is_some_and(|post| post.rev > built.rev) {
                    return Box::pin(self.render(channel, ts)).await;
                }
            }
            Delivery::Failed(SlackError::Gone(_)) => {
                self.rendered
                    .borrow_mut()
                    .remove(&(channel.into(), ts.into()));
                if let Some(post) = self.storage.slack_post(channel, ts)? {
                    let at = iso_string((self.now)());
                    self.storage
                        .slack_mark_rendered(channel, ts, post.rev, &at, Some(&at))?;
                }
            }
            Delivery::Failed(error) => {
                self.dropped(&label, &error);
                if matches!(error, SlackError::Transient(_)) {
                    self.storage
                        .slack_set_unsure(channel, ts, &iso_string((self.now)()))?;
                }
            }
            Delivery::Skipped => {}
        }
        Ok(())
    }

    async fn reply(
        &self,
        channel: &str,
        thread_ts: &str,
        messages: &[(String, Value)],
        ack: Option<&Ack>,
        private: bool,
    ) -> Result<(), StorageError> {
        let elsewhere = private && !channel.starts_with('D');
        let dm = if elsewhere {
            self.dm_channel().await?
        } else {
            None
        };
        let about = match &dm {
            Some(_) => {
                let ts = ack.map_or(thread_ts, |ack| ack.ts.as_str());
                Some(self.about(channel, thread_ts, ts).await?)
            }
            None => None,
        };
        let ephemeral = elsewhere && dm.is_none();
        let mut delivered = true;
        let now = (self.now)();
        for (index, (text, blocks)) in messages.iter().enumerate() {
            let mut body = json!({
                "text": text,
                "mrkdwn": false,
                "unfurl_links": false,
                "unfurl_media": false,
                "blocks": blocks,
            });
            if let (Some(dm), Some(about)) = (&dm, &about) {
                let mut blocks = blocks.as_array().cloned().unwrap_or_default();
                blocks.insert(0, about.clone());
                body["blocks"] = json!(blocks);
                body["channel"] = json!(dm);
            } else {
                body["channel"] = json!(channel);
                body["thread_ts"] = json!(thread_ts);
            }
            let sent = if ephemeral {
                body["user"] = json!(self.config.owner);
                let build = || {
                    Ok(Some(Built {
                        method: "chat.postEphemeral",
                        body: body.clone(),
                        rev: 0,
                        closed: false,
                    }))
                };
                matches!(self.deliver(&build).await?, Delivery::Sent { .. })
            } else {
                let (target, root) = match &dm {
                    Some(dm) => (dm.as_str(), None),
                    None => (channel, Some(thread_ts)),
                };
                let tag = format!("reply:{now}:{:x}:{index}", content_hash(&body));
                let item = notice_item(root, &tag);
                matches!(
                    self.deliver_recorded(&item, target, body).await?,
                    Recorded::Sent | Recorded::Adopted
                )
            };
            if !sent {
                (self.log)(&format!("slack: reply lost for {thread_ts}"));
                delivered = false;
                break;
            }
        }
        if let Some(ack) = ack {
            if ack.status {
                self.session_closed(&ack.channel, thread_ts);
            }
            let name = if delivered && ack.ok {
                "white_check_mark"
            } else {
                "x"
            };
            self.react(&ack.channel, &ack.ts, name).await?;
        }
        Ok(())
    }

    pub(super) async fn react(
        &self,
        channel: &str,
        ts: &str,
        name: &str,
    ) -> Result<Reaction, StorageError> {
        self.change_reaction(channel, ts, name, false).await
    }

    pub(super) async fn remove_reaction(
        &self,
        channel: &str,
        ts: &str,
        name: &str,
    ) -> Result<Reaction, StorageError> {
        self.change_reaction(channel, ts, name, true).await
    }

    /// The owner's explicit `fleet react`: removes, then adds, the bot's
    /// reactions on one message. Unlike `change_reaction`, it ignores
    /// `reactions_off` and reports the first Slack error instead of hiding it.
    pub async fn change_reactions(
        &self,
        channel: &str,
        ts: &str,
        remove: &[String],
        add: &[String],
    ) -> Result<Vec<Value>, String> {
        let mut results = Vec::new();
        let steps = remove.iter().map(|name| (name, true));
        for (name, removing) in steps.chain(add.iter().map(|name| (name, false))) {
            let (method, done, noop, already) = if removing {
                ("reactions.remove", "removed", "absent", "no_reaction")
            } else {
                ("reactions.add", "added", "present", "already_reacted")
            };
            let build = || {
                Ok(Some(Built {
                    method,
                    body: json!({ "channel": channel, "timestamp": ts, "name": name }),
                    rev: 0,
                    closed: false,
                }))
            };
            let outcome = match self.deliver(&build).await.map_err(|e| e.to_string())? {
                Delivery::Sent { .. } => done,
                Delivery::Failed(SlackError::Other(code)) if code == already => noop,
                Delivery::Failed(error) => return Err(format!("react {name}: {error}")),
                Delivery::Skipped => return Err("react: slack is stopping".to_string()),
            };
            results.push(json!({ "name": name, "result": outcome }));
        }
        Ok(results)
    }

    async fn change_reaction(
        &self,
        channel: &str,
        ts: &str,
        name: &str,
        remove: bool,
    ) -> Result<Reaction, StorageError> {
        if self.reactions_off.get() {
            return Ok(Reaction::Unavailable);
        }
        let build = || {
            Ok(Some(Built {
                method: if remove {
                    "reactions.remove"
                } else {
                    "reactions.add"
                },
                body: json!({ "channel": channel, "timestamp": ts, "name": name }),
                rev: 0,
                closed: false,
            }))
        };
        match self.deliver(&build).await? {
            Delivery::Failed(SlackError::Other(code))
                if (!remove && code == "already_reacted") || (remove && code == "no_reaction") =>
            {
                return Ok(Reaction::Done);
            }
            Delivery::Failed(SlackError::Auth(code)) if scope_missing(&code) => {
                self.reactions_off.set(true);
                self.once(
                    "reactions",
                    "slack: reactions need the reactions:write scope; reinstall the app",
                );
                return Ok(Reaction::Unavailable);
            }
            Delivery::Failed(SlackError::Gone(_)) => return Ok(Reaction::Unavailable),
            Delivery::Failed(SlackError::Other(code)) => {
                self.dropped(&format!("react {name} {ts}"), &SlackError::Other(code));
                return Ok(Reaction::Unavailable);
            }
            Delivery::Failed(error) => self.dropped(&format!("react {name} {ts}"), &error),
            Delivery::Sent { .. } => return Ok(Reaction::Done),
            Delivery::Skipped => {}
        }
        Ok(Reaction::Pending)
    }

    async fn digest(&self) -> Result<(), StorageError> {
        let Some(channel) = self.target().await? else {
            return Ok(());
        };
        let captured = RefCell::new(Vec::new());
        // The slot this digest serves: marking its lines posted at that slot,
        // not at the send time, keeps a send paced past the next slot from
        // counting that slot as served.
        let served = RefCell::new(String::new());
        let build = || {
            let due = quiet::last_digest_due((self.now)(), &self.timezone, &self.config.digest_at);
            let before = iso_string(due);
            *served.borrow_mut() = before.clone();
            let quiet = self.storage.desktop_quiet()?;
            let mut pending = Vec::new();
            for line in self.storage.digest_pending()? {
                if line.4 < before
                    && (!quiet
                        || (line.0 == "event"
                            && self
                                .storage
                                .event(&line.1)?
                                .as_ref()
                                .is_some_and(super::super::attention::operational)))
                {
                    pending.push(line);
                }
            }
            if pending.is_empty() {
                return Ok(None);
            }
            let lines: Vec<String> = pending
                .iter()
                .take(DIGEST_MAX)
                .map(|row| row.3.clone())
                .collect();
            let message = digest_message(&lines, pending.len() - lines.len(), pending.len());
            *captured.borrow_mut() = pending;
            Ok(Some(Built {
                method: "chat.postMessage",
                body: json!({
                    "channel": channel,
                    "text": message["text"],
                    "blocks": message["blocks"],
                    "unfurl_links": false,
                    "unfurl_media": false,
                }),
                rev: 0,
                closed: false,
            }))
        };
        match self.deliver_with(&build, false).await? {
            Delivery::Sent { .. } => {
                self.storage
                    .mark_digest_lines(&captured.borrow(), &served.borrow())?;
            }
            Delivery::Failed(error) => self.dropped("digest", &error),
            Delivery::Skipped => {}
        }
        Ok(())
    }

    async fn home(&self) -> Result<(), StorageError> {
        let blocks = match (self.actions.topo)(None).await {
            Ok(blocks) => blocks.unwrap_or_default(),
            Err(error) => {
                (self.log)(&format!("slack: home topo failed: {error}"));
                return Ok(());
            }
        };
        let build = || {
            Ok(Some(Built {
                method: "views.publish",
                body: json!({ "user_id": self.config.owner, "view": home_view(blocks.clone()) }),
                rev: 0,
                closed: false,
            }))
        };
        if let Delivery::Failed(error) = self.deliver(&build).await? {
            self.dropped("home", &error);
        }
        Ok(())
    }

    async fn handle(&self, request: &Request) -> Result<(), StorageError> {
        match request {
            Request::Post {
                kind,
                item,
                thread,
                generation,
            } => self.post(*kind, item, thread.as_deref(), generation).await,
            Request::Reconcile {
                kind,
                item,
                generation,
            } => self.settle_sending(*kind, item, generation).await,
            Request::Render { channel, ts } => self.render(channel, ts).await,
            Request::Reply {
                channel,
                thread_ts,
                parts,
                style,
                ack,
                private,
            } => {
                let messages: Vec<(String, Value)> = parts
                    .iter()
                    .map(|part| match style {
                        ReplyStyle::Code => (
                            "fleet activity".to_string(),
                            json!([preformatted_block(part)]),
                        ),
                        ReplyStyle::Markdown => (escaped(part), json!([markdown_block(part)])),
                        ReplyStyle::Plain => (escaped(part), json!([plain_block(part)])),
                    })
                    .collect();
                self.reply(channel, thread_ts, &messages, ack.as_ref(), *private)
                    .await
            }
            Request::Blocks {
                channel,
                thread_ts,
                blocks,
                ack,
            } => {
                let messages = [("fleet topo".to_string(), Value::Array(blocks.clone()))];
                self.reply(channel, thread_ts, &messages, ack.as_ref(), false)
                    .await
            }
            Request::React { channel, ts, name } => self.react(channel, ts, name).await.map(|_| ()),
            Request::Unreact { channel, ts, name } => {
                self.remove_reaction(channel, ts, name).await.map(|_| ())
            }
            Request::OwnerUnreact { channel, ts } => {
                self.remove_owner_eyes(channel, ts).await;
                Ok(())
            }
            Request::Review { thread } => self.finish_review(thread).await,
            Request::TicketPost {
                thread,
                key,
                identifier,
                url,
            } => self.post_ticket(thread, key, identifier, url).await,
            Request::Ticket { .. } => unreachable!("review queue only"),
            Request::Digest => self.digest().await,
            Request::Home => self.home().await,
            Request::Watch => self.watch().await,
            Request::FollowReviews => unreachable!("review queue only"),
            Request::TechPr => self.sync_tech_pr().await,
            Request::FixedNotice {
                repo,
                number,
                reviewer,
                event,
            } => self.fixed_notice(repo, *number, reviewer, event).await,
            Request::Session { channel, thread_ts } => {
                self.session_status(channel, thread_ts, "active");
                Ok(())
            }
        }
    }

    fn pop_next_request(&self, consecutive_interactive: &mut usize) -> Option<Request> {
        pop_prioritized(&mut self.queue.borrow_mut(), consecutive_interactive)
    }

    pub(super) async fn run_writer(&self) {
        let mut consecutive_interactive = 0usize;
        loop {
            let next = self.pop_next_request(&mut consecutive_interactive);
            let Some(request) = next else {
                if self.stopped.get() {
                    return;
                }
                self.wake.notified().await;
                continue;
            };
            self.in_flight.set(true);
            if let Err(error) = self.handle(&request).await {
                self.fatal(&error);
            }
            if matches!(request, Request::Review { .. }) {
                self.prepared.borrow_mut().take();
                self.review_done.notify_one();
            } else if let Some(key) = request.key() {
                self.pending.borrow_mut().remove(&key);
            }
            self.in_flight.set(false);
        }
    }
}

pub(super) fn ambiguous(error: &SlackError) -> bool {
    match error {
        SlackError::Transient(_) => true,
        SlackError::Other(code) => code == "internal_error" || code == "fatal_error",
        _ => false,
    }
}

fn missing_root(error: &SlackError) -> bool {
    matches!(error, SlackError::Other(code) | SlackError::Gone(code) if code == "thread_not_found" || code == "message_not_found")
}

fn is_background_request(request: &Request) -> bool {
    matches!(
        request,
        Request::Digest
            | Request::Home
            | Request::Watch
            | Request::FollowReviews
            | Request::TechPr
            | Request::FixedNotice { .. }
            | Request::Review { .. }
            | Request::Ticket { .. }
            | Request::TicketPost { .. }
    )
}

fn pop_prioritized(
    queue: &mut std::collections::VecDeque<Request>,
    consecutive_interactive: &mut usize,
) -> Option<Request> {
    const MAX_CONSECUTIVE_INTERACTIVE: usize = 8;
    if queue.is_empty() {
        return None;
    }
    if *consecutive_interactive < MAX_CONSECUTIVE_INTERACTIVE
        && let Some(index) = queue.iter().position(|req| !is_background_request(req))
    {
        *consecutive_interactive += 1;
        return queue.remove(index);
    }
    *consecutive_interactive = 0;
    queue.pop_front()
}

pub(super) enum PostOutcome {
    Continue,
    // Pending evidence must prevent settlement even if the Slack root is gone.
    Deferred,
}

#[cfg(test)]
mod priority_tests {
    use super::*;
    use std::collections::VecDeque;

    fn react(ts: &str) -> Request {
        Request::React {
            channel: "C1".into(),
            ts: ts.into(),
            name: "eyes",
        }
    }

    #[test]
    fn interactive_bypasses_background_without_starving_background() {
        let mut queue = VecDeque::new();
        queue.push_back(Request::Home);
        queue.push_back(Request::FollowReviews);
        for i in 0..10 {
            queue.push_back(react(&format!("t{i}")));
        }
        let mut streak = 0usize;
        let mut order = Vec::new();
        while let Some(req) = pop_prioritized(&mut queue, &mut streak) {
            match req {
                Request::Home => order.push("home".to_string()),
                Request::FollowReviews => order.push("follow".to_string()),
                Request::React { ts, .. } => order.push(ts),
                _ => unreachable!(),
            }
        }
        // First 8 interactive items run ahead of background in FIFO order;
        // item 9 lets Home run to prevent starvation; remaining 2 interactive then FollowReviews.
        assert_eq!(
            order,
            vec![
                "t0", "t1", "t2", "t3", "t4", "t5", "t6", "t7", "home", "t8", "t9", "follow"
            ]
        );
    }

    #[test]
    fn tech_pr_sync_stays_ahead_of_fixed_notice_in_background_fifo() {
        let mut queue = VecDeque::new();
        queue.push_back(Request::TechPr);
        queue.push_back(Request::FixedNotice {
            repo: "o/r".into(),
            number: 1,
            reviewer: "alice".into(),
            event: "e1".into(),
        });
        queue.push_back(react("r1"));
        let mut streak = 0usize;
        let mut order = Vec::new();
        while let Some(req) = pop_prioritized(&mut queue, &mut streak) {
            match req {
                Request::TechPr => order.push("tech_pr".to_string()),
                Request::FixedNotice { .. } => order.push("fixed_notice".to_string()),
                Request::React { ts, .. } => order.push(ts),
                _ => unreachable!(),
            }
        }
        assert_eq!(order, vec!["r1", "tech_pr", "fixed_notice"]);
    }
}
