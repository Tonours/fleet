//! The owner's Slack bot: the Web API client over `curl` and the Keychain.

pub mod api;
pub mod blocks;
mod catchup;
mod chief;
mod fixed;
mod followup;
pub use chief::CHANNEL_CONTEXT_REPLY;
pub mod intent;
pub mod quiet;
mod reaction;
pub mod redact;
pub(crate) mod review_request;
mod reviews;
pub(crate) use reviews::DIAGNOSTIC;
mod router;
pub mod say;
mod shortcut;
mod socket;
mod tech_pr;
mod tickets;
pub(crate) use tech_pr::WINDOW_MS as TECH_PR_WINDOW_MS;
pub use tickets::{ticket_reply, ticket_reply_key};
mod topo;
mod watch;
mod writer;

use super::asks::Asks;
use super::call_guard::named_loop;
use super::interruptions::{WINDOW_MS, select};
use super::proposals::Proposals;
use crate::config::schema::{SLACK_IMMEDIATE_CLASSES, SlackConfig};
use crate::config::superagent::SourcePolicy;
use crate::storage::db::{
    OwnerEvent, PrState, ProposalRecord, ProposalStatus, QuestionRecord, QuestionStatus, SlackKind,
    SlackPost, Storage, StorageError, ThreadPr, ThreadRecord, ThreadState,
};
use crate::time::{iso_string, now_ms, parse_ms};
use api::{SlackApi, TokenKind};
pub use chief::{
    CONTEXT_BUDGET_CHARS, ChiefDeps, HISTORY_BUDGET_CHARS, bounded_quoted, channel_reply, quoted,
};
pub use reviews::{
    ReviewActivityFn, ReviewApprovalFn, ReviewOrigin, ReviewPostedFn, ReviewStartFn, ReviewStarted,
};
use serde_json::Value;
pub use shortcut::ReviewShortcut;
use std::cell::{Cell, RefCell};
use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt;
use std::future::Future;
use std::hash::{Hash, Hasher};
use std::pin::Pin;
use std::rc::Rc;
use std::time::{Duration, Instant};
use tokio::sync::Notify;
use tokio::task::JoinHandle;
pub use topo::topo_blocks;

const DEFAULT_SWEEP_MS: u64 = 60_000;
const UNSURE_MS: i64 = 60_000;
const DRAIN_MS: u64 = 5_000;
const READER_STOP_MS: u64 = 3_000;

pub type SleepFn = Rc<dyn Fn(Duration) -> Pin<Box<dyn Future<Output = ()>>>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlackReason {
    NoToken,
    Auth,
    Network,
    SlackAsked,
}

