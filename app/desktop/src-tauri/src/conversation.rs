//! Private owner operations have a separate capability and wire allowlist.
use crate::{Failure, Target, desktop::Cursor};
use serde::{Deserialize, Serialize};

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

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    pub id: String,
    label: String,
    root: Option<String>,
    parent: Option<String>,
    available: bool,
    pub turns: Vec<Turn>,
    more: bool,
    index: Vec<Topic>,
    more_index: bool,
    quiet: bool,
    watches: Vec<Watch>,
    reviews: Option<Vec<crate::review_request::Watch>>,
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
    archive: Vec<Summary>,
}
#[derive(Debug, Serialize, Deserialize)]
pub struct Attention {
    quiet: bool,
    watches: Vec<Watch>,
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum Reply {
    AgentHistory(AgentHistory),
    AgentMessage(Box<AgentReceipt>),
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
}

pub async fn exchange(target: Target, request: Request) -> Result<Reply, Failure> {
    let value = serde_json::to_value(&request).map_err(|_| Failure::Invalid)?;
    let (key, params) = value
        .as_object()
        .and_then(|o| o.iter().next())
        .ok_or(Failure::Invalid)?;
    let method = format!("desktop-{key}");
    let result = crate::call(target, &method, params.clone()).await?;
    match request {
        Request::AgentHistory { .. } => serde_json::from_value(result).map(Reply::AgentHistory),
        Request::AgentMessage { .. } => serde_json::from_value(result).map(Reply::AgentMessage),
        Request::Review(_) => serde_json::from_value(result).map(Reply::Review),
        Request::Personal(_) => serde_json::from_value(result).map(Reply::Personal),
        Request::Proof(_) => serde_json::from_value(result).map(Reply::Proof),
        Request::ProofFile(_) => serde_json::from_value(result).map(Reply::ProofFile),
        Request::Ticket(_) | Request::Plan(_) => serde_json::from_value(result).map(Reply::Mission),
        Request::Decision { .. } | Request::Answer { .. } => {
            serde_json::from_value(result).map(Reply::Decision)
        }
        Request::Conversation { .. } => serde_json::from_value(result).map(Reply::Page),
        Request::Advice { .. }
        | Request::ApproveAdvice { .. }
        | Request::Message { .. }
        | Request::Operation { .. } => serde_json::from_value(result).map(Reply::Outcome),
        Request::Read { .. } => serde_json::from_value(result).map(Reply::Reading),
        Request::Watch { .. } => serde_json::from_value(result).map(Reply::Attention),
    }
    .map_err(|_| Failure::Invalid)
}
