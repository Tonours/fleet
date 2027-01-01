//! Private owner operations have a separate capability and wire allowlist.
use crate::{Failure, Target, desktop::Cursor};
use serde::{Deserialize, Deserializer, Serialize, de::DeserializeOwned};

pub const STREAM: &str = "desktop-agent-stream";
pub const CHANGE: &str = "desktop-agent-change";

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AgentChangeFile {
    path: String,
    previous_path: Option<String>,
    status: String,
    additions: Option<u64>,
    deletions: Option<u64>,
    partial: bool,
    patch: Option<String>,
    binary: bool,
    too_large: bool,
    secret: bool,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AgentChange {
    version: u8,
    state: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    base: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    head: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    uncommitted: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    page: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    total: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    more: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    partial: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    files: Option<Vec<AgentChangeFile>>,
}

fn is_bidi(c: char) -> bool {
    matches!(
        c,
        '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
    )
}

fn clean_inline(text: &str, max_bytes: usize) -> bool {
    text.len() <= max_bytes && !text.chars().any(|c| c.is_control() || is_bidi(c))
}

fn clean_patch(text: &str) -> bool {
    let mut chars = 0usize;
    for c in text.chars() {
        if c == '\r' || is_bidi(c) || (c.is_control() && !matches!(c, '\n' | '\t')) {
            return false;
        }
        chars += 1;
        if chars > 4000 {
            return false;
        }
    }
    true
}

fn is_oid(text: &str) -> bool {
    matches!(text.len(), 40 | 64) && text.bytes().all(|b| b.is_ascii_hexdigit())
}

fn agent_change(value: serde_json::Value) -> Result<AgentChange, Failure> {
    let view: AgentChange = serde_json::from_value(value).map_err(|_| Failure::Invalid)?;
    let valid_state = view.version == 1
        && matches!(
            view.state.as_str(),
            "ok" | "refused" | "gone" | "unavailable"
        );
    if !valid_state {
        return Err(Failure::Invalid);
    }
    if view.state != "ok" {
        if view.at.is_some()
            || view.base.is_some()
            || view.head.is_some()
            || view.uncommitted.is_some()
            || view.page.is_some()
            || view.total.is_some()
            || view.more.is_some()
            || view.partial.is_some()
            || view.files.is_some()
        {
            return Err(Failure::Invalid);
        }
        return Ok(view);
    }
    if view.state == "ok" {
        let Some(files) = &view.files else {
            return Err(Failure::Invalid);
        };
        if !view.base.as_deref().is_some_and(is_oid)
            || !view.head.as_deref().is_some_and(is_oid)
            || !view.at.as_deref().is_some_and(|s| clean_inline(s, 64))
            || view.uncommitted.is_none()
            || !view.page.is_some_and(|p| (1..=150).contains(&p))
            || !view.total.is_some_and(|t| t <= 3000)
            || view.more.is_none()
            || view.partial.is_none()
            || files.len() > 20
            || !files.iter().all(|f| {
                clean_inline(&f.path, 1024)
                    && f.previous_path
                        .as_deref()
                        .is_none_or(|p| clean_inline(p, 1024))
                    && clean_inline(&f.status, 64)
                    && f.patch.as_deref().is_none_or(clean_patch)
                    && (!f.secret || f.patch.is_none())
            })
        {
            return Err(Failure::Invalid);
        }
    }
    Ok(view)
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Speaker {
    Task,
    Agent,
    Terminal,
    Outgoing,
    Incoming,
}

#[derive(Debug, Serialize, Deserialize)]
struct Line {
    id: String,
    at: i64,
    source: Speaker,
    peer: Option<String>,
    text: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Stream {
    lines: Vec<Line>,
    partial: bool,
    matched: bool,
    more: bool,
}

fn stream(value: serde_json::Value) -> Result<Stream, Failure> {
    let page: Stream = serde_json::from_value(value).map_err(|_| Failure::Invalid)?;
    let mut seen = std::collections::HashSet::new();
    if page.lines.len() > 60
        || (page.more && page.lines.is_empty())
        || !page.lines.iter().all(|l| {
            l.at > 0
                && l.at <= 8640000000000000
                && l.id.len() == 64
                && l.id.bytes().all(|b| b.is_ascii_hexdigit())
                && seen.insert(&l.id)
                && l.text.len() <= 65539
        })
        || !page.lines.windows(2).all(|p| p[0].at <= p[1].at)
    {
        return Err(Failure::Invalid);
    }
    Ok(page)
}

pub const AGENT: [&str; 2] = ["desktop-agent-history", "desktop-agent-message"];

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentTarget {
    thread: String,
    generation: String,
    root: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct AgentMessage {
    seq: u64,
    operation: String,
    thread: String,
    generation: String,
    mission: String,
    message: String,
    sent: i64,
    received: Option<i64>,
    reply: Option<String>,
    answered: Option<i64>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct AgentThread {
    seq: u64,
    thread: String,
    generation: String,
    root: String,
    sent: i64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct AgentEvent {
    seq: u64,
    at: String,
    kind: String,
    subject: String,
    text: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct AgentHistory {
    #[serde(default)]
    events: Vec<AgentEvent>,
    #[serde(default)]
    earlier: bool,
    #[serde(default)]
    threads: Vec<AgentThread>,
    messages: Vec<AgentMessage>,
    more: bool,
    live: bool,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct AgentReceipt {
    message: Option<AgentMessage>,
}

pub const ADVICE: [&str; 2] = ["desktop-advice", "desktop-approve-advice"];

/// Starts the Chief's context after the latest turn, negotiated apart from the dialogue.
pub const FRESH: &str = "desktop-fresh";

/// Stops the answer of one message, negotiated apart from the dialogue.
pub const STOP: &str = "desktop-stop";

/// The skills to name in a message, negotiated on their own: a peer without them still talks.
pub const SKILLS: &str = "desktop-skills";

pub const METHODS: [&str; 5] = [
    "desktop-conversation",
    "desktop-message",
    "desktop-operation",
    "desktop-read",
    "desktop-watch",
];

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub enum Request {
    #[serde(rename = "agent-stream")]
    AgentStream {
        epoch: String,
        target: AgentTarget,
        before: Option<String>,
    },
    #[serde(rename = "agent-change")]
    AgentChange {
        epoch: String,
        thread: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        page: Option<u32>,
    },
    #[serde(rename = "agent-history")]
    AgentHistory {
        epoch: String,
        target: Option<AgentTarget>,
        #[serde(rename = "eventBefore")]
        event_before: Option<u64>,
        before: Option<u64>,
    },
    #[serde(rename = "agent-message")]
    AgentMessage {
        epoch: String,
        target: AgentTarget,
        operation: String,
        message: Option<String>,
    },
    Attention(crate::attention::Request),
    Access(crate::access::Request),
    Blockages(crate::blockages::Request),
    Orders(crate::orders::Request),
    Line(crate::line::Request),
    Order(crate::line::Act),
    Jump(crate::jump::Request),
    Proposal(crate::proposals::Request),
    Review(Box<crate::review_request::Request>),
    Personal(crate::personal::Request),
    Proof(Box<crate::proofs::Request>),
    #[serde(rename = "proof-file")]
    ProofFile(Box<crate::proofs::Request>),
    Ticket(crate::missions::Request),
    Plan(crate::missions::Request),
    Decision {
        epoch: String,
        id: Option<String>,
        operation: Option<String>,
    },
    Answer {
        epoch: String,
        id: String,
        operation: String,
        revision: String,
        answers: Vec<crate::decisions::Answer>,
    },
    Conversation {
        epoch: String,
        conversation: Option<String>,
        open: Option<Subject>,
        before: Option<u64>,
        offset: Option<u64>,
    },
    Message {
        epoch: String,
        conversation: String,
        operation: String,
        previous: u64,
        message: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        profile: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fingerprint: Option<String>,
    },
    Fresh {
        epoch: String,
        conversation: String,
    },
    Stop {
        epoch: String,
        operation: String,
    },
    Skills {},
    Advice {
        epoch: String,
        thread: String,
        operation: String,
    },
    #[serde(rename = "approve-advice")]
    ApproveAdvice {
        epoch: String,
        operation: String,
        revision: String,
    },
    Operation {
        epoch: String,
        operation: String,
    },
    Read {
        cursor: Cursor,
        space: String,
        mark: bool,
        from: Option<u64>,
        /// Sent only with a page the daemon returned, so an older daemon never sees it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        through: Option<Cursor>,
    },
    Watch {
        epoch: String,
        change: Change,
    },
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Subject {
    pub root: Option<String>,
    pub thread: Option<String>,
    pub key: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum Change {
    Policy {
        quiet: bool,
    },
    Start {
        conversation: String,
        thread: String,
        deadline: Option<i64>,
        source: Option<String>,
        action: Option<String>,
    },
    Stop {
        conversation: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LiveStep {
    pub id: String,
    pub kind: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    pub status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LiveProgress {
    #[serde(default)]
    pub steps: Vec<LiveStep>,
    #[serde(default)]
    pub text: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Turn {
    pub seq: u64,
    pub operation: String,
    pub conversation: String,
    pub previous: u64,
    pub message: String,
    pub recipient: String,
    pub sent: i64,
    pub state: State,
    pub reply: Option<String>,
    pub finished: Option<i64>,
    #[serde(default, rename = "profileIdentity")]
    pub profile_identity: Option<ProfileIdentity>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub live: Option<LiveProgress>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub steps: Option<Vec<LiveStep>>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum State {
    Pending,
    Answered,
    Failed,
    Interrupted,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Summary {
    at: i64,
    text: String,
}
#[derive(Debug, Serialize, Deserialize)]
pub struct Topic {
    id: String,
    label: String,
}
#[derive(Debug, Serialize, Deserialize)]
pub struct Watch {
    conversation: String,
    thread: String,
    label: String,
    deadline: Option<i64>,
    source: Option<String>,
    action: Option<String>,
    checked: i64,
    success: i64,
    state: String,
    alert: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum MessageUnavailable {
    NoDefaultProfile,
    UnknownProfile,
    IsolationUnverified,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MessageCapability {
    pub version: u8,
    pub available: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<MessageUnavailable>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_identity: Option<ProfileIdentity>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProfileIdentity {
    pub id: String,
    pub provider: String,
    pub model: String,
    pub fingerprint: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ProfileOption {
    pub id: String,
    pub provider: String,
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(default)]
    pub default: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message_capability: Option<MessageCapability>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    pub id: String,
    label: String,
    root: Option<String>,
    parent: Option<String>,
    available: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message_capability: Option<MessageCapability>,
    pub turns: Vec<Turn>,
    more: bool,
    index: Vec<Topic>,
    more_index: bool,
    quiet: bool,
    watches: Vec<Watch>,
    reviews: Option<Vec<crate::review_request::Watch>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub profiles: Vec<ProfileOption>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "beside"
    )]
    answers: Option<Vec<Answered>>,
}
#[derive(Debug, Serialize, Deserialize)]
pub struct Proposal {
    pub revision: String,
    pub instruction: String,
    pub effect: String,
    pub targets: Vec<String>,
}
#[derive(Debug, Serialize, Deserialize)]
pub struct Outcome {
    pub proposal: Option<Proposal>,
    pub root: Option<String>,
    pub deliveries: Option<std::collections::BTreeMap<String, String>>,
    pub turn: Option<Turn>,
}
#[derive(Debug, Serialize, Deserialize)]
pub struct Reading {
    from: u64,
    summary: Option<String>,
    #[serde(default)]
    autonomous: u64,
    archive: Vec<Summary>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    page: Option<ReturnPage>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "beside"
    )]
    decided: Option<Decided>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "beside"
    )]
    moved: Option<Moved>,
}

/// Answers of the owner one page may carry, as the daemon cuts them there.
const ANSWERS: usize = 200;

/// Decisions one reading may carry. The daemon has at most the twenty facts of its page.
const LISTED: usize = 50;

/// Agents one interval may carry, as the daemon ends it there.
const MOVED: usize = 100;

/// A list the daemon adds beside a page.
trait Beside: DeserializeOwned {
    const NAME: &'static str;
    fn fits(&self) -> bool;
}

/// Drops a malformed list, so that the page beside it still shows. The log names the list and
/// never carries its texts.
fn beside<'de, D: Deserializer<'de>, T: Beside>(from: D) -> Result<Option<T>, D::Error> {
    let Some(value) = Option::<serde_json::Value>::deserialize(from)? else {
        return Ok(None);
    };
    let list = serde_json::from_value(value).ok().filter(T::fits);
    if list.is_none() {
        eprintln!("fleet-desktop: dropped a malformed list: {}", T::NAME);
    }
    Ok(list)
}

/// A field that can be null is there all the same. Without this, serde reads one that is absent as null.
fn nullable<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    from: D,
) -> Result<Option<T>, D::Error> {
    Option::deserialize(from)
}

/// What the owner answered, with its question. Answers of one decision were sent at once. No agent
/// waits for an answer without a state.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Answered {
    id: String,
    decision: String,
    at: String,
    #[serde(deserialize_with = "nullable")]
    thread: Option<String>,
    #[serde(deserialize_with = "nullable")]
    asker: Option<String>,
    question: String,
    answer: String,
    #[serde(deserialize_with = "nullable")]
    state: Option<Delivery>,
}

/// What became of an answer, in the words of its receipt.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Delivery {
    Delivered,
    Pending,
    Unreachable,
}

/// What was decided for the owner between two readings.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Decided {
    proposals: u64,
    items: Vec<DecidedItem>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DecidedItem {
    id: String,
    at: String,
    by: Author,
    #[serde(deserialize_with = "nullable")]
    thread: Option<String>,
    #[serde(deserialize_with = "nullable")]
    asker: Option<String>,
    question: String,
    answer: String,
    #[serde(deserialize_with = "nullable")]
    why: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Author {
    Chief,
    Coordinator,
    Specialist,
}

/// What moved between two readings.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Moved {
    since: String,
    through: Cursor,
    more: bool,
    gap: bool,
    deleted: u64,
    prs: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pulls: Option<Vec<MovedPull>>,
    threads: Vec<MovedThread>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MovedPull {
    url: String,
    subject: String,
    at: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MovedThread {
    thread: String,
    root: String,
    label: String,
    state: AgentState,
    resolution: Option<Resolution>,
    failed: bool,
    last: u64,
    at: String,
    pr: Option<MovedPr>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AgentState {
    Starting,
    Working,
    Blocked,
    Sleeping,
    Resolved,
    Failed,
}

/// What ended a closed agent.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Resolution {
    Merged,
    Closed,
    Done,
    Owner,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MovedPr {
    number: u64,
    state: PrState,
    url: String,
    title: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PrState {
    Open,
    Merged,
    Closed,
}

impl Beside for Vec<Answered> {
    const NAME: &'static str = "answers";
    fn fits(&self) -> bool {
        distinct(ANSWERS, self.iter().map(|a| &a.id))
            && self.iter().all(|a| {
                identified(&a.decision)
                    && dated(&a.at)
                    && named(a.thread.iter().chain(&a.asker))
                    && written([&a.question, &a.answer])
            })
    }
}

impl Beside for Decided {
    const NAME: &'static str = "decided";
    fn fits(&self) -> bool {
        distinct(LISTED, self.items.iter().map(|i| &i.id))
            && self.items.iter().all(|i| {
                dated(&i.at)
                    && named(i.thread.iter().chain(&i.asker))
                    && written([&i.question, &i.answer])
                    && written(&i.why)
            })
    }
}

fn identified(id: &str) -> bool {
    !id.is_empty() && id.chars().count() <= 128
}

impl Beside for Moved {
    const NAME: &'static str = "moved";
    fn fits(&self) -> bool {
        distinct(MOVED, self.threads.iter().map(|t| &t.thread))
            && self.pulls.as_ref().is_none_or(|ps| {
                ps.len() <= MOVED
                    && ps
                        .iter()
                        .all(|p| named([&p.url, &p.subject]) && dated(&p.at))
            })
            && dated(&self.since)
            && self.threads.iter().all(|t| {
                t.last <= self.through.seq
                    && dated(&t.at)
                    && named([&t.root, &t.label])
                    && named(t.pr.iter().flat_map(|pr| pr.title.iter().chain([&pr.url])))
            })
    }
}

fn distinct<'a>(most: usize, mut ids: impl Iterator<Item = &'a String>) -> bool {
    let mut seen = std::collections::HashSet::new();
    ids.all(|id| identified(id) && seen.insert(id)) && seen.len() <= most
}

/// An RFC 3339 instant in UTC, as the daemon writes it. The app drops in silence a list with a
/// date it cannot read, so this refuses it first.
fn dated(at: &str) -> bool {
    let shape: String = at
        .chars()
        .map(|c| if c.is_ascii_digit() { '0' } else { c })
        .collect();
    let fraction = shape
        .strip_prefix("0000-00-00T00:00:00")
        .and_then(|end| end.strip_suffix('Z'));
    let digits = |f: &str| !f.is_empty() && f.bytes().all(|b| b == b'0');
    if at.len() > 40
        || !fraction.is_some_and(|f| f.is_empty() || f.strip_prefix('.').is_some_and(digits))
    {
        return false;
    }
    let part = |from: usize, to: usize| at[from..to].parse::<u32>().unwrap_or(0);
    let (year, month, day) = (part(0, 4), part(5, 7), part(8, 10));
    let days = match month {
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => 0,
    };
    (1..=days).contains(&day) && part(11, 13) < 24 && part(14, 16) < 60 && part(17, 19) < 60
}

fn named<'a>(names: impl IntoIterator<Item = &'a String>) -> bool {
    names
        .into_iter()
        .all(|n| !n.is_empty() && n.chars().count() <= 256)
}

fn written<'a>(texts: impl IntoIterator<Item = &'a String>) -> bool {
    texts.into_iter().all(|t| t.chars().count() <= 2000)
}

/// Facts a page may carry, as the daemon reads at most one more to tell truncation.
const PAGE_FACTS: usize = 20;

/// The first facts of a return interval. Closed and bounded: an unknown shape fails the read.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReturnPage {
    version: u8,
    from: u64,
    through: Cursor,
    has_more: bool,
    gap: bool,
    summary: Option<String>,
    shown: u64,
    total: u64,
    groups: Vec<ReturnGroup>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReturnGroup {
    key: String,
    kind: SubjectKind,
    label: String,
    actor: Option<String>,
    check: Option<String>,
    facts: Vec<ReturnFact>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReturnFact {
    seq: u64,
    at: String,
    category: Category,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SubjectKind {
    Thread,
    Proposal,
    Question,
    Mission,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Category {
    Relaunch,
    Approved,
    Rejected,
    Settled,
    Answered,
    Resolved,
    Decision,
    Progress,
    Failure,
    Update,
    Unclassified,
}

impl Reading {
    /// A page must stay within its interval, its bound and its closed labels.
    fn valid(&self) -> bool {
        let Some(page) = &self.page else {
            return true;
        };
        let facts: Vec<&ReturnFact> = page.groups.iter().flat_map(|g| &g.facts).collect();
        let mut seqs: Vec<u64> = facts.iter().map(|f| f.seq).collect();
        seqs.sort_unstable();
        seqs.dedup();
        page.version == 1
            && page.from == self.from
            && page.through.seq >= page.from
            && facts.len() <= PAGE_FACTS
            && seqs.len() == facts.len()
            && page.shown == facts.len() as u64
            && page.shown <= page.total
            && page.has_more == (page.shown < page.total)
            && (page.shown == 0 || page.summary.as_ref().is_some_and(|s| !s.trim().is_empty()))
            && (!page.has_more || facts.len() == PAGE_FACTS)
            && page
                .summary
                .as_ref()
                .is_none_or(|s| s.chars().count() <= 300)
            && seqs.first().is_none_or(|first| *first > page.from)
            && seqs.last().is_none_or(|last| *last <= page.through.seq)
            && (!page.has_more || seqs.last() == Some(&page.through.seq))
            && facts.iter().all(|f| f.at.len() <= 40)
            && page.groups.iter().all(ReturnGroup::valid)
    }
}

impl ReturnGroup {
    fn valid(&self) -> bool {
        let hex = |s: &str| {
            s.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        };
        let pseudonym = self.label.split_once(' ').is_some_and(|(word, tag)| {
            let expected = match self.kind {
                SubjectKind::Thread => "Fil",
                SubjectKind::Proposal => "Proposition",
                SubjectKind::Question => "Question",
                SubjectKind::Mission => "Mission",
            };
            word == expected && tag.len() == 6 && hex(tag) && self.key.starts_with(tag)
        });
        let slug = self.kind == SubjectKind::Thread
            && self.label.len() <= 80
            && self
                .label
                .bytes()
                .next()
                .is_some_and(|b| b.is_ascii_alphanumeric())
            && self
                .label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'));
        self.key.len() == 12
            && hex(&self.key)
            && (pseudonym || slug)
            && self.actor.is_none()
            && self.check.is_none()
            && !self.facts.is_empty()
    }
}
#[derive(Debug, Serialize, Deserialize)]
pub struct Attention {
    quiet: bool,
    watches: Vec<Watch>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fresh {
    version: u8,
    fresh: u64,
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum Reply {
    AgentStream(Stream),
    AgentChange(Box<AgentChange>),
    AgentHistory(AgentHistory),
    AgentMessage(Box<AgentReceipt>),
    Queue(Box<crate::attention::Reply>),
    Access(Box<crate::access::Reply>),
    Blockages(Box<crate::blockages::Reply>),
    Orders(Box<crate::orders::Reply>),
    Line(Box<crate::line::Reply>),
    Done(crate::line::Done),
    Jump(crate::jump::Reply),
    Proposal(Box<crate::proposals::Proposal>),
    Review(Box<crate::review_request::View>),
    Personal(Box<crate::personal::View>),
    Proof(Box<crate::proofs::View>),
    ProofFile(crate::proofs::Chunk),
    Mission(Box<crate::missions::View>),
    Decision(crate::decisions::ResultView),
    Page(Page),
    Outcome(Outcome),
    Reading(Reading),
    Attention(Attention),
    Fresh(Fresh),
    Skills(Skills),
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Skill {
    name: String,
    description: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Skills {
    skills: std::collections::BTreeMap<String, Vec<Skill>>,
}

/// A read reply, refused whole when its page is malformed.
fn reading(result: serde_json::Value) -> Result<Reading, Failure> {
    serde_json::from_value::<Reading>(result)
        .ok()
        .filter(Reading::valid)
        .ok_or(Failure::Invalid)
}

pub async fn exchange(target: Target, request: Request) -> Result<Reply, Failure> {
    let valid = match &request {
        Request::AgentChange { thread, page, .. } => {
            !thread.is_empty() && thread.len() <= 128 && page.is_none_or(|p| (1..=150).contains(&p))
        }
        Request::Attention(request) => request.valid(),
        Request::Access(request) => request.valid(),
        Request::Blockages(request) => request.valid(),
        Request::Orders(request) => request.valid(),
        Request::Line(request) => request.valid(),
        Request::Order(act) => act.valid(),
        Request::Jump(request) => request.valid(),
        Request::Proposal(request) => request.valid(),
        _ => true,
    };
    if !valid {
        return Err(Failure::Rejected);
    }
    let value = serde_json::to_value(&request).map_err(|_| Failure::Invalid)?;
    let (key, params) = value
        .as_object()
        .and_then(|o| o.iter().next())
        .ok_or(Failure::Invalid)?;
    let (method, params) = match &request {
        Request::Jump(_) => (crate::jump::METHOD.to_owned(), params.clone()),
        Request::Proposal(request) => {
            let (method, params) = request.call();
            (method.to_owned(), params)
        }
        _ => (format!("desktop-{key}"), params.clone()),
    };
    let result = crate::call(target, &method, params).await?;
    match request {
        Request::AgentStream { .. } => return stream(result).map(Reply::AgentStream),
        Request::AgentChange { .. } => {
            return agent_change(result).map(|view| Reply::AgentChange(Box::new(view)));
        }
        Request::AgentHistory { .. } => serde_json::from_value(result).map(Reply::AgentHistory),
        Request::AgentMessage { .. } => serde_json::from_value(result).map(Reply::AgentMessage),
        Request::Attention(request) => {
            return crate::attention::reading(&request, result)
                .map(|reply| Reply::Queue(Box::new(reply)));
        }
        Request::Access(request) => {
            return crate::access::reading(&request, result)
                .map(|reply| Reply::Access(Box::new(reply)));
        }
        Request::Blockages(request) => {
            return crate::blockages::reading(&request, result)
                .map(|reply| Reply::Blockages(Box::new(reply)));
        }
        Request::Orders(request) => {
            return crate::orders::reading(&request, result)
                .map(|reply| Reply::Orders(Box::new(reply)));
        }
        Request::Line(request) => {
            return crate::line::reading(&request, result)
                .map(|reply| Reply::Line(Box::new(reply)));
        }
        Request::Order(act) => return crate::line::done(&act, result).map(Reply::Done),
        Request::Jump(request) => return crate::jump::reading(&request, result).map(Reply::Jump),
        Request::Proposal(request) => {
            return crate::proposals::reading(&request, result)
                .map(|reply| Reply::Proposal(Box::new(reply)));
        }
        Request::Review(_) => serde_json::from_value(result).map(Reply::Review),
        Request::Personal(_) => serde_json::from_value(result).map(Reply::Personal),
        Request::Proof(_) => serde_json::from_value(result).map(Reply::Proof),
        Request::ProofFile(_) => serde_json::from_value(result).map(Reply::ProofFile),
        Request::Ticket(_) | Request::Plan(_) => serde_json::from_value(result).map(Reply::Mission),
        Request::Decision { .. } | Request::Answer { .. } => {
            serde_json::from_value(result).map(Reply::Decision)
        }
        Request::Conversation { .. } => serde_json::from_value(result).map(Reply::Page),
        Request::Fresh { .. } => serde_json::from_value(result).map(Reply::Fresh),
        Request::Skills {} => serde_json::from_value(result).map(Reply::Skills),
        Request::Advice { .. }
        | Request::ApproveAdvice { .. }
        | Request::Message { .. }
        | Request::Stop { .. }
        | Request::Operation { .. } => serde_json::from_value(result).map(Reply::Outcome),
        Request::Read { .. } => return reading(result).map(Reply::Reading),
        Request::Watch { .. } => serde_json::from_value(result).map(Reply::Attention),
    }
    .map_err(|_| Failure::Invalid)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn turn_and_reading_preserve_live_steps_and_autonomous_counts() {
        let pending_json = json!({
            "seq": 1,
            "operation": "op-1",
            "conversation": "global",
            "previous": 0,
            "message": "Point flotte",
            "recipient": "chief-of-staff",
            "sent": 1000,
            "state": "pending",
            "reply": null,
            "finished": null,
            "live": {
                "steps": [
                    { "id": "t1", "kind": "thinking", "title": "Réflexion", "detail": "Analyse...", "status": "running" },
                    { "id": "u1", "kind": "tool", "title": "$ fleet topo", "detail": "ok", "status": "done" }
                ],
                "text": "En cours"
            },
            "steps": null
        });
        let turn: Turn = serde_json::from_value(pending_json).expect("pending turn deserializes");
        let serialized = serde_json::to_value(&turn).expect("serializes");
        assert_eq!(serialized["live"]["text"], "En cours");
        assert_eq!(serialized["live"]["steps"].as_array().unwrap().len(), 2);
        assert!(serialized.get("steps").is_none());

        let reading: Reading = serde_json::from_value(json!({
            "from": 10,
            "summary": "Depuis ta dernière lecture, 2 résolutions autonomes.",
            "autonomous": 2,
            "archive": []
        }))
        .expect("reading deserializes");
        let r_out = serde_json::to_value(&reading).expect("reading serializes");
        assert_eq!(r_out["autonomous"], 2);

        // Older daemon without `autonomous`, `live`, or `steps` still deserializes cleanly.
        let legacy: Reading = serde_json::from_value(json!({
            "from": 5,
            "summary": null,
            "archive": []
        }))
        .expect("legacy reading deserializes");
        assert_eq!(legacy.autonomous, 0);
    }

    #[test]
    fn agent_change_validates_states_and_file_bounds() {
        for s in ["refused", "gone", "unavailable"] {
            assert!(agent_change(json!({"version": 1, "state": s})).is_ok());
        }
        assert!(agent_change(json!({"version": 1, "state": "other"})).is_err());
        let ok = json!({
            "version": 1,
            "state": "ok",
            "at": "2026-12-31T00:00:00.000Z",
            "base": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            "head": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
            "uncommitted": true,
            "page": 1,
            "total": 1,
            "more": false,
            "partial": false,
            "files": [{
                "path": "src/a.rs",
                "previousPath": null,
                "status": "modified",
                "additions": 1,
                "deletions": 0,
                "partial": false,
                "patch": "@@ -1 +1,2 @@\n+x",
                "binary": false,
                "tooLarge": false,
                "secret": false
            }]
        });
        assert!(agent_change(ok.clone()).is_ok());
        let mut oversized = ok.clone();
        oversized["files"][0]["patch"] = json!("x".repeat(4001));
        assert!(agent_change(oversized).is_err());
        let mut bidi_path = ok.clone();
        bidi_path["files"][0]["path"] = json!("src/\u{202E}a.rs");
        assert!(agent_change(bidi_path).is_err());
        let mut bidi_patch = ok.clone();
        bidi_patch["files"][0]["patch"] = json!("@@ -1 +1 @@\n+\u{2066}x");
        assert!(agent_change(bidi_patch).is_err());
        let mut ctrl_patch = ok.clone();
        ctrl_patch["files"][0]["patch"] = json!("@@ -1 +1 @@\n+\x1b[31mx");
        assert!(agent_change(ctrl_patch).is_err());
        let mut secret_leak = ok.clone();
        secret_leak["files"][0]["secret"] = json!(true);
        assert!(agent_change(secret_leak).is_err());
        let mut unknown_top = ok.clone();
        unknown_top["extra"] = json!(1);
        assert!(agent_change(unknown_top).is_err());
        let mut unknown_file = ok.clone();
        unknown_file["files"][0]["extra"] = json!(1);
        assert!(agent_change(unknown_file).is_err());
        assert!(agent_change(json!({"version": 1, "state": "refused", "files": []})).is_err());
        assert!(agent_change(json!({"version": 1, "state": "gone", "extra": true})).is_err());
        let mut too_many = ok;
        too_many["files"] = json!(vec![too_many["files"][0].clone(); 21]);
        assert!(agent_change(too_many).is_err());
    }

    fn paged(facts: u64, more: bool) -> serde_json::Value {
        let through = if more { 10 + facts } else { 40 };
        json!({
            "version": 1, "from": 10, "summary": "Depuis ta dernière lecture, 25 changements sur les décisions.",
            "autonomous": 0, "archive": [],
            "page": {
                "version": 1, "from": 10,
                "through": { "epoch": "e1", "seq": through, "witness": "w" },
                "hasMore": more, "gap": false,
                "summary": "Depuis ta dernière lecture, 20 changements sur les décisions.",
                "shown": facts, "total": if more { 25 } else { facts },
                "groups": [{
                    "key": "0123456789ab", "kind": "thread", "label": "portail-ci",
                    "actor": null, "check": null,
                    "facts": (1..=facts).map(|i| json!({"seq": 10 + i, "at": "2026-12-15T09:00:00Z", "category": "relaunch"})).collect::<Vec<_>>()
                }]
            }
        })
    }

    #[test]
    fn a_return_page_is_typed_bounded_and_closed() {
        let reply = reading(paged(20, true)).expect("a full page passes");
        let out = serde_json::to_value(&reply).unwrap();
        assert_eq!(out["page"]["through"]["seq"], 30);
        assert_eq!(out["page"]["hasMore"], true);
        assert_eq!(
            out["page"]["groups"][0]["facts"][19]["category"],
            "relaunch"
        );
        assert!(reading(paged(3, false)).is_ok());

        let legacy = reading(json!({"from": 10, "summary": null, "archive": []})).unwrap();
        assert!(serde_json::to_value(&legacy).unwrap().get("page").is_none());

        let mutate = |edit: fn(&mut serde_json::Value)| {
            let mut value = paged(20, true);
            edit(&mut value);
            reading(value).is_err()
        };
        assert!(mutate(|v| v["page"]["version"] = json!(2)));
        assert!(mutate(|v| v["page"]["from"] = json!(9)));
        assert!(mutate(|v| v["page"]["extra"] = json!(1)));
        assert!(mutate(
            |v| v["page"]["groups"][0]["facts"][0]["category"] = json!("verified")
        ));
        assert!(mutate(
            |v| v["page"]["groups"][0]["facts"][0]["text"] = json!("free prose")
        ));
        assert!(mutate(|v| v["page"]["groups"][0]["kind"] = json!("repo")));
        assert!(mutate(
            |v| v["page"]["groups"][0]["label"] = json!("/home/owner/secret")
        ));
        assert!(mutate(
            |v| v["page"]["groups"][0]["label"] = json!("Mission 0123ab")
        ));
        assert!(mutate(|v| v["page"]["groups"][0]["actor"] = json!("Fleet")));
        assert!(mutate(|v| v["page"]["groups"][0]["key"] = json!("team:t1")));
        assert!(mutate(|v| v["page"]["through"]["seq"] = json!(31)));
        assert!(mutate(|v| v["page"]["shown"] = json!(19)));
        assert!(mutate(|v| v["page"]["hasMore"] = json!(false)));
        assert!(mutate(|v| v["page"]["total"] = json!(20)));
        assert!(mutate(|v| v["page"]["summary"] = json!(null)));
        assert!(mutate(|v| v["page"]["summary"] = json!("  ")));
        assert!(mutate(
            |v| v["page"]["groups"][0]["facts"][0]["seq"] = json!(10)
        ));
        assert!(mutate(
            |v| v["page"]["groups"][0]["facts"][1]["seq"] = json!(11)
        ));
        assert!(mutate(|v| {
            let facts = v["page"]["groups"][0]["facts"].as_array_mut().unwrap();
            facts.push(json!({"seq": 31, "at": "x", "category": "update"}));
        }));
        let mut pseudonym = paged(1, false);
        pseudonym["page"]["groups"][0]["label"] = json!("Fil 012345");
        assert!(reading(pseudonym).is_ok());
    }

    /// What both lists tell of a question.
    fn exchange() -> serde_json::Value {
        json!({
            "id": "q1", "at": "2026-12-24T08:12:00.000Z", "thread": "t1", "asker": "export-csv",
            "question": "Virgule ou point-virgule ?", "answer": "Un point-virgule"
        })
    }

    fn answered() -> serde_json::Value {
        let mut item = exchange();
        item["decision"] = json!("q1");
        item["state"] = json!("pending");
        item
    }

    fn decided() -> serde_json::Value {
        let mut chief = exchange();
        chief["by"] = json!("chief");
        chief["why"] = json!("Les tableurs français l'ouvrent.");
        let mut other = exchange();
        other["id"] = json!("q2");
        other["by"] = json!("coordinator");
        for field in ["thread", "asker", "why"] {
            other[field] = json!(null);
        }
        json!({ "proposals": 4, "items": [chief, other] })
    }

    fn moved() -> serde_json::Value {
        json!({
            "since": "2026-12-23T18:00:00.000Z",
            "through": { "epoch": "e1", "seq": 40, "witness": "w40" },
            "more": true, "gap": false, "deleted": 3, "prs": 2,
            "threads": [
                { "thread": "t1", "root": "t0", "label": "export-csv", "state": "working",
                  "resolution": null, "failed": true, "last": 40, "at": "2026-12-24T07:10:00.000Z",
                  "pr": { "number": 12, "state": "open", "url": "https://github.com/demo/api/pull/12",
                          "title": "feat: export the invoices" } },
                { "thread": "t2", "root": "t2", "label": "keyboard", "state": "resolved",
                  "resolution": "done", "failed": false, "last": 38, "at": "2026-12-24T06:40:00.000Z",
                  "pr": null }
            ]
        })
    }

    fn global(answers: Option<serde_json::Value>) -> serde_json::Value {
        let mut page = json!({
            "id": "global", "label": "Fleet", "root": null, "parent": null, "available": true,
            "turns": [], "more": false, "index": [], "moreIndex": false, "quiet": false,
            "watches": [], "reviews": []
        });
        if let Some(answers) = answers {
            page["answers"] = answers;
        }
        page
    }

    #[test]
    fn what_was_decided_and_answered_round_trips() {
        let mut value = paged(3, false);
        value["decided"] = decided();
        let out = serde_json::to_value(reading(value).unwrap()).unwrap();
        assert_eq!(out["decided"], decided());
        let page: Page = serde_json::from_value(global(Some(json!([answered()])))).unwrap();
        let out = serde_json::to_value(page).unwrap();
        assert_eq!(out["answers"], json!([answered()]));

        let out = serde_json::to_value(reading(paged(3, false)).unwrap()).unwrap();
        assert!(out.get("decided").is_none(), "an older daemon: {out}");
        let page: Page = serde_json::from_value(global(None)).unwrap();
        let out = serde_json::to_value(page).unwrap();
        assert!(out.get("answers").is_none(), "an older daemon: {out}");
    }

    #[test]
    fn a_field_of_a_newer_daemon_is_ignored() {
        let mut recap = paged(3, false);
        recap["later"] = json!({ "items": [] });
        let out = serde_json::to_value(reading(recap).expect("the recap shows")).unwrap();
        assert!(out.get("later").is_none(), "{out}");
        let mut page = global(None);
        page["later"] = json!([]);
        let page: Page = serde_json::from_value(page).expect("the conversation shows");
        let out = serde_json::to_value(page).unwrap();
        assert!(out.get("later").is_none(), "{out}");
    }

    /// Tells `count` decisions in the place of the first one.
    fn several(decided: &mut serde_json::Value, count: usize) {
        let first = decided["items"][0].clone();
        let copy = |n| {
            let mut item = first.clone();
            item["id"] = json!(format!("q{n}"));
            item
        };
        decided["items"] = (0..count).map(copy).collect();
    }

    #[test]
    fn a_date_passes_when_the_app_can_read_it() {
        let longest = format!("2026-12-24T08:12:00.{}Z", "0".repeat(19));
        assert_eq!(longest.len(), 40);
        for at in [
            "2026-12-24T08:12:00.000Z",
            "2026-12-24T08:12:00Z",
            "2026-04-30T23:59:59.9Z",
            "2028-02-29T00:00:00.000Z",
            "2000-02-29T00:00:00.000Z",
            &longest,
        ] {
            assert!(dated(at), "{at}");
        }
        for at in [
            "",
            "hier",
            "Invalid Date",
            "2026-12-24",
            "2026-12-24T08:12:00",
            "2026-12-24 08:12:00Z",
            "2026-12-24T08:12:00.Z",
            "2026-12-24T08:12:00000Z",
            "2026-12-24T08:12:00.0é0Z",
            "2026-12-24T08:12:00.000Z ",
            "2026-00-24T08:12:00.000Z",
            "2026-13-24T08:12:00.000Z",
            "2026-12-00T08:12:00.000Z",
            "2026-12-32T08:12:00.000Z",
            "2026-04-31T08:12:00.000Z",
            "2026-02-29T08:12:00.000Z",
            "2100-02-29T08:12:00.000Z",
            "2026-12-24T24:00:00.000Z",
            "2026-12-24T08:60:00.000Z",
            "2026-12-24T08:12:60.000Z",
            &longest.replace("00Z", "000Z"),
        ] {
            assert!(!dated(at), "{at}");
        }
    }

    #[test]
    fn what_moved_round_trips_or_is_dropped_alone() {
        let told = |edit: fn(&mut serde_json::Value)| {
            let mut value = paged(3, false);
            value["decided"] = decided();
            value["moved"] = moved();
            edit(&mut value["moved"]);
            let sent = value["moved"].clone();
            let out = serde_json::to_value(reading(value).expect("the page shows")).unwrap();
            assert_eq!(out["page"]["shown"], 3);
            assert_eq!(out["decided"], decided());
            let list = out.get("moved");
            assert!(list.is_none_or(|list| *list == sent), "{out}");
            list.is_some()
        };
        assert!(told(|_| {}));
        for state in ["starting", "blocked", "sleeping", "failed"] {
            let mut value = paged(3, false);
            value["moved"] = moved();
            value["moved"]["threads"][0]["state"] = json!(state);
            assert!(reading(value).unwrap().moved.is_some(), "{state}");
        }
        for resolution in ["merged", "closed", "owner"] {
            let mut value = paged(3, false);
            value["moved"] = moved();
            value["moved"]["threads"][1]["resolution"] = json!(resolution);
            assert!(reading(value).unwrap().moved.is_some(), "{resolution}");
        }
        assert!(told(|v| v["threads"][0]["pr"]["title"] = json!(null)));
        assert!(told(
            |v| v["threads"][0]["pr"]["title"] = json!("é".repeat(256))
        ));
        assert!(told(|v| v["threads"][0]["pr"]["state"] = json!("merged")));
        assert!(told(|v| v["threads"][0]["pr"]["state"] = json!("closed")));
        assert!(told(|v| v["threads"] = json!([])));
        assert!(told(|v| v["pulls"] = json!([])));
        assert!(told(|v| v["pulls"] = json!([{
            "url": "https://github.com/demo/api/pull/7",
            "subject": "demo/api#7",
            "at": "2026-12-24T07:10:00.000Z"
        }])));
        assert!(!told(|v| v["pulls"] = json!([{
            "url": "",
            "subject": "demo/api#7",
            "at": "2026-12-24T07:10:00.000Z"
        }])));
        assert!(told(|v| v["gap"] = json!(true)));
        assert!(told(|v| many(v, 100)));
        assert!(!told(|v| many(v, 101)));
        assert!(!told(|v| *v = json!([])));
        assert!(!told(|v| v["extra"] = json!(1)));
        assert!(!told(|v| v["since"] = json!("2".repeat(41))));
        assert!(!told(|v| v["deleted"] = json!(-1)));
        assert!(!told(|v| v["prs"] = json!(null)));
        assert!(!told(|v| v["more"] = json!(null)));
        assert!(!told(|v| v["gap"] = json!(null)));
        assert!(!told(|v| v["through"] = json!(null)));
        assert!(!told(|v| v["through"]["seq"] = json!(39)));
        assert!(!told(|v| v["threads"][0]["extra"] = json!(1)));
        assert!(!told(|v| v["threads"][0]["thread"] = json!("t2")));
        assert!(!told(|v| v["threads"][0]["thread"] = json!("")));
        assert!(!told(|v| v["threads"][0]["root"] = json!("")));
        assert!(!told(|v| v["threads"][0]["label"] = json!("x".repeat(257))));
        assert!(!told(|v| v["threads"][0]["state"] = json!("done")));
        assert!(!told(|v| v["threads"][0]["failed"] = json!(null)));
        assert!(!told(|v| v["threads"][0]["at"] = json!("2".repeat(41))));
        assert!(!told(|v| v["threads"][1]["resolution"] = json!("failed")));
        assert!(!told(|v| v["threads"][0]["pr"]["title"] = json!("")));
        assert!(!told(
            |v| v["threads"][0]["pr"]["title"] = json!("x".repeat(257))
        ));
        assert!(!told(|v| v["threads"][0]["pr"]["state"] = json!("OPEN")));
        assert!(!told(|v| v["threads"][0]["pr"]["url"] = json!("")));
        assert!(!told(|v| v["threads"][0]["pr"]["extra"] = json!(1)));
        let older_daemon = serde_json::to_value(reading(paged(3, false)).unwrap()).unwrap();
        assert!(older_daemon.get("moved").is_none(), "{older_daemon}");
    }

    fn many(moved: &mut serde_json::Value, threads: usize) {
        let one = moved["threads"][1].clone();
        let rows = (0..threads).map(|n| {
            let mut one = one.clone();
            one["thread"] = json!(format!("t{n}"));
            one
        });
        moved["threads"] = rows.collect();
    }

    #[test]
    fn a_malformed_list_is_dropped_and_what_holds_it_still_shows() {
        let kept = |edit: fn(&mut serde_json::Value)| {
            let mut value = paged(3, false);
            value["decided"] = decided();
            edit(&mut value["decided"]);
            let out = serde_json::to_value(reading(value).expect("the page shows")).unwrap();
            assert_eq!(out["page"]["shown"], 3);
            out.get("decided").is_some()
        };
        assert!(kept(|_| {}));
        assert!(kept(|v| v["items"] = json!([])));
        assert!(kept(|v| v["items"][0]["question"] = json!("é".repeat(2000))));
        assert!(kept(|v| v["items"][0]["id"] = json!("é".repeat(128))));
        assert!(kept(|v| v["items"][0]["thread"] = json!("é".repeat(256))));
        assert!(kept(|v| v["items"][0]["asker"] = json!("é".repeat(256))));
        assert!(kept(|v| several(v, 50)));
        assert!(!kept(|v| *v = json!([])));
        assert!(!kept(|v| v["extra"] = json!(1)));
        assert!(!kept(|v| v["proposals"] = json!(-1)));
        assert!(!kept(|v| v["items"][0]["extra"] = json!(1)));
        assert!(!kept(|v| v["items"][0]["by"] = json!("owner")));
        assert!(!kept(|v| v["items"][1]["id"] = json!("q1")));
        assert!(!kept(|v| v["items"][0]["id"] = json!("")));
        assert!(!kept(|v| v["items"][0]["id"] = json!("é".repeat(129))));
        assert!(!kept(|v| v["items"][0]["at"] = json!("hier")));
        assert!(!kept(|v| v["items"][0]["thread"] = json!("")));
        assert!(!kept(|v| v["items"][0]["thread"] = json!("é".repeat(257))));
        assert!(!kept(|v| v["items"][0]["asker"] = json!("é".repeat(257))));
        assert!(!kept(|v| several(v, 51)));
        for field in ["question", "answer", "why"] {
            let mut value = paged(3, false);
            value["decided"] = decided();
            value["decided"]["items"][0][field] = json!("é".repeat(2001));
            let out = serde_json::to_value(reading(value).unwrap()).unwrap();
            assert!(out.get("decided").is_none(), "{field}");
        }

        let page = |answers| {
            let page: Page = serde_json::from_value(global(Some(answers))).expect("the page shows");
            serde_json::to_value(page).unwrap().get("answers").is_some()
        };
        assert!(page(json!([])));
        assert!(!page(json!(null)));
        assert!(!page(json!({ "q1": answered() })));
        assert!(!page(json!([answered(), answered()])));
        let mut item = answered();
        item["by"] = json!("chief");
        assert!(!page(json!([item])));
        let mut item = answered();
        item["answer"] = json!("é".repeat(2001));
        assert!(!page(json!([item])));
        let told = |state| {
            let mut item = answered();
            item["state"] = state;
            page(json!([item]))
        };
        for state in ["delivered", "pending", "unreachable"] {
            assert!(told(json!(state)), "{state}");
        }
        assert!(told(json!(null)), "no agent waits for it");
        for wrong in [json!("committed"), json!("Pending"), json!(""), json!(1)] {
            assert!(!told(wrong.clone()), "{wrong}");
        }
        let sent_with = |decision| {
            let mut item = answered();
            item["decision"] = decision;
            page(json!([item]))
        };
        assert!(sent_with(json!("é".repeat(128))));
        for wrong in [json!(null), json!(""), json!("é".repeat(129)), json!(1)] {
            assert!(!sent_with(wrong.clone()), "{wrong}");
        }
        let many = |count: usize| -> serde_json::Value {
            let copy = |n| {
                let mut item = answered();
                item["id"] = json!(format!("q{n}"));
                item
            };
            (0..count).map(copy).collect()
        };
        assert!(page(many(200)));
        assert!(!page(many(201)));
    }

    #[test]
    fn a_field_that_can_be_null_is_there_all_the_same() {
        let kept = |list: &str, item: serde_json::Value| {
            let out = if list == "answers" {
                let page: Page = serde_json::from_value(global(Some(json!([item])))).unwrap();
                serde_json::to_value(page).unwrap()
            } else {
                let mut value = paged(3, false);
                value["decided"] = json!({ "proposals": 0, "items": [item] });
                serde_json::to_value(reading(value).unwrap()).unwrap()
            };
            out.get(list).is_some()
        };
        for (list, whole, nullable) in [
            ("answers", answered(), ["thread", "asker", "state"]),
            (
                "decided",
                decided()["items"][0].take(),
                ["thread", "asker", "why"],
            ),
        ] {
            assert!(kept(list, whole.clone()), "{list}");
            for field in whole.as_object().unwrap().keys() {
                let mut item = whole.clone();
                item[field] = json!(null);
                let can_be_null = nullable.contains(&field.as_str());
                assert_eq!(
                    kept(list, item.clone()),
                    can_be_null,
                    "{list}: {field} is null"
                );
                item.as_object_mut().unwrap().remove(field);
                assert!(!kept(list, item), "{list}: no {field}");
            }
        }
    }

    #[test]
    fn a_read_sends_through_only_when_a_page_bounded_it() {
        let cursor = || Cursor {
            epoch: "e1".into(),
            seq: 40,
            witness: None,
        };
        let legacy = serde_json::to_value(Request::Read {
            cursor: cursor(),
            space: "feed".into(),
            mark: true,
            from: Some(10),
            through: None,
        })
        .unwrap();
        assert!(legacy["read"].get("through").is_none(), "{legacy}");
        let paged = serde_json::to_value(Request::Read {
            cursor: cursor(),
            space: "feed".into(),
            mark: true,
            from: Some(10),
            through: Some(Cursor {
                epoch: "e1".into(),
                seq: 30,
                witness: Some("w".into()),
            }),
        })
        .unwrap();
        assert_eq!(paged["read"]["through"]["seq"], 30);
        let from_ui: Request = serde_json::from_value(json!({"read": {
            "cursor": {"epoch": "e1", "seq": 40, "witness": null}, "space": "feed", "mark": false, "from": null
        }}))
        .unwrap();
        assert!(matches!(from_ui, Request::Read { through: None, .. }));
        assert!(serde_json::from_value::<Request>(json!({"read": {
            "cursor": {"epoch": "e1", "seq": 40, "witness": null}, "space": "feed", "mark": false, "from": null, "page": 1
        }})).is_err());
    }

    #[test]
    fn desktop_projection_preserves_chief_actions_flag() {
        let mut raw = json!({
            "version": 1,
            "dialogue": true,
            "chiefActions": false,
            "messageCapability": { "version": 1, "available": false, "reason": "noDefaultProfile" },
            "feed": {
                "version": 1,
                "cursor": { "epoch": "e1", "seq": 1, "witness": null },
                "reset": false,
                "truncated": false,
                "older": false,
                "newer": false,
                "first": null,
                "last": null,
                "events": [],
                "links": {}
            },
            "history": { "version": 1, "epoch": "e1", "reset": false, "items": [], "total": 0, "next": null },
            "missions": [],
            "agents": [],
            "others": [],
            "moreLive": 0,
            "moreWork": 0,
            "hidden": 0,
            "watch": [],
            "watchError": false,
            "watchMore": 0,
            "requestsMore": 0
        });
        let parsed: crate::desktop::Desktop =
            serde_json::from_value(raw.clone()).expect("desktop deserializes");
        assert!(!parsed.chief_actions);
        let encoded = serde_json::to_value(&parsed).unwrap();
        assert_eq!(encoded["chiefActions"], false);
        assert_eq!(encoded["messageCapability"], raw["messageCapability"]);

        raw.as_object_mut().unwrap().remove("messageCapability");
        raw["chiefActions"] = json!(true);
        let old_daemon: crate::desktop::Desktop = serde_json::from_value(raw.clone())
            .expect("legacy daemon can still advertise chiefActions");
        assert!(old_daemon.chief_actions);
        assert!(old_daemon.message_capability.is_none());

        raw.as_object_mut().unwrap().remove("chiefActions");
        let legacy: crate::desktop::Desktop =
            serde_json::from_value(raw).expect("legacy desktop deserializes");
        assert!(!legacy.chief_actions);
        assert!(
            serde_json::to_value(&legacy)
                .unwrap()
                .get("messageCapability")
                .is_none()
        );
    }

    #[test]
    fn snapshot_preserves_effective_profile_identity() {
        let raw = json!({
            "version": 2, "available": false, "reason": "isolationUnverified",
            "profileIdentity": {
                "id": "@default", "provider": "pi/example", "model": "model",
                "fingerprint": "v1:example"
            }
        });
        let cap: MessageCapability = serde_json::from_value(raw.clone()).unwrap();
        assert_eq!(serde_json::to_value(cap).unwrap(), raw);
    }

    #[test]
    fn conversation_profiles_and_message_profile_round_trip() {
        let mut request = json!({
            "message": {
                "epoch": "e1",
                "conversation": "global",
                "operation": "op-9",
                "previous": 0,
                "message": "Vérifie QA",
                "profile": "sol"
            }
        });
        let legacy: Request = serde_json::from_value(request.clone()).unwrap();
        assert_eq!(serde_json::to_value(legacy).unwrap(), request);
        request["message"]["fingerprint"] = json!("v1:example");
        let req: Request = serde_json::from_value(request.clone()).unwrap();
        assert_eq!(serde_json::to_value(req).unwrap(), request);

        let identity = json!({ "id": "sol", "provider": "codex", "model": "gpt-6.2-sol", "fingerprint": "v1:example" });
        let mut raw = json!({
            "id": "global",
            "label": "Fleet",
            "root": null,
            "parent": null,
            "available": false,
            "messageCapability": { "version": 2, "available": false, "reason": "isolationUnverified", "profileIdentity": identity },
            "turns": [
                { "seq": 1, "operation": "bound", "conversation": "global", "previous": 0,
                  "message": "Vérifie QA", "recipient": "chief-of-staff", "sent": 1,
                  "state": "interrupted", "reply": null, "finished": 2, "profileIdentity": identity },
                { "seq": 2, "operation": "legacy", "conversation": "global", "previous": 1,
                  "message": "Vérifie CI", "recipient": "chief-of-staff", "sent": 2,
                  "state": "answered", "reply": "OK", "finished": 3, "profileIdentity": null }
            ],
            "more": false,
            "index": [],
            "moreIndex": false,
            "quiet": false,
            "watches": [],
            "reviews": [],
            "profiles": [
                { "id": "chief", "provider": "claude", "model": "claude-sonnet-5-5", "effort": "medium", "default": true },
                { "id": "sol", "provider": "codex", "model": "gpt-6.2-sol", "effort": "high", "default": false,
                  "messageCapability": { "version": 2, "available": false, "reason": "isolationUnverified", "profileIdentity": identity } }
            ]
        });
        let page: Page =
            serde_json::from_value(raw.clone()).expect("page with profiles deserializes");
        assert_eq!(page.profiles.len(), 2);
        assert_eq!(page.profiles[1].id, "sol");
        assert_eq!(page.profiles[1].provider, "codex");
        let encoded = serde_json::to_value(&page).unwrap();
        assert_eq!(encoded["messageCapability"], raw["messageCapability"]);
        assert_eq!(encoded["profiles"], raw["profiles"]);
        assert_eq!(encoded["turns"], raw["turns"]);

        raw.as_object_mut().unwrap().remove("messageCapability");
        raw["available"] = json!(true);
        raw["profiles"][1]
            .as_object_mut()
            .unwrap()
            .remove("messageCapability");
        let legacy: Page = serde_json::from_value(raw.clone()).expect("legacy page deserializes");
        let encoded = serde_json::to_value(&legacy).unwrap();
        assert!(encoded.get("messageCapability").is_none());
        assert_eq!(encoded["available"], true);
        assert_eq!(encoded["profiles"], raw["profiles"]);
    }
}

#[test]
fn stream_rejects_repeated_or_malformed_lines() {
    let line = serde_json::json!({"id":"a".repeat(64),"at":12,"source":"agent","text":"Hello"});
    let page = |lines: Vec<serde_json::Value>| {
        stream(serde_json::json!({"lines":lines,"partial":false,"matched":true,"more":true}))
    };
    assert!(page(vec![line.clone()]).is_ok());
    assert!(page(vec![line.clone(), line]).is_err());
    assert!(page(vec![]).is_err());
}