impl SlackReason {
    pub fn as_str(self) -> &'static str {
        match self {
            SlackReason::NoToken => "no token",
            SlackReason::Auth => "auth",
            SlackReason::Network => "network",
            SlackReason::SlackAsked => "slack asked",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlackStatus {
    Off,
    Connecting,
    Connected,
    Disconnected(SlackReason),
}

impl fmt::Display for SlackStatus {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SlackStatus::Off => formatter.write_str("off"),
            SlackStatus::Connecting => formatter.write_str("connecting"),
            SlackStatus::Connected => formatter.write_str("connected"),
            SlackStatus::Disconnected(reason) => {
                write!(formatter, "disconnected: {}", reason.as_str())
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Accepted {
    Nothing,
    Shortcut(ReviewShortcut),
    Inbox {
        channel: String,
        ts: String,
    },
    Click {
        channel: String,
        message_ts: String,
        value: String,
        trigger_id: String,
    },
    Home,
    Reaction {
        channel: String,
        ts: String,
    },
    Submit {
        channel: String,
        ts: String,
        rev: i64,
        question: String,
        generation: String,
        text: String,
    },
}

pub type TopoFn =
    Rc<dyn Fn(Option<String>) -> Pin<Box<dyn Future<Output = Result<Option<Vec<Value>>, String>>>>>;

pub type EventFn =
    Rc<dyn Fn(OwnerEvent, String) -> Pin<Box<dyn Future<Output = Result<(), String>>>>>;

pub type StartFn = Rc<dyn Fn(Value) -> Pin<Box<dyn Future<Output = Result<String, String>>>>>;

pub type ControlFn = Rc<dyn Fn() -> Pin<Box<dyn Future<Output = Result<String, String>>>>>;

pub type ThreadFn = Rc<dyn Fn(String) -> Pin<Box<dyn Future<Output = Result<(), String>>>>>;

pub type ActivityFn = Rc<dyn Fn(&str) -> Vec<String>>;

/// What a `@fleet ticket` discussion gives its Slack thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TicketResult {
    /// The discussion has not resolved, or cannot be read now.
    Waiting,
    /// Linear cannot answer now about the reported `key`: the row keeps the key, so a
    /// keyless fix in the thread refuses even once the row expires, and stays pending.
    Retry { key: String },
    /// Nothing to post: the row settles `unavailable`.
    None,
    /// Linear has the reported `key` in a team no fleet project maps: nothing is posted,
    /// and the row keeps the key so a keyless fix in the thread still refuses.
    Unposted { key: String },
    /// Linear's identifier and URL of the reported `key`.
    Post {
        key: String,
        identifier: String,
        url: String,
    },
}

pub type TicketResultFn = Rc<dyn Fn(String) -> Pin<Box<dyn Future<Output = TicketResult>>>>;

/// The ticket a keyless `@fleet fix` discussion drafted, for Fleet to create.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FixDraft {
    pub team: String,
    pub title: String,
    pub description: String,
}

/// What a fix discussion gives so far.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TicketDraft {
    /// The discussion has not resolved.
    Waiting,
    /// It failed, or its report has no valid draft line.
    None,
    Draft(FixDraft),
}

/// How Linear answered the create of the issue Fleet asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FixCreateOutcome {
    Created(crate::storage::db::FixCreated),
    /// Linear explicitly did not create it.
    Refused,
    /// Fleet stopped before asking Linear: the owner's reply.
    Stopped(String),
    /// The answer was lost or unclear: the issue may exist.
    Unknown,
}

/// The issue Fleet asked Linear to create, read back by its id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FixLookup {
    Found {
        key: String,
        url: String,
    },
    Missing,
    /// Linear cannot answer now.
    Unknown,
}

/// The issue Fleet created for a keyless fix, as the take checks it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TakeFix {
    pub issue_id: String,
    /// The team id, title and description Linear returned on create.
    pub team_id: String,
    pub title: String,
    pub description: String,
    /// The ts of the owner's fix message.
    pub since: String,
    pub direct: bool,
}

type Boxed<T> = Pin<Box<dyn Future<Output = T>>>;

/// Whether only the owner still wrote the fix's Slack thread, read right before the grant.
pub type OwnerOnlyFn = Box<dyn FnOnce() -> Boxed<bool>>;

/// The Linear side of a keyless `@fleet fix`.
pub struct FixActions {
    /// The draft of the fix discussion `thread`.
    pub draft: Rc<dyn Fn(String) -> Boxed<TicketDraft>>,
    /// Checks the draft can be created before the fix's deadline (ts `since`): the team id,
    /// `None` while Linear cannot answer, or the owner's refusal.
    pub preflight: Rc<dyn Fn(FixDraft, String) -> Boxed<Result<Option<String>, String>>>,
    /// Creates the drafted issue with the id Fleet chose, in the team id, before the fix's
    /// deadline (ts `since`).
    pub create: Rc<dyn Fn(String, String, FixDraft, String) -> Boxed<FixCreateOutcome>>,
    /// Reads the issue Fleet asked for by its id.
    pub lookup: Rc<dyn Fn(String) -> Boxed<FixLookup>>,
    /// Takes the created issue; the reply text either way.
    pub take: Rc<dyn Fn(TakeFix, OwnerOnlyFn) -> Boxed<String>>,
}

pub struct SlackActions {
    pub asks: Rc<Asks>,
    pub act: EventFn,
    pub start: StartFn,
    pub review: ReviewStartFn,
    pub review_approval: ReviewApprovalFn,
    pub review_posted: ReviewPostedFn,
    pub review_activity: ReviewActivityFn,
    pub investigate: StartFn,
    /// Takes `{"ticket": KEY}` and answers the owner's `@fleet fix` as is.
    pub fix: StartFn,
    pub fix_ticket: FixActions,
    pub ticket_result: TicketResultFn,
    pub pause: ControlFn,
    pub resume: ControlFn,
    pub resolve: ThreadFn,
    pub relaunch: ThreadFn,
    pub activity: ActivityFn,
    pub proposals: Rc<Proposals>,
    pub topo: TopoFn,
    pub restart: Rc<dyn Fn() -> String>,
    pub chief: ChiefDeps,
}

