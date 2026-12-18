//! Private owner operations have a separate capability and wire allowlist.
use crate::{Failure, Target, desktop::Cursor};
use serde::{Deserialize, Serialize};

pub const STREAM: &str = "desktop-agent-stream";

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
    AgentHistory(AgentHistory),
    AgentMessage(Box<AgentReceipt>),
    Queue(Box<crate::attention::Reply>),
    Access(Box<crate::access::Reply>),
    Blockages(Box<crate::blockages::Reply>),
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
        Request::Attention(request) => request.valid(),
        Request::Access(request) => request.valid(),
        Request::Blockages(request) => request.valid(),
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
    let method = format!("desktop-{key}");
    let result = crate::call(target, &method, params.clone()).await?;
    match request {
        Request::AgentStream { .. } => return stream(result).map(Reply::AgentStream),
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
        Request::Advice { .. }
        | Request::ApproveAdvice { .. }
        | Request::Message { .. }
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
