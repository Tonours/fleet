//! Show the terminal of one agent in herdr, on an explicit gesture.
//!
//! This is the daemon's own `jump`, as `fleet jump` calls it: it takes no
//! epoch and its reply has no version. Without a session it goes to the pane
//! that needs the owner, so a request names one here or never leaves. It moves
//! what the host shows: one gesture, one attempt.
use crate::Failure;
use crate::attention::token;
use serde::{Deserialize, Serialize};

pub const METHOD: &str = "jump";

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    session: String,
}

/// What the daemon says beside the session stays here.
#[derive(Debug, Serialize, Deserialize)]
pub struct Reply {
    session: String,
}

impl Request {
    /// Refused here, a malformed session costs no call.
    pub(crate) fn valid(&self) -> bool {
        token(&self.session, 128)
    }
}

/// A reply must name this very session.
pub(crate) fn reading(request: &Request, result: serde_json::Value) -> Result<Reply, Failure> {
    serde_json::from_value::<Reply>(result)
        .ok()
        .filter(|reply| reply.session == request.session)
        .ok_or(Failure::Invalid)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn request(value: Value) -> Option<Request> {
        serde_json::from_value::<Request>(value)
            .ok()
            .filter(Request::valid)
    }

    #[test]
    fn a_request_names_one_exact_session_and_nothing_else() {
        for session in [
            "0b8f6f1e-53d0-4b23-9c1a-6edb11ba9d68",
            "p1",
            &"a".repeat(128),
        ] {
            let sent = request(json!({ "session": session })).unwrap();
            assert_eq!(
                serde_json::to_value(sent).unwrap(),
                json!({ "session": session })
            );
        }
        for refused in [
            json!({}),
            json!({"session": null}),
            json!({"session": 3}),
            json!({"session": ""}),
            json!({"session": " "}),
            json!({"session": "p1\n"}),
            json!({"session": "p1 p2"}),
            json!({"session": "../p1"}),
            json!({"session": "a".repeat(129)}),
            json!({"session": "p1", "epoch": "e1"}),
        ] {
            assert!(request(refused.clone()).is_none(), "{refused}");
        }
    }

    #[test]
    fn a_reply_names_the_session_asked_and_forwards_nothing_more() {
        let asked = request(json!({"session": "p1"})).unwrap();
        let reply = reading(
            &asked,
            json!({"session": "p1", "name": "web--export", "x": 1}),
        );
        assert_eq!(
            serde_json::to_value(reply.unwrap()).unwrap(),
            json!({"session": "p1"})
        );
        for refused in [
            json!({"session": "p2", "name": "web--export"}),
            json!({"name": "web--export"}),
            json!({}),
            json!(null),
        ] {
            assert_eq!(
                reading(&asked, refused.clone()).unwrap_err(),
                Failure::Invalid,
                "{refused}"
            );
        }
    }
}