pub struct SlackOptions {
    pub storage: Rc<Storage>,
    pub api: SlackApi,
    pub config: SlackConfig,
    /// `[council] auto-verdict`: a finished review approves or requests changes.
    pub auto_verdict: bool,
    pub source_policy: Option<SourcePolicy>,
    pub timezone: String,
    pub log: Rc<dyn Fn(&str)>,
    pub on_fatal: Rc<dyn Fn(&StorageError)>,
    pub now: Option<Rc<dyn Fn() -> i64>>,
    /// Monotonic milliseconds; the check of an uncertain send waits on it.
    pub mono: Option<Rc<dyn Fn() -> i64>>,
    pub sweep_ms: Option<u64>,
    pub sleep: Option<SleepFn>,
    pub actions: SlackActions,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    Post {
        kind: SlackKind,
        item: String,
        thread: Option<String>,
        generation: String,
    },
    Reconcile {
        kind: SlackKind,
        item: String,
        generation: String,
    },
    Render {
        channel: String,
        ts: String,
    },
    Reply {
        channel: String,
        thread_ts: String,
        parts: Vec<String>,
        style: ReplyStyle,
        ack: Option<Ack>,
        private: bool,
    },
    Blocks {
        channel: String,
        thread_ts: String,
        blocks: Vec<Value>,
        ack: Option<Ack>,
    },
    React {
        channel: String,
        ts: String,
        name: &'static str,
    },
    Unreact {
        channel: String,
        ts: String,
        name: &'static str,
    },
    OwnerUnreact {
        channel: String,
        ts: String,
    },
    Digest,
    Home,
    Watch,
    FollowReviews,
    TechPr,
    FixedNotice {
        repo: String,
        number: i64,
        reviewer: String,
        event: String,
    },
    Review {
        thread: String,
    },
    /// Reads a ticket discussion's result, on the review queue (it may call Linear).
    Ticket {
        thread: String,
    },
    /// Posts a ticket discussion's link in its Slack thread.
    TicketPost {
        thread: String,
        key: String,
        identifier: String,
        url: String,
    },
    Session {
        channel: String,
        thread_ts: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ack {
    pub channel: String,
    pub ts: String,
    pub ok: bool,
    pub status: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplyStyle {
    Markdown,
    Code,
    Plain,
}

impl Request {
    fn key(&self) -> Option<String> {
        match self {
            Request::Post {
                kind,
                item,
                generation,
                ..
            } => Some(format!("post:{kind}:{item}:{generation}")),
            Request::Reconcile {
                kind,
                item,
                generation,
            } => Some(format!("reconcile:{kind}:{item}:{generation}")),
            Request::Render { channel, ts } => Some(format!("render:{channel}:{ts}")),
            Request::Digest => Some("digest".to_string()),
            Request::Home => Some("home".to_string()),
            Request::Watch => Some("watch".to_string()),
            Request::FollowReviews => Some("follow-reviews".to_string()),
            Request::TechPr => Some("tech-pr".to_string()),
            Request::FixedNotice {
                repo,
                number,
                reviewer,
                event,
            } => Some(format!("fixed:{repo}:{number}:{reviewer}:{event}")),
            Request::Review { thread } => Some(format!("review-result:{thread}")),
            Request::Ticket { thread } => Some(format!("ticket:{thread}")),
            Request::TicketPost { thread, .. } => Some(format!("ticket-post:{thread}")),
            Request::Reply { .. }
            | Request::Blocks { .. }
            | Request::React { .. }
            | Request::Unreact { .. }
            | Request::OwnerUnreact { .. }
            | Request::Session { .. } => None,
        }
    }
}

pub(super) fn question_open(question: &QuestionRecord, generation: &str) -> bool {
    question.status == QuestionStatus::Open && question.opened.to_string() == generation
}

pub(super) fn proposal_open(proposal: &ProposalRecord, kind: SlackKind) -> bool {
    proposal.status
        == match kind {
            SlackKind::Unknown => ProposalStatus::Unknown,
            _ => ProposalStatus::Pending,
        }
}

pub(super) fn ready_pr<'a>(
    thread: &'a ThreadRecord,
    item: &str,
    generation: &str,
) -> Option<&'a ThreadPr> {
    thread.pr.as_ref().filter(|pr| {
        thread.pr_ready.as_deref() == Some(generation)
            && pr.state == PrState::Open
            && item == format!("{}:{}", thread.id, pr.number)
    })
}

pub(super) fn content_hash(message: &Value) -> u64 {
    let mut hasher = DefaultHasher::new();
    message["blocks"].to_string().hash(&mut hasher);
    hasher.finish()
}

pub struct Slack {
    storage: Rc<Storage>,
    api: SlackApi,
    config: SlackConfig,
    auto_verdict: bool,
    source_policy: Option<SourcePolicy>,
    timezone: String,
    log: Rc<dyn Fn(&str)>,
    on_fatal: Rc<dyn Fn(&StorageError)>,
    now: Rc<dyn Fn() -> i64>,
    mono: Rc<dyn Fn() -> i64>,
    started_mono: i64,
    /// When each open follow-up was last read, for those that are read less often.
    followup_reads: RefCell<HashMap<i64, i64>>,
    checks: RefCell<HashMap<(SlackKind, String, String), writer::Check>>,
    say_in_flight: RefCell<HashSet<String>>,
    say_checks: RefCell<HashMap<String, i64>>,
    say_seq: Cell<u64>,
    sweep_ms: u64,
    sleep: SleepFn,
    actions: SlackActions,
    token: RefCell<Option<String>>,
    bot_user: RefCell<Option<String>>,
    bot_id: RefCell<Option<String>>,
    dm: RefCell<Option<String>>,
    team_url: RefCell<Option<String>>,
    said: RefCell<HashMap<String, String>>,
    source_returns: RefCell<HashMap<String, Vec<shortcut::SourceReturn>>>,
    rendered: RefCell<HashMap<(String, String), u64>>,
    /// Reviews whose verdict reply has no thread to go to: the request's root
    /// message is gone. A restart forgets them and tries the reply once more.
    orphaned: RefCell<HashSet<String>>,
    queue: RefCell<VecDeque<Request>>,
    pending: RefCell<HashSet<String>>,
    /// The `(channel, root)` of the ticket starts running now.
    ticket_starts: RefCell<HashSet<(String, String)>>,
    in_flight: Cell<bool>,
    reactions_off: Cell<bool>,
    watch_dirty: Cell<bool>,
    last_call: Cell<Option<Instant>>,
    wake: Notify,
    stopped: Cell<bool>,
    status: Cell<SlackStatus>,
    reauth: Notify,
    stop_wake: Notify,
    chief_wake: Notify,
    writer: RefCell<Option<JoinHandle<()>>>,
    review_task: RefCell<Option<JoinHandle<()>>>,
    reviews: RefCell<VecDeque<Request>>,
    reviewing: Cell<bool>,
    review_wake: Notify,
    review_done: Notify,
    prepared: RefCell<Option<reviews::Prepared>>,
    timer: RefCell<Option<JoinHandle<()>>>,
    reader: RefCell<Option<JoinHandle<()>>>,
    incoming: RefCell<Vec<JoinHandle<()>>>,
    chief_task: RefCell<Option<JoinHandle<()>>>,
    sessions: RefCell<VecDeque<(String, String, &'static str)>>,
    session_sending: Cell<bool>,
    sessions_closed: Cell<bool>,
    sessions_open: RefCell<HashMap<(String, String), usize>>,
    session_wake: Notify,
    session_task: RefCell<Option<JoinHandle<()>>>,
}

pub fn create_slack(options: SlackOptions) -> Rc<Slack> {
    options
        .storage
        .review_followup
        .set(options.config.review_followup);
    let mono: Rc<dyn Fn() -> i64> = options.mono.unwrap_or_else(|| {
        let origin = Instant::now();
        Rc::new(move || i64::try_from(origin.elapsed().as_millis()).unwrap_or(i64::MAX))
    });
    Rc::new(Slack {
        started_mono: mono(),
        followup_reads: RefCell::default(),
        mono,
        checks: RefCell::new(HashMap::new()),
        say_in_flight: RefCell::new(HashSet::new()),
        say_checks: RefCell::new(HashMap::new()),
        say_seq: Cell::new(0),
        storage: options.storage,
        api: options.api,
        config: options.config,
        auto_verdict: options.auto_verdict,
        source_policy: options.source_policy,
        timezone: options.timezone,
        log: options.log,
        on_fatal: options.on_fatal,
        now: options.now.unwrap_or_else(|| Rc::new(now_ms)),
        sweep_ms: options.sweep_ms.unwrap_or(DEFAULT_SWEEP_MS),
        sleep: options
            .sleep
            .unwrap_or_else(|| Rc::new(|duration| Box::pin(tokio::time::sleep(duration)))),
        actions: options.actions,
        token: RefCell::new(None),
        bot_user: RefCell::new(None),
        bot_id: RefCell::new(None),
        dm: RefCell::new(None),
        team_url: RefCell::new(None),
        said: RefCell::new(HashMap::new()),
        source_returns: RefCell::new(HashMap::new()),
        rendered: RefCell::new(HashMap::new()),
        orphaned: RefCell::new(HashSet::new()),
        queue: RefCell::new(VecDeque::new()),
        pending: RefCell::new(HashSet::new()),
        ticket_starts: RefCell::new(HashSet::new()),
        in_flight: Cell::new(false),
        reactions_off: Cell::new(false),
        watch_dirty: Cell::new(true),
        last_call: Cell::new(None),
        wake: Notify::new(),
        stopped: Cell::new(false),
        status: Cell::new(SlackStatus::Connecting),
        reauth: Notify::new(),
        stop_wake: Notify::new(),
        chief_wake: Notify::new(),
        writer: RefCell::new(None),
        review_task: RefCell::new(None),
        reviews: RefCell::default(),
        reviewing: Cell::new(false),
        review_wake: Notify::new(),
        review_done: Notify::new(),
        prepared: RefCell::default(),
        timer: RefCell::new(None),
        reader: RefCell::new(None),
        incoming: RefCell::new(Vec::new()),
        chief_task: RefCell::new(None),
        sessions: RefCell::new(VecDeque::new()),
        session_sending: Cell::new(false),
        sessions_closed: Cell::new(false),
        sessions_open: RefCell::new(HashMap::new()),
        session_wake: Notify::new(),
        session_task: RefCell::new(None),
    })
}

async fn join_or_abort(slot: &RefCell<Option<JoinHandle<()>>>, ms: u64) {
    let handle = slot.borrow_mut().take();
    if let Some(mut handle) = handle
        && tokio::time::timeout(Duration::from_millis(ms), &mut handle)
            .await
            .is_err()
    {
        handle.abort();
        let _ = handle.await;
    }
}

impl Slack {
    pub fn enqueue(&self, request: Request) {
        if let Some(key) = request.key()
            && !self.pending.borrow_mut().insert(key)
        {
            return;
        }
        if matches!(
            request,
            Request::Review { .. } | Request::FollowReviews | Request::Ticket { .. }
        ) {
            self.reviews.borrow_mut().push_back(request);
            self.review_wake.notify_one();
            return;
        }
        self.queue.borrow_mut().push_back(request);
        self.wake.notify_one();
    }

