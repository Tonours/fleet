//! The owner's queue beyond the board's cut: questions, unknown effects and
//! pending proposals. Negotiated alone, so its absence changes nothing else.
//!
//! A row crosses only when every field has its documented form. One malformed
//! row refuses the whole page: a silently shorter list would look complete.
use crate::Failure;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

pub const METHOD: &str = "desktop-attention";
/// A full page stays well under this, here and for access checks. The board
/// limit does not apply.
pub(crate) const MAX_REPLY: u64 = 256 * 1024;
pub(crate) const PAGE: usize = 100;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Kind {
    Unknown,
    Question,
    Proposal,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Reason {
    EffectUnknown,
    Deadline,
    Blocked,
    Escalated,
    Approval,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum State {
    Unknown,
    Open,
    Pending,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Route {
    Decision,
    OwnerTerminal,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Actor {
    Owner,
}

/// A first page names the epoch alone, a continuation adds its cursor, and an
/// activation the exact row.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    epoch: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    instance: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cursor: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    row: Option<Selection>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Selection {
    kind: Kind,
    reference: String,
    revision: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Total {
    total: usize,
    observed: usize,
    complete: bool,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Totals {
    unknown: Total,
    question: Total,
    proposal: Total,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Row {
    kind: Kind,
    reference: String,
    revision: String,
    project: Option<String>,
    subject: Option<String>,
    members: usize,
    actor: Actor,
    state: State,
    reason: Reason,
    since: Option<i64>,
    deadline: Option<i64>,
    expires: Option<i64>,
    route: Route,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "camelCase", deny_unknown_fields)]
pub enum Reply {
    Page {
        version: u8,
        instance: String,
        epoch: String,
        at: i64,
        totals: Totals,
        observed: usize,
        omitted: usize,
        rows: Vec<Row>,
        next: Option<String>,
    },
    Selected {
        version: u8,
        instance: String,
        epoch: String,
        at: i64,
        row: Row,
        ids: Vec<String>,
        editor: Option<String>,
    },
    Stale {
        version: u8,
    },
}

pub(crate) fn hex(text: &str, len: usize) -> bool {
    text.len() == len && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

pub(crate) fn token(text: &str, max: usize) -> bool {
    (1..=max).contains(&text.len())
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':'))
}

/// A configured name. A path, a sentence or a URL never passes.
pub(crate) fn label(text: &Option<String>) -> bool {
    text.as_ref().is_none_or(|s| {
        (1..=96).contains(&s.len())
            && s.chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.'))
    })
}

impl Request {
    /// Refused here, a malformed combination costs no call.
    pub(crate) fn valid(&self) -> bool {
        (1..=128).contains(&self.epoch.len())
            && self.instance.as_ref().is_none_or(|id| hex(id, 32))
            && self.cursor.as_ref().is_none_or(|c| token(c, 200))
            && self
                .row
                .as_ref()
                .is_none_or(|r| hex(&r.reference, 64) && hex(&r.revision, 64))
            && match (&self.instance, &self.cursor, &self.row) {
                (None, None, None) => true,
                (Some(_), cursor, row) => cursor.is_some() != row.is_some(),
                _ => false,
            }
    }
}

impl Totals {
    fn each(&self) -> [(&Total, Kind); 3] {
        [
            (&self.unknown, Kind::Unknown),
            (&self.question, Kind::Question),
            (&self.proposal, Kind::Proposal),
        ]
    }

    fn sum(&self, count: impl Fn(&Total) -> usize) -> Option<usize> {
        self.each()
            .iter()
            .try_fold(0usize, |sum, (total, _)| sum.checked_add(count(total)))
    }
}

impl Row {
    fn valid(&self) -> bool {
        hex(&self.reference, 64)
            && hex(&self.revision, 64)
            && label(&self.project)
            && label(&self.subject)
            && match self.kind {
                Kind::Question => {
                    self.members > 0
                        && self.state == State::Open
                        && self.expires.is_none()
                        && matches!(
                            self.reason,
                            Reason::Deadline | Reason::Blocked | Reason::Escalated
                        )
                }
                Kind::Unknown => {
                    (self.state, self.reason) == (State::Unknown, Reason::EffectUnknown)
                        && self.expires.is_none()
                        && self.terminal()
                }
                Kind::Proposal => {
                    (self.state, self.reason) == (State::Pending, Reason::Approval)
                        && self.terminal()
                }
            }
    }

    fn terminal(&self) -> bool {
        self.members == 1 && self.deadline.is_none() && self.route == Route::OwnerTerminal
    }
}

impl Reply {
    /// A reply must be well formed and must answer this very request.
    fn answers(&self, request: &Request) -> bool {
        let bound = |version: u8, instance: &str, epoch: &str| {
            version == 1
                && hex(instance, 32)
                && epoch == request.epoch
                && request.instance.as_deref().is_none_or(|id| id == instance)
        };
        match self {
            Self::Stale { version } => *version == 1,
            Self::Page {
                version,
                instance,
                epoch,
                totals,
                observed,
                omitted,
                rows,
                next,
                ..
            } => {
                let first = request.cursor.is_none();
                let mut seen = HashSet::new();
                bound(*version, instance, epoch)
                    && request.row.is_none()
                    && rows.len() <= PAGE
                    && rows
                        .iter()
                        .all(|row| row.valid() && seen.insert(&row.reference))
                    && if first {
                        *observed == rows.len()
                    } else {
                        !rows.is_empty() && *observed > rows.len()
                    }
                    && totals.sum(|t| t.observed) == Some(*observed)
                    && totals.sum(|t| t.total) == observed.checked_add(*omitted)
                    && totals.each().iter().all(|(t, kind)| {
                        let shown = rows.iter().filter(|row| row.kind == *kind).count();
                        t.observed <= t.total
                            && t.complete == (t.observed == t.total)
                            && if first {
                                shown == t.observed
                            } else {
                                shown <= t.observed
                            }
                    })
                    && next.is_some() == (*omitted > 0)
                    && next.as_ref().is_none_or(|c| token(c, 200))
            }
            Self::Selected {
                version,
                instance,
                epoch,
                row,
                ids,
                editor,
                ..
            } => {
                bound(*version, instance, epoch)
                    && row.valid()
                    && request.row.as_ref().is_some_and(|wanted| {
                        wanted.kind == row.kind
                            && wanted.reference == row.reference
                            && wanted.revision == row.revision
                    })
                    && ids.iter().all(|id| token(id, 128))
                    && match row.route {
                        Route::Decision => {
                            ids.len() == 1 && editor.as_ref().is_some_and(|r| token(r, 128))
                        }
                        Route::OwnerTerminal => ids.len() == row.members && editor.is_none(),
                    }
            }
        }
    }
}

pub(crate) fn reading(request: &Request, result: serde_json::Value) -> Result<Reply, Failure> {
    serde_json::from_value::<Reply>(result)
        .ok()
        .filter(|reply| reply.answers(request))
        .ok_or(Failure::Invalid)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    const INSTANCE: &str = "0123456789abcdef0123456789abcdef";

    fn row(n: usize) -> Value {
        json!({
            "kind":"question", "reference":format!("{n:064x}"), "revision":"a".repeat(64),
            "project":"portail", "subject":"exporter", "members":1, "actor":"owner",
            "state":"open", "reason":"escalated", "since":1, "deadline":null, "expires":null,
            "route":"decision"
        })
    }

    fn page(from: usize, to: usize, total: usize) -> Value {
        json!({
            "version":1, "state":"page", "instance":INSTANCE, "epoch":"e1", "at":5,
            "totals":{
                "unknown":{"total":0,"observed":0,"complete":true},
                "question":{"total":total,"observed":to,"complete":to == total},
                "proposal":{"total":0,"observed":0,"complete":true}
            },
            "observed":to, "omitted":total - to,
            "rows":(from..to).map(row).collect::<Vec<_>>(),
            "next":(to < total).then_some("5.100.ab.cd")
        })
    }

    fn request(value: Value) -> Request {
        let request: Request = serde_json::from_value(value).unwrap();
        assert!(request.valid());
        request
    }

    fn first() -> Request {
        request(json!({"epoch":"e1"}))
    }

    fn after() -> Request {
        request(json!({"epoch":"e1","instance":INSTANCE,"cursor":"5.100.ab.cd"}))
    }

    #[test]
    fn a_page_crosses_whole_or_not_at_all() {
        let full = page(0, 100, 101);
        let reply = reading(&first(), full.clone()).expect("a full page passes");
        assert_eq!(serde_json::to_value(reply).unwrap(), full);
        assert!(reading(&after(), page(100, 101, 101)).is_ok());
        assert!(reading(&first(), page(0, 0, 0)).is_ok());

        // Another request's reply never stands in for this one.
        assert!(reading(&first(), page(100, 101, 101)).is_err());
        assert!(reading(&after(), page(0, 100, 101)).is_err());

        let secret = "/home/owner/secret";
        let edits: [(&str, Value); 24] = [
            ("/version", json!(2)),
            ("/state", json!("other")),
            ("/instance", json!("17")),
            ("/epoch", json!("e2")),
            ("/extra", json!(secret)),
            ("/observed", json!(99)),
            ("/omitted", json!(0)),
            ("/next", json!(null)),
            ("/next", json!("a b")),
            ("/totals/question/observed", json!(99)),
            ("/totals/question/total", json!(102)),
            ("/totals/question/complete", json!(true)),
            ("/totals/blocked", json!({"total":0})),
            ("/rows/3/text", json!(secret)),
            ("/rows/3/project", json!(secret)),
            ("/rows/3/subject", json!("Une phrase libre")),
            ("/rows/3/reference", json!(format!("{:064x}", 4))),
            ("/rows/3/revision", json!("short")),
            ("/rows/3/kind", json!("blocked")),
            ("/rows/3/kind", json!("proposal")),
            ("/rows/3/reason", json!("approval")),
            ("/rows/3/state", json!("unknown")),
            ("/rows/3/members", json!(0)),
            ("/rows/3/route", json!("approve")),
        ];
        for (path, value) in edits {
            let mut wire = full.clone();
            let (parent, key) = path.rsplit_once('/').unwrap();
            wire.pointer_mut(parent).unwrap()[key] = value;
            assert_eq!(
                reading(&first(), wire).unwrap_err(),
                Failure::Invalid,
                "{path}"
            );
        }
        let mut crowded = page(0, 101, 101);
        assert!(reading(&first(), crowded.clone()).is_err());
        crowded["rows"].as_array_mut().unwrap().pop();
        assert!(reading(&first(), crowded).is_err());
    }

    #[test]
    fn a_selection_must_name_the_requested_row_and_its_only_route() {
        let wanted = || {
            request(json!({"epoch":"e1","instance":INSTANCE,
                "row":{"kind":"question","reference":format!("{:064x}", 7),"revision":"a".repeat(64)}}))
        };
        let selected = json!({"version":1,"state":"selected","instance":INSTANCE,"epoch":"e1",
            "at":9,"row":row(7),"ids":["q7"],"editor":"rev"});
        let reply = reading(&wanted(), selected.clone()).unwrap();
        assert_eq!(serde_json::to_value(reply).unwrap(), selected);

        let edits = [
            ("/row", row(8)),
            ("/row/revision", json!("b".repeat(64))),
            ("/instance", json!("f".repeat(32))),
            ("/ids", json!(["q7", "q8"])),
            ("/ids", json!([])),
            ("/ids", json!(["/home/owner/secret"])),
            ("/editor", json!(null)),
            ("/row/route", json!("ownerTerminal")),
            ("/command", json!("fleet approve")),
        ];
        for (path, value) in edits {
            let mut wire = selected.clone();
            let (parent, key) = path.rsplit_once('/').unwrap();
            wire.pointer_mut(parent).unwrap()[key] = value;
            assert!(reading(&wanted(), wire).is_err(), "{path}");
        }
        assert!(reading(&first(), selected).is_err());
        assert!(reading(&wanted(), page(0, 1, 1)).is_err());
    }

    #[test]
    fn stale_stays_distinct_and_carries_nothing() {
        let stale = json!({"version":1,"state":"stale"});
        for request in [first(), after()] {
            let reply = reading(&request, stale.clone()).unwrap();
            assert_eq!(serde_json::to_value(reply).unwrap(), stale);
        }
        let mut leaking = page(0, 1, 1);
        leaking["state"] = json!("stale");
        assert!(reading(&after(), leaking).is_err());
    }

    #[test]
    fn malformed_requests_never_leave_the_window() {
        let row = json!({"kind":"question","reference":"a".repeat(64),"revision":"b".repeat(64)});
        for value in [
            json!({"epoch":""}),
            json!({"epoch":"e".repeat(129)}),
            json!({"epoch":"e1","instance":INSTANCE}),
            json!({"epoch":"e1","cursor":"5.100.ab.cd"}),
            json!({"epoch":"e1","row":row}),
            json!({"epoch":"e1","instance":"42","cursor":"5.100.ab.cd"}),
            json!({"epoch":"e1","instance":INSTANCE,"cursor":"c".repeat(201)}),
            json!({"epoch":"e1","instance":INSTANCE,"cursor":"5.100.ab.cd","row":row}),
            json!({"epoch":"e1","instance":INSTANCE,
                "row":{"kind":"question","reference":"q7","revision":"b".repeat(64)}}),
        ] {
            let request: Request = serde_json::from_value(value.clone()).unwrap();
            assert!(!request.valid(), "{value}");
        }
        for value in [
            json!({"epoch":"e1","limit":500}),
            json!({"epoch":"e1","row":{"kind":"blocked","reference":"a","revision":"b"}}),
        ] {
            assert!(serde_json::from_value::<Request>(value).is_err());
        }
        assert_eq!(
            serde_json::to_value(first()).unwrap(),
            json!({"epoch":"e1"})
        );
    }
}
