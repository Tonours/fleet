//! One proposal of an agent, read whole, then approved or rejected by the owner.
//!
//! These are the daemon's own `item`, `approve` and `reject`, as `fleet control`
//! calls them: they take no epoch and their replies have no version. The daemon
//! never rewrites what a proposal asks, so its id names what the owner read. It
//! decides a proposal once: the window reads a lost reply again and sends nothing.
use crate::Failure;
use crate::attention::token;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const READ: &str = "item";
pub const APPROVE: &str = "approve";
pub const REJECT: &str = "reject";
pub const METHODS: [&str; 3] = [READ, APPROVE, REJECT];
/// The daemon's own limit on a note, in characters.
const MAX_NOTE: usize = 1000;

/// Whether a refusal of this method is about the proposal, not about the caller.
pub(crate) fn decides(method: &str) -> bool {
    [APPROVE, REJECT].contains(&method)
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Reason {
    Wrong,
    Unneeded,
    Style,
    Other,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "act", rename_all = "lowercase", deny_unknown_fields)]
pub enum Request {
    Read {
        id: String,
    },
    Approve {
        id: String,
    },
    Reject {
        id: String,
        reason: Reason,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        note: Option<String>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Status {
    Pending,
    Rejected,
    Expired,
    Approved,
    Executing,
    Done,
    Failed,
    Unknown,
}

/// What the window shows. Whatever else the daemon records stays here.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Proposal {
    id: String,
    agent: String,
    project: Option<String>,
    tool: String,
    args: Value,
    summary: String,
    preconditions: Vec<Value>,
    status: Status,
    created_at: String,
    expires_at: String,
    /// What came of a configuration just written: `restarting`, `reloaded`,
    /// `unchanged`, or why it is not in use.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    restart: Option<String>,
}

impl Request {
    fn id(&self) -> &str {
        match self {
            Self::Read { id } | Self::Approve { id } | Self::Reject { id, .. } => id,
        }
    }

    /// Refused here, a malformed request costs no call.
    pub(crate) fn valid(&self) -> bool {
        token(self.id(), 128)
            && match self {
                Self::Reject {
                    note: Some(note), ..
                } => (1..=MAX_NOTE).contains(&note.chars().count()),
                _ => true,
            }
    }

    pub(crate) fn call(&self) -> (&'static str, Value) {
        match self {
            Self::Read { id } => (READ, json!({"id": id})),
            Self::Approve { id } => (APPROVE, json!({"id": id, "via": "board"})),
            Self::Reject { id, reason, note } => {
                let mut params = json!({"id": id, "reason": reason, "via": "board"});
                if let Some(note) = note {
                    params["note"] = json!(note);
                }
                (REJECT, params)
            }
        }
    }
}

/// A reply must be this very proposal, and a decision must have settled it.
pub(crate) fn reading(request: &Request, mut result: Value) -> Result<Proposal, Failure> {
    let read = matches!(request, Request::Read { .. });
    if read {
        if result["kind"] != "proposal" {
            return Err(Failure::Invalid);
        }
        result = result["proposal"].take();
    }
    serde_json::from_value::<Proposal>(result)
        .ok()
        .filter(|proposal| proposal.id == request.id())
        .filter(|proposal| match request {
            Request::Read { .. } => true,
            Request::Approve { .. } => !matches!(
                proposal.status,
                Status::Pending | Status::Rejected | Status::Expired
            ),
            Request::Reject { .. } => proposal.status == Status::Rejected,
        })
        .ok_or(Failure::Invalid)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(value: Value) -> Request {
        serde_json::from_value(value).unwrap()
    }

    fn record(status: &str) -> Value {
        json!({"id":"p1","agent":"ops","project":null,"tool":"fleet.config",
            "args":{"file":"fleet.toml","content":"a\nb"},"summary":"s",
            "preconditions":[{"kind":"pr-open","repo":"a/b","number":1}],"status":status,
            "createdAt":"2026-12-30T09:00:00.000Z","expiresAt":"2026-12-31T09:00:00.000Z",
            "decision":null,"attempts":0,"externalRef":null,"settledAt":null,"failure":null})
    }

    #[test]
    fn each_act_is_the_daemons_own_method() {
        for (act, method, params) in [
            (json!({"act":"read","id":"p1"}), "item", json!({"id":"p1"})),
            (
                json!({"act":"approve","id":"p1"}),
                "approve",
                json!({"id":"p1","via":"board"}),
            ),
            (
                json!({"act":"reject","id":"p1","reason":"wrong"}),
                "reject",
                json!({"id":"p1","reason":"wrong","via":"board"}),
            ),
            (
                json!({"act":"reject","id":"p1","reason":"other","note":"n"}),
                "reject",
                json!({"id":"p1","reason":"other","note":"n","via":"board"}),
            ),
        ] {
            let request = asked(act);
            assert!(request.valid());
            assert_eq!(request.call(), (method, params));
        }
    }

    #[test]
    fn a_malformed_request_never_leaves() {
        for act in [
            json!({"act":"approve","id":""}),
            json!({"act":"approve","id":"p 1"}),
            json!({"act":"reject","id":"p1","reason":"wrong","note":""}),
            json!({"act":"reject","id":"p1","reason":"wrong","note":"é".repeat(MAX_NOTE + 1)}),
        ] {
            assert!(!asked(act.clone()).valid(), "{act}");
        }
        assert!(
            asked(json!({"act":"reject","id":"p1","reason":"wrong","note":"é".repeat(MAX_NOTE)}))
                .valid()
        );
        for act in [
            json!({"act":"settle","id":"p1"}),
            json!({"act":"reject","id":"p1"}),
            json!({"act":"reject","id":"p1","reason":"because"}),
            json!({"act":"approve","id":"p1","via":"cli"}),
        ] {
            assert!(
                serde_json::from_value::<Request>(act.clone()).is_err(),
                "{act}"
            );
        }
    }

    #[test]
    fn a_reply_is_this_proposal_and_a_decision_settled_it() {
        let read = asked(json!({"act":"read","id":"p1"}));
        let item = |record: Value| json!({"kind":"proposal","proposal":record});
        let shown = serde_json::to_value(reading(&read, item(record("pending"))).unwrap()).unwrap();
        assert_eq!(shown["args"], json!({"file":"fleet.toml","content":"a\nb"}));
        assert!(shown.get("attempts").is_none());

        let mut other = record("pending");
        other["id"] = json!("p2");
        for reply in [
            item(other),
            json!({"kind":"question","question":{"id":"p1"}}),
            record("pending"),
            item(record("odd")),
        ] {
            assert_eq!(reading(&read, reply).unwrap_err(), Failure::Invalid);
        }

        let approve = asked(json!({"act":"approve","id":"p1"}));
        let reject = asked(json!({"act":"reject","id":"p1","reason":"wrong"}));
        for (status, approved, rejected) in [
            ("pending", false, false),
            ("expired", false, false),
            ("rejected", false, true),
            ("approved", true, false),
            ("done", true, false),
        ] {
            assert_eq!(
                reading(&approve, record(status)).is_ok(),
                approved,
                "{status}"
            );
            assert_eq!(
                reading(&reject, record(status)).is_ok(),
                rejected,
                "{status}"
            );
        }
        let mut applied = record("done");
        applied["restart"] = json!("restarting");
        let applied = serde_json::to_value(reading(&approve, applied).unwrap()).unwrap();
        assert_eq!(applied["restart"], "restarting");
    }
}