    pub fn busy(&self) -> bool {
        self.in_flight.get()
            || self.reviewing.get()
            || !self.reviews.borrow().is_empty()
            || !self.queue.borrow().is_empty()
            || self.session_sending.get()
            || !self.sessions.borrow().is_empty()
    }

    fn once(&self, key: &str, line: &str) {
        if self.said.borrow().get(key).map(String::as_str) == Some(line) {
            return;
        }
        self.said
            .borrow_mut()
            .insert(key.to_string(), line.to_string());
        (self.log)(line);
    }

    fn forget(&self, key: &str) {
        self.said.borrow_mut().remove(key);
    }

    async fn keychain_token(&self, kind: TokenKind, service: &str) -> Option<String> {
        match self.api.token(kind, service).await {
            Ok(token) => {
                self.forget(kind.name());
                Some(token)
            }
            Err(note) => {
                self.once(kind.name(), &note);
                None
            }
        }
    }

    async fn bot_token(&self) -> Option<String> {
        if let Some(token) = self.token.borrow().clone() {
            return Some(token);
        }
        let token = self
            .keychain_token(TokenKind::Bot, &self.config.bot_keychain)
            .await?;
        *self.token.borrow_mut() = Some(token.clone());
        Some(token)
    }

    /// Whether both tokens are there: a result has nowhere to go without them.
    async fn reaches_slack(&self) -> bool {
        let unread = self.status.get() == SlackStatus::Disconnected(SlackReason::NoToken)
            && self.reader.borrow().is_some();
        !unread && self.bot_token().await.is_some()
    }

