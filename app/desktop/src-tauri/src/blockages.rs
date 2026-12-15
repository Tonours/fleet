//! The blocked agents the host showed at one time, read on an explicit
//! gesture. Negotiated alone, with or without the queue and access checks.
//!
//! A page crosses only when its sums, its rows and the request agree. A
//! session the daemon could not settle stays a count with its reason: it never
//! reads as an agent that is not blocked.
use crate::Failure;
use crate::attention::{PAGE, hex, label, token};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

pub const METHOD: &str = "desktop-blockages";
const TRAVERSAL_MS: i64 = 120_000;

/// A first page names the epoch alone, a continuation adds its cursor. No
/// request names a row.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    epoch: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    instance: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cursor: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Reasons {
    foreign: usize,
    transition: usize,
    dialog: usize,
    identity: usize,
    background: usize,
    pane: usize,
    unknown: usize,
    unreadable: usize,
    timeout: usize,
    skipped: usize,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Counts {
    open: usize,
    blocked: usize,
    clear: usize,
    unresolved: usize,
    reasons: Reasons,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Rank {
    ordinal: usize,
    total: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum State {
    Blocked,
    BlockedOrError,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Row {
    reference: String,
    agent: Option<String>,
    rank: Rank,
    opened_at: Option<i64>,
    state: State,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "camelCase", deny_unknown_fields)]
pub enum Reply {
    #[serde(rename_all = "camelCase")]
    Page {
        version: u8,
        instance: String,
        epoch: String,
        evaluated_at: i64,
        observed_at: i64,
        partial: bool,
        counts: Box<Counts>,
        observed: usize,
        omitted: usize,
        rows: Vec<Row>,
        next: Option<String>,
    },
    Stale {
        version: u8,
    },
    Busy {
        version: u8,
    },
}

impl Request {
    /// Refused here, a malformed combination costs no call.
    pub(crate) fn valid(&self) -> bool {
        (1..=128).contains(&self.epoch.len())
            && self.instance.as_ref().is_none_or(|id| hex(id, 32))
            && self.cursor.as_ref().is_none_or(|c| token(c, 200))
            && self.instance.is_some() == self.cursor.is_some()
    }
}

impl Counts {
    /// Each open session is counted once, and each unresolved one has its
    /// reason.
    fn valid(&self) -> bool {
        let sum = |parts: &[usize]| {
            parts
                .iter()
                .try_fold(0usize, |sum, part| sum.checked_add(*part))
        };
        let r = &self.reasons;
        let reasons = [
            r.foreign,
            r.transition,
            r.dialog,
            r.identity,
            r.background,
            r.pane,
            r.unknown,
            r.unreadable,
            r.timeout,
            r.skipped,
        ];
        sum(&reasons) == Some(self.unresolved)
            && sum(&[self.blocked, self.clear, self.unresolved]) == Some(self.open)
    }
}

impl Reply {
    /// A reply must be well formed and must answer this very request.
    fn answers(&self, request: &Request) -> bool {
        match self {
            Self::Stale { version } | Self::Busy { version } => *version == 1,
            Self::Page {
                version,
                instance,
                epoch,
                evaluated_at,
                observed_at,
                partial,
                counts,
                observed,
                omitted,
                rows,
                next,
            } => {
                let mut seen = HashSet::new();
                let cut = counts.reasons.skipped > 0;
                *version == 1
                    && hex(instance, 32)
                    && *epoch == request.epoch
                    && request.instance.as_ref().is_none_or(|id| id == instance)
                    && (0..TRAVERSAL_MS).contains(&observed_at.saturating_sub(*evaluated_at))
                    && counts.valid()
                    && *partial == (counts.blocked > 0 || counts.unresolved > 0)
                    && rows.len() <= PAGE
                    && (!rows.is_empty() || counts.blocked == 0)
                    && rows.iter().all(|row| {
                        hex(&row.reference, 64)
                            && label(&row.agent)
                            && (1..=row.rank.total).contains(&row.rank.ordinal)
                            && row.rank.total <= counts.open
                            && row.state == rows[0].state
                            && seen.insert(&row.reference)
                    })
                    && if request.cursor.is_none() {
                        *observed == rows.len()
                    } else {
                        !rows.is_empty() && *observed > rows.len() && !cut
                    }
                    && observed.checked_add(*omitted) == Some(counts.blocked)
                    && next.is_some() == (*omitted > 0 && !cut)
                    && next.as_ref().is_none_or(|c| token(c, 200))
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
    const REASONS: [&str; 10] = [
        "foreign",
        "transition",
        "dialog",
        "identity",
        "background",
        "pane",
        "unknown",
        "unreadable",
        "timeout",
        "skipped",
    ];

    fn row(n: usize) -> Value {
        json!({
            "reference":format!("{n:064x}"), "agent":"iris",
            "rank":{"ordinal":n % 3 + 1,"total":3}, "openedAt":3, "state":"blockedOrError"
        })
    }

    fn page(from: usize, to: usize, total: usize) -> Value {
        let mut reasons = json!({});
        for reason in REASONS {
            reasons[reason] = json!(usize::from(reason == "dialog"));
        }
        json!({
            "version":1, "state":"page", "instance":INSTANCE, "epoch":"e1",
            "evaluatedAt":5, "observedAt":5, "partial":true,
            "counts":{"open":total + 3,"blocked":total,"clear":2,"unresolved":1,"reasons":reasons},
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

    /// `edits` are paths with their new value.
    fn edited(wire: &Value, edits: &[(&str, Value)]) -> Value {
        let mut wire = wire.clone();
        for (path, value) in edits {
            let (parent, key) = path.rsplit_once('/').unwrap();
            let parent = wire.pointer_mut(parent).unwrap();
            match key.parse::<usize>() {
                Ok(at) => parent[at] = value.clone(),
                Err(_) => parent[key] = value.clone(),
            }
        }
        wire
    }

    #[test]
    fn a_page_crosses_whole_or_not_at_all() {
        let full = page(0, 100, 101);
        let reply = reading(&first(), full.clone()).expect("a full page passes");
        assert_eq!(serde_json::to_value(reply).unwrap(), full);
        let last = edited(&page(100, 101, 101), &[("/observedAt", json!(60_005))]);
        assert!(reading(&after(), last.clone()).is_ok());
        assert!(reading(&first(), page(0, 0, 0)).is_ok());
        for (path, value) in [
            ("/rows/3/agent", json!(null)),
            ("/rows/3/openedAt", json!(null)),
        ] {
            assert!(reading(&first(), edited(&full, &[(path, value)])).is_ok());
        }

        // Another request's reply never stands in for this one.
        let restarted = edited(&last, &[("/instance", json!("f".repeat(32)))]);
        assert!(reading(&after(), restarted).is_err());
        assert!(reading(&first(), last).is_err());
        assert!(reading(&after(), page(0, 100, 101)).is_err());
        assert!(reading(&after(), page(0, 0, 0)).is_err());

        let secret = "/home/owner/secret";
        let edits: [(&str, Value); 34] = [
            ("/version", json!(2)),
            ("/state", json!("selected")),
            ("/instance", json!("17")),
            ("/epoch", json!("e2")),
            ("/extra", json!(secret)),
            ("/evaluatedAt", json!(6)),
            ("/evaluatedAt", json!(null)),
            ("/observedAt", json!("5")),
            ("/partial", json!(false)),
            ("/observed", json!(99)),
            ("/omitted", json!(0)),
            ("/omitted", json!(2)),
            ("/omitted", json!(-1)),
            ("/next", json!(null)),
            ("/next", json!("a b")),
            ("/counts/open", json!(103)),
            ("/counts/blocked", json!(100)),
            ("/counts/clear", json!(1)),
            ("/counts/unresolved", json!(0)),
            ("/counts/episode", json!(1)),
            ("/counts/reasons/dialog", json!(0)),
            ("/counts/reasons/dialog", json!(null)),
            ("/counts/reasons/unknown", json!(1)),
            ("/counts/reasons/other", json!(0)),
            ("/rows/3/agent", json!(secret)),
            ("/rows/3/agent", json!("Une phrase libre")),
            ("/rows/3/cwd", json!(secret)),
            ("/rows/3/since", json!(1)),
            ("/rows/3/reference", json!(format!("{:064x}", 4))),
            ("/rows/3/reference", json!("r3")),
            ("/rows/3/state", json!("waiting")),
            ("/rows/3/state", json!("blocked")),
            ("/rows/3/rank/ordinal", json!(0)),
            ("/rows/3/rank/ordinal", json!(4)),
        ];
        for (path, value) in edits {
            assert_eq!(
                reading(&first(), edited(&full, &[(path, value.clone())])).unwrap_err(),
                Failure::Invalid,
                "{path} {value}"
            );
        }
        assert!(reading(&first(), page(0, 101, 101)).is_err());
        let crowded = edited(&full, &[("/rows/3/rank/total", json!(105))]);
        assert!(reading(&first(), crowded).is_err());
    }

    #[test]
    fn an_empty_page_cannot_hide_blocked_sessions_or_outlive_the_traversal() {
        assert!(reading(&first(), page(0, 0, 2)).is_err());
        let next = page(100, 101, 101);
        assert!(reading(&after(), edited(&next, &[("/observedAt", json!(120_004))])).is_ok());
        assert!(reading(&after(), edited(&next, &[("/observedAt", json!(120_005))])).is_err());
    }

    // it: a budget that ran out gives no list to continue. What it left out
    // stays visible.
    #[test]
    fn a_cut_read_discloses_its_rows_and_has_no_next_page() {
        let cut = edited(
            &page(0, 100, 101),
            &[
                ("/next", json!(null)),
                ("/counts/unresolved", json!(8)),
                ("/counts/open", json!(111)),
                ("/counts/reasons/skipped", json!(7)),
            ],
        );
        assert!(reading(&first(), cut.clone()).is_ok());
        let continued = edited(&cut, &[("/next", json!("5.100.ab.cd"))]);
        assert!(reading(&first(), continued).is_err());
        let last = edited(
            &page(100, 101, 101),
            &[
                ("/counts/unresolved", json!(8)),
                ("/counts/open", json!(111)),
                ("/counts/reasons/skipped", json!(7)),
            ],
        );
        assert!(reading(&after(), last).is_err());
    }

    #[test]
    fn only_a_complete_and_calm_population_is_whole() {
        let calm = edited(
            &page(0, 0, 0),
            &[
                ("/counts/unresolved", json!(0)),
                ("/counts/open", json!(2)),
                ("/counts/reasons/dialog", json!(0)),
                ("/partial", json!(false)),
            ],
        );
        assert!(reading(&first(), calm.clone()).is_ok());
        assert!(reading(&first(), edited(&calm, &[("/partial", json!(true))])).is_err());
        assert!(
            reading(
                &first(),
                edited(&page(0, 0, 0), &[("/partial", json!(false))])
            )
            .is_err()
        );
        let huge = edited(&calm, &[("/counts/clear", json!(u64::MAX))]);
        assert!(reading(&first(), edited(&huge, &[("/counts/blocked", json!(3))])).is_err());
    }

    #[test]
    fn an_absent_reading_stays_distinct_and_carries_nothing() {
        for state in ["stale", "busy"] {
            let bare = json!({"version":1,"state":state});
            for request in [first(), after()] {
                let reply = reading(&request, bare.clone()).unwrap();
                assert_eq!(serde_json::to_value(reply).unwrap(), bare);
            }
            assert!(reading(&first(), edited(&bare, &[("/version", json!(2))])).is_err());
            let leaking = edited(&page(0, 1, 1), &[("/state", json!(state))]);
            assert!(reading(&first(), leaking).is_err(), "{state}");
        }
        assert!(reading(&first(), json!({"version":1,"state":"timedOut"})).is_err());
    }

    #[test]
    fn malformed_requests_never_leave_the_window() {
        for value in [
            json!({"epoch":""}),
            json!({"epoch":"e".repeat(129)}),
            json!({"epoch":"e1","instance":INSTANCE}),
            json!({"epoch":"e1","cursor":"5.100.ab.cd"}),
            json!({"epoch":"e1","instance":"42","cursor":"5.100.ab.cd"}),
            json!({"epoch":"e1","instance":INSTANCE,"cursor":"c".repeat(201)}),
        ] {
            let request: Request = serde_json::from_value(value.clone()).unwrap();
            assert!(!request.valid(), "{value}");
        }
        for value in [
            json!({"epoch":"e1","row":{"reference":"a".repeat(64)}}),
            json!({"epoch":"e1","agent":"iris"}),
        ] {
            assert!(serde_json::from_value::<Request>(value).is_err());
        }
        assert_eq!(
            serde_json::to_value(first()).unwrap(),
            json!({"epoch":"e1"})
        );
    }
}
