//! The repositories Claude Code has not trusted yet, as the daemon verified
//! them on an explicit gesture. Negotiated alone, with or without the queue.
//!
//! A page crosses only when its counts, its rows and the request agree. What
//! the daemon could not verify stays a count: it never reads as trusted.
use crate::Failure;
use crate::attention::{PAGE, hex, label, token};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

pub const METHOD: &str = "desktop-access";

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
    reference: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Source {
    Read,
    Unresolved,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Actor {
    Owner,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum State {
    NotTrusted,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Route {
    OwnerTerminal,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Counts {
    checked: usize,
    not_trusted: usize,
    unresolved: usize,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Rank {
    ordinal: usize,
    total: usize,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Row {
    reference: String,
    project: Option<String>,
    repository: Rank,
    actor: Actor,
    state: State,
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
        source: Source,
        counts: Counts,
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
    },
    Stale {
        version: u8,
    },
    Busy {
        version: u8,
    },
    TimedOut {
        version: u8,
    },
}

impl Request {
    /// Refused here, a malformed combination costs no call.
    pub(crate) fn valid(&self) -> bool {
        (1..=128).contains(&self.epoch.len())
            && self.instance.as_ref().is_none_or(|id| hex(id, 32))
            && self.cursor.as_ref().is_none_or(|c| token(c, 200))
            && self.row.as_ref().is_none_or(|r| hex(&r.reference, 64))
            && match (&self.instance, &self.cursor, &self.row) {
                (None, None, None) => true,
                (Some(_), cursor, row) => cursor.is_some() != row.is_some(),
                _ => false,
            }
    }
}

impl Row {
    fn valid(&self) -> bool {
        hex(&self.reference, 64)
            && label(&self.project)
            && (1..=self.repository.total).contains(&self.repository.ordinal)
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
            Self::Stale { version } | Self::Busy { version } | Self::TimedOut { version } => {
                *version == 1
            }
            Self::Page {
                version,
                instance,
                epoch,
                source,
                counts,
                observed,
                omitted,
                rows,
                next,
                ..
            } => {
                let mut seen = HashSet::new();
                bound(*version, instance, epoch)
                    && request.row.is_none()
                    && rows.len() <= PAGE
                    && rows
                        .iter()
                        .all(|row| row.valid() && seen.insert(&row.reference))
                    && if request.cursor.is_none() {
                        *observed == rows.len()
                    } else {
                        !rows.is_empty() && *observed > rows.len()
                    }
                    && observed.checked_add(*omitted) == Some(counts.not_trusted)
                    && counts.not_trusted <= counts.checked
                    && (*source == Source::Read || counts.checked == 0)
                    && next.is_some() == (*omitted > 0)
                    && next.as_ref().is_none_or(|c| token(c, 200))
            }
            Self::Selected {
                version,
                instance,
                epoch,
                row,
                ..
            } => {
                bound(*version, instance, epoch)
                    && row.valid()
                    && request
                        .row
                        .as_ref()
                        .is_some_and(|wanted| wanted.reference == row.reference)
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
            "reference":format!("{n:064x}"), "project":"api",
            "repository":{"ordinal":n % 3 + 1,"total":3},
            "actor":"owner", "state":"notTrusted", "route":"ownerTerminal"
        })
    }

    fn page(from: usize, to: usize, total: usize) -> Value {
        json!({
            "version":1, "state":"page", "instance":INSTANCE, "epoch":"e1", "at":5,
            "source":"read",
            "counts":{"checked":total + 2,"notTrusted":total,"unresolved":1},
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

    fn edited(wire: &Value, path: &str, value: &Value) -> Value {
        let mut wire = wire.clone();
        let (parent, key) = path.rsplit_once('/').unwrap();
        let parent = wire.pointer_mut(parent).unwrap();
        match key.parse::<usize>() {
            Ok(at) => parent[at] = value.clone(),
            Err(_) => parent[key] = value.clone(),
        }
        wire
    }

    #[test]
    fn a_page_crosses_whole_or_not_at_all() {
        let full = page(0, 100, 101);
        let reply = reading(&first(), full.clone()).expect("a full page passes");
        assert_eq!(serde_json::to_value(reply).unwrap(), full);
        assert!(reading(&after(), page(100, 101, 101)).is_ok());
        assert!(reading(&first(), page(0, 0, 0)).is_ok());
        // A name with no safe form is absent, never replaced.
        assert!(reading(&first(), edited(&full, "/rows/3/project", &json!(null))).is_ok());

        // Another request's reply never stands in for this one.
        assert!(reading(&first(), page(100, 101, 101)).is_err());
        assert!(reading(&after(), page(0, 100, 101)).is_err());
        assert!(reading(&after(), page(0, 0, 0)).is_err());

        let secret = "/home/owner/secret";
        let edits: [(&str, Value); 28] = [
            ("/version", json!(2)),
            ("/state", json!("other")),
            ("/instance", json!("17")),
            ("/epoch", json!("e2")),
            ("/extra", json!(secret)),
            ("/source", json!("partial")),
            ("/source", json!(null)),
            ("/observed", json!(99)),
            ("/omitted", json!(0)),
            ("/omitted", json!(-1)),
            ("/next", json!(null)),
            ("/next", json!("a b")),
            ("/counts/notTrusted", json!(100)),
            ("/counts/checked", json!(100)),
            ("/counts/unresolved", json!(null)),
            ("/counts/total", json!(104)),
            ("/rows/3/path", json!(secret)),
            ("/rows/3/project", json!(secret)),
            ("/rows/3/project", json!("Une phrase libre")),
            ("/rows/3/reference", json!(format!("{:064x}", 4))),
            ("/rows/3/reference", json!("r3")),
            ("/rows/3/actor", json!("chief")),
            ("/rows/3/state", json!("trusted")),
            ("/rows/3/route", json!("approve")),
            ("/rows/3/repository/ordinal", json!(0)),
            ("/rows/3/repository/ordinal", json!(4)),
            ("/rows/3/repository/name", json!("secret")),
            ("/rows/3/repository", json!(null)),
        ];
        for (path, value) in edits {
            assert_eq!(
                reading(&first(), edited(&full, path, &value)).unwrap_err(),
                Failure::Invalid,
                "{path} {value}"
            );
        }
        let mut crowded = page(0, 101, 101);
        assert!(reading(&first(), crowded.clone()).is_err());
        crowded["rows"].as_array_mut().unwrap().pop();
        assert!(reading(&first(), crowded).is_err());
    }

    // it: a page of nothing is only honest about a source it never recognised
    // when it claims no binding either.
    #[test]
    fn an_unread_source_claims_no_verified_binding() {
        let unread = edited(&page(0, 0, 0), "/source", &json!("unresolved"));
        assert!(reading(&first(), unread.clone()).is_err());
        let honest = edited(
            &unread,
            "/counts",
            &json!({"checked":0,"notTrusted":0,"unresolved":3}),
        );
        assert!(reading(&first(), honest).is_ok());
    }

    #[test]
    fn a_selection_must_name_the_requested_row() {
        let wanted = || {
            request(json!({"epoch":"e1","instance":INSTANCE,
                "row":{"reference":format!("{:064x}", 7)}}))
        };
        let selected = json!({"version":1,"state":"selected","instance":INSTANCE,"epoch":"e1",
            "at":9,"row":row(7)});
        let reply = reading(&wanted(), selected.clone()).unwrap();
        assert_eq!(serde_json::to_value(reply).unwrap(), selected);
        for (path, value) in [
            ("/row", row(8)),
            ("/row/repository/total", json!(1)),
            ("/instance", json!("f".repeat(32))),
            ("/epoch", json!("e2")),
            ("/version", json!(2)),
            ("/command", json!("claude")),
            ("/row/path", json!("/home/owner/secret")),
        ] {
            let wire = edited(&selected, path, &value);
            assert!(reading(&wanted(), wire).is_err(), "{path}");
        }
        assert!(reading(&first(), selected).is_err());
        assert!(reading(&wanted(), page(0, 1, 1)).is_err());
    }

    #[test]
    fn an_absent_reading_stays_distinct_and_carries_nothing() {
        for state in ["stale", "busy", "timedOut"] {
            let bare = json!({"version":1,"state":state});
            for request in [first(), after()] {
                let reply = reading(&request, bare.clone()).unwrap();
                assert_eq!(serde_json::to_value(reply).unwrap(), bare);
            }
            assert!(reading(&first(), edited(&bare, "/version", &json!(2))).is_err());
            let leaking = edited(&page(0, 1, 1), "/state", &json!(state));
            assert!(reading(&after(), leaking).is_err(), "{state}");
        }
    }

    #[test]
    fn malformed_requests_never_leave_the_window() {
        let row = json!({"reference":"a".repeat(64)});
        for value in [
            json!({"epoch":""}),
            json!({"epoch":"e".repeat(129)}),
            json!({"epoch":"e1","instance":INSTANCE}),
            json!({"epoch":"e1","cursor":"5.100.ab.cd"}),
            json!({"epoch":"e1","row":row}),
            json!({"epoch":"e1","instance":"42","cursor":"5.100.ab.cd"}),
            json!({"epoch":"e1","instance":INSTANCE,"cursor":"c".repeat(201)}),
            json!({"epoch":"e1","instance":INSTANCE,"cursor":"5.100.ab.cd","row":row}),
            json!({"epoch":"e1","instance":INSTANCE,"row":{"reference":"r7"}}),
        ] {
            let request: Request = serde_json::from_value(value.clone()).unwrap();
            assert!(!request.valid(), "{value}");
        }
        for value in [
            json!({"epoch":"e1","path":"/home/owner/secret"}),
            json!({"epoch":"e1","row":{"reference":"a".repeat(64),"trust":true}}),
        ] {
            assert!(serde_json::from_value::<Request>(value).is_err());
        }
        assert_eq!(
            serde_json::to_value(first()).unwrap(),
            json!({"epoch":"e1"})
        );
    }
}