    fn drop_token(&self) {
        *self.token.borrow_mut() = None;
        *self.bot_user.borrow_mut() = None;
        *self.bot_id.borrow_mut() = None;
    }

    fn is_open(&self, post: &SlackPost) -> Result<bool, StorageError> {
        Ok(match post.kind {
            SlackKind::Question => self
                .storage
                .question(&post.item)?
                .is_some_and(|question| question_open(&question, &post.generation)),
            SlackKind::Proposal | SlackKind::Unknown => self
                .storage
                .proposal(&post.item)?
                .is_some_and(|proposal| proposal_open(&proposal, post.kind)),
            SlackKind::Event => self
                .storage
                .event(&post.item)?
                .is_some_and(|event| event.closed_at.is_none()),
            SlackKind::Ready => match &post.thread {
                Some(id) => self.storage.thread(id)?.is_some_and(|thread| {
                    ready_pr(&thread, &post.item, &post.generation).is_some()
                }),
                None => false,
            },
            SlackKind::Progress => self
                .storage
                .thread(&post.item)?
                .is_some_and(|thread| thread.state != ThreadState::Resolved),
            SlackKind::Review | SlackKind::Notice => false,
        })
    }

    fn progress_changed(&self, post: &SlackPost) -> Result<bool, StorageError> {
        if post.kind != SlackKind::Progress || post.closed_at.is_some() {
            return Ok(false);
        }
        let seen = self
            .rendered
            .borrow()
            .get(&(post.channel.clone(), post.ts.clone()))
            .copied();
        Ok(seen != Some(content_hash(&self.load(post)?.message)))
    }

    fn owes_render(&self, post: &SlackPost, now: i64) -> Result<bool, StorageError> {
        if post.rendered_rev < post.rev {
            return Ok(true);
        }
        let unsure = post
            .unsure_at
            .as_deref()
            .and_then(parse_ms)
            .is_some_and(|at| now - at > UNSURE_MS);
        Ok(unsure
            || (post.closed_at.is_none()
                && (post.kind == SlackKind::Ready || !self.is_open(post)?)))
    }

    async fn sweep_once(&self) -> Result<(), StorageError> {
        self.expire_source_returns();
        let pending = self.storage.pending_slack_reviews()?;
        // A review asked outside Slack settles without any Slack call, so a
        // missing token must not leave it pending.
        let (local, slack): (Vec<_>, Vec<_>) = pending
            .into_iter()
            .partition(|review| review.channel.is_empty());
        for review in local {
            self.enqueue(Request::Review {
                thread: review.thread,
            });
        }
        // A ticket reply expires without any Slack call, token or not.
        self.expire_tickets()?;
        if !self.reaches_slack().await {
            self.enqueue(Request::FollowReviews);
            return Ok(());
        }
        for review in slack {
            self.enqueue(Request::Review {
                thread: review.thread,
            });
        }
        for ticket in self.storage.pending_slack_tickets()? {
            self.enqueue(Request::Ticket {
                thread: ticket.thread,
            });
        }
        if self.config.silent_after.is_some() {
            self.enqueue(Request::Watch);
        }
        self.enqueue(Request::FollowReviews);
        let now = (self.now)();
        let selection = select(&self.storage, now)?;
        let known = self.storage.slack_post_keys()?;
        let posted = RefCell::new(HashSet::new());
        let want = |kind, item: String, thread: Option<String>, generation: String| {
            if !known.contains(&(kind, item.clone(), generation.clone())) {
                posted
                    .borrow_mut()
                    .insert((kind, item.clone(), generation.clone()));
                self.enqueue(Request::Post {
                    kind,
                    item,
                    thread,
                    generation,
                });
            }
        };
        for question in &selection.questions {
            want(
                SlackKind::Question,
                question.id.clone(),
                None,
                question.opened.to_string(),
            );
        }
        for thread in self.storage.undelivered_local_review_diagnostics()? {
            if !self.settle_local_error_sources(&thread).await? {
                continue;
            }
            want(
                SlackKind::Review,
                thread.clone(),
                Some(thread),
                DIAGNOSTIC.to_string(),
            );
        }
        let quiet_desktop = self.storage.desktop_quiet()?;
        for proposal in self.storage.owner_proposals()? {
            if quiet_desktop && proposal.status != ProposalStatus::Unknown {
                continue;
            }
            let kind = if proposal.status == ProposalStatus::Unknown {
                SlackKind::Unknown
            } else {
                SlackKind::Proposal
            };
            want(kind, proposal.id, None, String::new());
        }
        let minute = quiet::local_minute(now, &self.timezone);
        let held = self
            .config
            .quiet
            .is_some_and(|window| quiet::in_quiet(window, minute));
        for event in selection.routine_reports {
            if !held {
                want(SlackKind::Event, event.id, None, String::new());
            }
        }
        for event in selection.events {
            let class = quiet::class_of_event(&event);
            let immediate = SLACK_IMMEDIATE_CLASSES.contains(&class);
            if !immediate && self.config.mute.iter().any(|muted| muted == class) {
                continue;
            }
            // A digest sends a stored line that expiry cannot withdraw: never a recap.
            let recap = crate::daemon::recap::is_recap(&event);
            if !immediate && !recap && self.config.digest.iter().any(|digested| digested == class) {
                self.storage.capture_digest(
                    "event",
                    &event.id,
                    "",
                    &blocks::event_line(&event),
                    &iso_string(now),
                )?;
                continue;
            }
            if immediate || !held {
                want(SlackKind::Event, event.id, None, String::new());
            }
        }
        if !self.config.digest.is_empty() {
            let due = quiet::last_digest_due(now, &self.timezone, &self.config.digest_at);
            let due_at = iso_string(due);
            if self
                .storage
                .digest_pending()?
                .iter()
                .any(|line| line.4 < due_at)
                && !self.storage.digest_posted_since(&due_at)?
            {
                self.enqueue(Request::Digest);
            }
        }
        let listed = |classes: &[String]| classes.iter().any(|class| class == "progress");
        if !quiet_desktop
            && self.config.progress
            && !listed(&self.config.mute)
            && !listed(&self.config.digest)
            && !held
        {
            for thread in self
                .storage
                .progress_threads(&iso_string(now - WINDOW_MS))?
            {
                want(
                    SlackKind::Progress,
                    thread.id.clone(),
                    Some(thread.id),
                    String::new(),
                );
            }
        }
        for (kind, item, generation) in self.storage.slack_sending_keys()? {
            if !posted
                .borrow()
                .contains(&(kind, item.clone(), generation.clone()))
            {
                self.enqueue(Request::Reconcile {
                    kind,
                    item,
                    generation,
                });
            }
        }
        let posts = self.storage.slack_posts_to_check()?;
        let open: HashSet<_> = posts
            .iter()
            .filter(|p| p.kind == SlackKind::Progress && p.closed_at.is_none())
            .map(|p| (&p.channel, &p.ts))
            .collect();
        self.rendered
            .borrow_mut()
            .retain(|(channel, ts), _| open.contains(&(channel, ts)));
        for post in posts {
            if self.owes_render(&post, now)? || self.progress_changed(&post)? {
                self.enqueue(Request::Render {
                    channel: post.channel,
                    ts: post.ts,
                });
            }
        }
        if self.config.tech_pr_channel.is_some() {
            self.enqueue(Request::TechPr);
        }
        if self.config.fixed_notice && !held {
            for notice in self.storage.fixed_notices(&["due"])? {
                self.enqueue(Request::FixedNotice {
                    repo: notice.repo,
                    number: notice.number,
                    reviewer: notice.reviewer,
                    event: notice.event,
                });
            }
        }
        Ok(())
    }

    pub async fn sweep(&self) {
        if self.stopped.get() {
            return;
        }
        if let Err(error) = self.sweep_once().await {
            self.fatal(&error);
        }
    }

    fn fatal(&self, error: &StorageError) {
        if self.stopped.replace(true) {
            (self.log)(&format!("slack: stopped: {}", error.message()));
            return;
        }
        (self.on_fatal)(error);
    }

    pub fn start(self: &Rc<Self>) {
        if let Err(error) = self.storage.release_claims() {
            self.fatal(&error);
            return;
        }
        self.arm_reactions();
        let this = Rc::clone(self);
        *self.review_task.borrow_mut() = Some(tokio::task::spawn_local(named_loop(
            "slack_reviews",
            async move {
                this.run_reviews().await;
            },
        )));
        let this = Rc::clone(self);
        *self.writer.borrow_mut() = Some(tokio::task::spawn_local(named_loop(
            "slack_writer",
            async move {
                this.run_writer().await;
            },
        )));
        let this = Rc::clone(self);
        *self.chief_task.borrow_mut() = Some(tokio::task::spawn_local(named_loop(
            "slack_chief",
            async move {
                this.run_chief().await;
            },
        )));
        let this = Rc::clone(self);
        *self.session_task.borrow_mut() = Some(tokio::task::spawn_local(named_loop(
            "slack_sessions",
            async move {
                this.run_sessions().await;
            },
        )));
        let this = Rc::clone(self);
        self.incoming
            .borrow_mut()
            .push(tokio::task::spawn_local(async move { this.resume().await }));
        let this = Rc::clone(self);
        *self.timer.borrow_mut() = Some(tokio::task::spawn_local(named_loop(
            "slack_sweep",
            async move {
                loop {
                    this.sweep().await;
                    if this.stopped.get() {
                        return;
                    }
                    tokio::time::sleep(Duration::from_millis(this.sweep_ms)).await;
                }
            },
        )));
    }

    pub fn start_reader(self: &Rc<Self>) {
        let this = Rc::clone(self);
        *self.reader.borrow_mut() = Some(tokio::task::spawn_local(named_loop(
            "slack_reader",
            async move {
                this.run_reader().await;
            },
        )));
    }

    pub async fn stop(&self) {
        self.storage.review_followup.set(false);
        self.stopped.set(true);
        let timer = self.timer.borrow_mut().take();
        if let Some(handle) = timer {
            handle.abort();
            let _ = handle.await;
        }
        self.wake.notify_one();
        self.review_wake.notify_one();
        self.review_done.notify_one();
        self.stop_wake.notify_one();
        self.chief_wake.notify_one();
        join_or_abort(&self.reader, READER_STOP_MS).await;
        let incoming = std::mem::take(&mut *self.incoming.borrow_mut());
        for task in &incoming {
            task.abort();
        }
        for task in incoming {
            let _ = task.await;
        }
        join_or_abort(&self.chief_task, DRAIN_MS).await;
        let drain = tokio::time::Instant::now();
        join_or_abort(&self.review_task, DRAIN_MS).await;
        self.reviews.borrow_mut().clear();
        self.reviewing.set(false);
        let remaining = DRAIN_MS.saturating_sub(drain.elapsed().as_millis() as u64);
        join_or_abort(&self.writer, remaining).await;
        self.sessions_closed.set(true);
        self.session_wake.notify_one();
        join_or_abort(&self.session_task, DRAIN_MS).await;
        if let Err(error) = self.unwatch().await {
            self.fatal(&error);
        }
    }
}

#[cfg(test)]
mod health_shutdown_tests {
    use super::*;
    use crate::database::open_storage;
    use crate::health::Recorder;

    #[tokio::test(flavor = "current_thread")]
    async fn abort_waits_for_command_span_before_the_final_flush() {
        tokio::task::LocalSet::new()
            .run_until(async {
                let dir = tempfile::tempdir().unwrap();
                let path = dir.path().join("health.sqlite");
                let storage = open_storage(&path).unwrap();
                let recorder = Recorder::new(Rc::new(|_| {}), Rc::new(|| 0));
                storage.set_health_recorder(recorder.clone()).unwrap();
                let started = Rc::new(Notify::new());
                let ready = started.clone();
                let task = tokio::task::spawn_local(async move {
                    let _span = recorder.command("curl");
                    ready.notify_one();
                    std::future::pending::<()>().await;
                });
                started.notified().await;
                let slot = RefCell::new(Some(task));
                join_or_abort(&slot, 1).await;
                storage.close().unwrap();
                let reopened = Storage::open(path).unwrap();
                let m = reopened
                    .metrics("1970-01-01T00:00:00.000Z", "1970-01-01T00:00:00.001Z")
                    .unwrap()
                    .0;
                assert_eq!(m["health"]["command"]["curl"]["cancelled"], 1);
            })
            .await;
    }
}
