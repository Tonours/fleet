//! The orders of the host: the ones that go on, the last ones that closed, or
//! one in full. Negotiated alone, so its absence changes nothing else.
//!
//! Only the fields named here cross. What a newer daemon adds stays behind.
use crate::Failure;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

pub const METHOD: &str = "desktop-orders";
pub(crate) mod learning;

/// A first page names nothing. A next one names the closed order it follows,
/// and an order asked in full names itself.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    before: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    order: Option<String>,
    /// The mark of the page that the window has: the answer waits for another one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    after: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Phase {
    Admitted,
    Planning,
    Building,
    Checking,
    Reviewing,
    Ready,
    Delivered,
    Abandoned,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Who {
    Agent,
    Owner,
    Fleet,
    Github,
    Nobody,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Standing {
    Given,
    Declared,
    Waiting,
    Unread,
    Missing,
}

#[derive(Debug, Serialize, Deserialize)]
struct Piece {
    name: String,
    state: Standing,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    when: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ask: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    why: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Pull {
    number: i64,
    url: String,
    /// The commit now proposed. An older daemon does not say it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    head: Option<String>,
    weakened: Vec<String>,
    /// Each required check on the last commit, or each one that reported when none is
    /// required. An older daemon gives none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    checks: Option<Vec<Check>>,
    /// The checks that the base does not ask for, once the owner can merge or merged.
    /// An older daemon gives none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    optional: Option<Optional>,
}

/// What became of the checks that nothing requires.
#[derive(Debug, Serialize, Deserialize)]
struct Optional {
    failed: Vec<String>,
    more: u64,
    running: bool,
    /// Whether the daemon read all of them, and which ones are required.
    whole: bool,
}

#[derive(Debug, Serialize, Deserialize)]
struct Check {
    name: String,
    state: CheckState,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum CheckState {
    Passed,
    Running,
    Failed,
    Skipped,
    Missing,
    Unread,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Proof {
    Shown,
    Contradicted,
    Unchecked,
}

/// One sentence of the owner on the change, and what its last review says of it.
#[derive(Debug, Serialize, Deserialize)]
struct Expectation {
    name: String,
    text: String,
    state: Proof,
    place: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Tally {
    ms: BTreeMap<String, i64>,
    plans: u64,
    versions: u64,
    logic: u64,
    threat: u64,
    failed: u64,
    high: u64,
    wakes: u64,
    stalls: u64,
    retries: u64,
}

/// The tokens an order used, that no cache gave.
#[derive(Debug, Serialize, Deserialize)]
struct Cost {
    total: u64,
    steps: BTreeMap<String, u64>,
    /// Whether every agent said what it used: if not, the count is a least.
    whole: bool,
}

#[derive(Debug, Serialize, Deserialize)]
struct OpenPull {
    number: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    branch: Option<String>,
}

/// Structured hold data from the daemon. Unknown `kind` or `install` values
/// cross as strings so the window falls back on the sentence without rejecting
/// the page.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Held {
    kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    machine: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    command: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    install: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    count: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    axis: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    base: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pulls: Vec<OpenPull>,
}

/// Deserializes `held` leniently: a future or malformed payload is dropped alone
/// so the page still crosses and the window falls back on the sentence.
fn held_or_none<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Held>, D::Error> {
    let raw = Option::<serde_json::Value>::deserialize(deserializer)?;
    let Some(value) = raw else {
        return Ok(None);
    };
    Ok(serde_json::from_value::<Held>(value)
        .ok()
        .filter(|held| named(&held.kind)))
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    id: String,
    project: String,
    /// Tells apart the same request on two repos of a project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    repo: Option<String>,
    slug: String,
    /// The name its request asked for, when it was started again under the next one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    asked: Option<String>,
    title: Option<String>,
    phase: Phase,
    who: Who,
    action: String,
    /// Since when it waits for its owner. An older daemon does not say it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    waits_since: Option<i64>,
    hold: Option<String>,
    /// Structured hold data, when the order waits for its owner. An older daemon leaves it out;
    /// a malformed or incompatible future payload is dropped alone so the page still crosses.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "held_or_none"
    )]
    held: Option<Held>,
    /// Why its owner put it aside.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    suspended: Option<String>,
    /// What makes its proof weaker than a rule on GitHub would. An older daemon says nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    caution: Option<String>,
    /// What this daemon can do of it now. An older one says nothing.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    acts: Vec<String>,
    stale: bool,
    thread: Option<String>,
    /// Names the agent of the order, so that a window shows what it does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    thread_id: Option<String>,
    pr: Option<Pull>,
    evidence: Vec<Piece>,
    /// How much its last reviews found that holds nothing back. An older daemon does not say it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    remarks: Option<u64>,
    /// None when its owner said nothing, and from an older daemon.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    expectations: Option<Vec<Expectation>>,
    created_at: i64,
    closed_at: Option<i64>,
    moved_at: Option<i64>,
    tally: Tally,
    /// An older daemon counts none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cost: Option<Cost>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Step {
    phase: Phase,
    at: i64,
}

#[derive(Debug, Serialize, Deserialize)]
struct Finding {
    severity: String,
    text: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Review {
    axis: String,
    round: Option<u64>,
    /// The commit it read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    head: Option<String>,
    findings: Option<Vec<Finding>>,
    questions: Option<Vec<Finding>>,
    not_reviewed: Option<Vec<String>>,
    #[serde(default)]
    omitted: u64,
}

#[derive(Debug, Serialize, Deserialize)]
struct Fact {
    kind: String,
    by: String,
    at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    phase: Option<Phase>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    axis: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    round: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    status: Option<String>,
    /// How much of what a review found stands in the way. An older daemon does not say it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    blocking: Option<u64>,
    /// How much of it does not. An older daemon does not say it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    remarks: Option<u64>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Full {
    #[serde(flatten)]
    row: Row,
    steps: Vec<Step>,
    reviews: Vec<Review>,
    /// What its agent wrote of the objections that only it answered. Fleet did not check it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    answer: Option<String>,
    missing_at_merge: Option<Vec<String>>,
    facts: Vec<Fact>,
    earlier: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    learning: Option<learning::OutcomeRecord>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum StudyStatus {
    Running,
    Complete,
    Failed,
}

/// One study, and how many of its orders each project, each tool and each way of
/// reading counts. What the daemon does not know is absent, not zero.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StudyRun {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    id: Option<String>,
    status: StudyStatus,
    orders: u64,
    started_at: Option<i64>,
    ended_at: Option<i64>,
    reason: Option<String>,
    model: Option<String>,
    partial: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    projects: Option<BTreeMap<String, u64>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tools: Option<BTreeMap<String, u64>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    traces: Option<BTreeMap<String, u64>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    requested_model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    effective_model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    runner: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reader: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    refused: Option<u64>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Quote {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    id: Option<String>,
    order: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    project: Option<String>,
    quote: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Decision {
    Open,
    Started,
    Dismissed,
}

#[derive(Debug, Serialize, Deserialize)]
struct Improvement {
    id: String,
    target: String,
    title: String,
    cause: String,
    request: String,
    proof: String,
    evidence: Vec<Quote>,
    /// The study that named it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    study: Option<String>,
    state: Decision,
    work: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    metric: Option<learning::Metric>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    remedy: Option<learning::Remedy>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    learning: Option<learning::Progress>,
}

/// What a reader found in the traces of the last orders.
#[derive(Debug, Serialize, Deserialize)]
pub struct Study {
    every: u64,
    unread: u64,
    last: Option<StudyRun>,
    /// The other studies that the improvements come from, the last one first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    earlier: Vec<StudyRun>,
    improvements: Vec<Improvement>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    diagnostics: Option<learning::Diagnostics>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Reply {
    One {
        version: u8,
        at: String,
        order: Box<Full>,
    },
    Page {
        version: u8,
        at: String,
        /// Names this page, for the call that waits for the next one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mark: Option<String>,
        #[serde(default)]
        projects: Vec<String>,
        /// Whether a start takes what the owner expects: an older daemon refuses it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expectations: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        learning: Option<bool>,
        /// How many changes of its line are proposed for a project.
        #[serde(default)]
        lessons: BTreeMap<String, u64>,
        #[serde(
            default,
            rename = "blockedLessons",
            skip_serializing_if = "BTreeMap::is_empty"
        )]
        blocked_lessons: BTreeMap<String, u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        study: Option<Box<Study>>,
        open: Vec<Row>,
        closed: Vec<Row>,
        next: Option<String>,
    },
}

pub(crate) fn named(id: &str) -> bool {
    (1..=128).contains(&id.len())
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

impl Request {
    /// Refused here, a malformed combination costs no call.
    pub(crate) fn valid(&self) -> bool {
        let names = [&self.before, &self.order, &self.after];
        names.iter().filter(|name| name.is_some()).count() <= 1
            && names.into_iter().flatten().all(|id| named(id))
    }
}

impl Row {
    fn valid(&self) -> bool {
        let closed = matches!(self.phase, Phase::Delivered | Phase::Abandoned);
        let link = |pull: &Pull| pull.url.starts_with("https://github.com/");
        named(&self.id) && closed == self.closed_at.is_some() && self.pr.as_ref().is_none_or(link)
    }
}

impl Reply {
    /// A reply must be well formed and must answer this very request.
    fn answers(&self, request: &Request) -> bool {
        match self {
            Self::One { version, order, .. } => {
                *version == 1 && order.row.valid() && request.order.as_ref() == Some(&order.row.id)
            }
            Self::Page {
                version,
                open,
                closed,
                next,
                study,
                ..
            } => {
                let mut seen = HashSet::new();
                *version == 1
                    && request.order.is_none()
                    && (request.before.is_none() || open.is_empty())
                    && study.as_ref().is_none_or(|study| {
                        let mut ids = HashSet::new();
                        let all = &study.improvements;
                        all.iter().all(|one| named(&one.id) && ids.insert(&one.id))
                    })
                    && open.iter().all(|row| row.closed_at.is_none())
                    && closed.iter().all(|row| row.closed_at.is_some())
                    && open
                        .iter()
                        .chain(closed)
                        .all(|row| row.valid() && seen.insert(&row.id))
                    && next
                        .as_ref()
                        .is_none_or(|next| closed.last().is_some_and(|row| row.id == *next))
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

    fn row(id: &str, phase: &str) -> Value {
        let closed = ["delivered", "abandoned"].contains(&phase);
        json!({
            "id":id, "project":"web", "slug":"login", "title":"Fix the login.", "phase":phase,
            "who":"agent", "action":"review.logic: round 1", "hold":null, "suspended":"later", "caution":"main requires no check", "acts":["resume"], "stale":false,
            "thread":"working", "threadId":"t1", "pr":{"number":7,"url":"https://github.com/acme/web/pull/7","weakened":[],"checks":[{"name":"Tests","state":"running"}],"optional":{"failed":["compare"],"more":2,"running":true,"whole":false}},
            "evidence":[{"name":"plan.ready","state":"given"}],
            "expectations":[{"name":"expected","text":"it opens","state":"shown","place":"a.rs:3"}], "createdAt":1,
            "closedAt":closed.then_some(9), "movedAt":2, "waitsSince":1,
            "tally":{"ms":{"planning":4},"plans":1,"versions":1,"logic":1,"threat":0,"failed":0,
                "high":0,"wakes":0,"stalls":0,"retries":0}
        })
    }

    fn study() -> Value {
        json!({"every":10, "unread":2,
            "last":{"status":"complete","orders":10,"startedAt":1,"endedAt":2,"reason":null,
                "model":"m","partial":1},
            "improvements":[{"id":"i1-1","target":"web","title":"Name the check","cause":"c","request":"r",
                "proof":"p","evidence":[{"order":"login","quote":"q"}],"state":"open","work":null}]})
    }

    fn page() -> Value {
        json!({"version":1, "at":"now", "mark":"0a", "projects":["web"], "expectations":true, "lessons":{"web":1}, "study":study(), "open":[row("web-1","reviewing")],
            "closed":[row("web-0","delivered")], "next":"web-0"})
    }

    fn one() -> Value {
        let mut order = row("web-1", "reviewing");
        order["steps"] = json!([{"phase":"admitted","at":1}]);
        order["reviews"] = json!([{"axis":"logic","round":1,"head":"abc","findings":[{"severity":"high","text":"x"}],
            "questions":[],"attackTests":null,"notReviewed":[],"omitted":0}]);
        order["missingAtMerge"] = json!(null);
        order["facts"] = json!([{"kind":"submit","by":"agent","at":3}]);
        order["earlier"] = json!(0);
        json!({"version":1, "at":"now", "order":order})
    }

    fn asked(value: Value) -> Request {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn a_reply_crosses_only_when_it_answers_the_request() {
        let first = asked(json!({}));
        let full = asked(json!({"order":"web-1"}));
        assert_eq!(
            serde_json::to_value(reading(&first, page()).unwrap()).unwrap(),
            page()
        );
        let shown = serde_json::to_value(reading(&full, one()).unwrap()).unwrap();
        assert_eq!(
            shown["order"]["reviews"][0]["findings"][0]["severity"],
            "high"
        );
        assert_eq!(shown["order"]["reviews"][0]["attackTests"], json!(null));
        let mut older = page();
        older.as_object_mut().unwrap().remove("study");
        older.as_object_mut().unwrap().remove("mark");
        older.as_object_mut().unwrap().remove("expectations");
        for new in ["threadId", "caution", "waitsSince", "expectations"] {
            older["open"][0].as_object_mut().unwrap().remove(new);
        }
        let pull = older["open"][0]["pr"].as_object_mut().unwrap();
        pull.remove("checks");
        pull.remove("optional");
        let shown = serde_json::to_value(reading(&first, older.clone()).unwrap()).unwrap();
        assert_eq!(shown, older);
        let mut early = older.clone();
        early["open"][0]["pr"]["optional"] = json!(null);
        let shown = serde_json::to_value(reading(&first, early).unwrap()).unwrap();
        assert_eq!(shown, older, "an order that its owner cannot merge yet");
        let mut none = page();
        none["open"][0]["expectations"] = json!(null);
        assert!(reading(&first, none).is_ok());
        assert!(reading(&asked(json!({"after":"0a"})), page()).is_ok());
        assert!(reading(&first, one()).is_err());
        assert!(reading(&full, page()).is_err());
        assert!(reading(&asked(json!({"order":"web-2"})), one()).is_err());
        // The open ones are on the first page alone.
        assert!(reading(&asked(json!({"before":"web-2"})), page()).is_err());
    }

    #[test]
    fn what_a_contested_order_adds_crosses_or_is_left_out() {
        for (path, value) in [
            ("/open/0/pr/head", json!("def")),
            ("/open/0/remarks", json!(3)),
            ("/order/pr/head", json!("def")),
            ("/order/reviews/0/head", json!("abc")),
            ("/order/facts/0/blocking", json!(0)),
            ("/order/facts/0/remarks", json!(3)),
            ("/order/answer", json!("**Mended**")),
        ] {
            let (request, whole) = if path.starts_with("/open") {
                (json!({}), page())
            } else {
                (json!({"order":"web-1"}), one())
            };
            let (place, key) = path.rsplit_once('/').unwrap();
            for sent in [None, Some(json!(null)), Some(value)] {
                let mut reply = whole.clone();
                let fields = reply.pointer_mut(place).unwrap().as_object_mut().unwrap();
                fields.remove(key);
                fields.extend(sent.clone().map(|value| (key.to_string(), value)));
                let read = reading(&asked(request.clone()), reply).unwrap();
                let shown = serde_json::to_value(read).unwrap();
                let crossed = shown.pointer(path).cloned();
                assert_eq!(crossed, sent.filter(|value| !value.is_null()), "{path}");
            }
        }
    }

    #[test]
    fn factory_learning_is_optional_and_only_counts_and_evidence_cross_the_bridge() {
        let mut first = page();
        first["learning"] = json!(true);
        first["study"]["last"]["refused"] = json!(2);
        let sample = json!({"orders":1,"metrics":{"tests":{"eligible":1,"affected":1,"unknown":0,"interval":[0.2,1.0]}},
            "recurring":[],"causes":{},"outcomes":{"unknown":1},"restarted":0,"questions":2,"retries":0,"contested":0,
            "reviews":1,"submissions":1,"unruled":0,"elapsed":{"known":1,"ms":600},
            "cost":{"whole":1,"partial":0,"missing":0,"tokens":100},"truncated":false});
        let mut before = sample.clone();
        let origin = json!({"distinct": 1, "unknown": 0, "name": "private"});
        let settings = json!({"model":origin, "effort":origin, "rules":origin, "recipe":origin});
        before["provenance"] = settings.clone();
        for (key, value) in [
            ("scanned", json!(1)),
            ("unknown", json!(0)),
            ("ids", json!(["o1"])),
            ("available", json!(["o1"])),
        ] {
            before[key] = value;
        }
        let mut diagnostics = sample;
        diagnostics["pilot"] =
            json!({"orders":1,"planned":1,"unknown":1,"failures":0,"decision":"undecided"});
        first["study"]["diagnostics"] = diagnostics;
        first["blockedLessons"] = json!({"web":2});
        let item = &mut first["study"]["improvements"][0];
        item["metric"] = json!("tests");
        item["remedy"] = json!("check");
        item["learning"] = json!({"revision":2,"stage":"open","bound":true,"route":"order","pruned":false,
            "canVerify":false,"witnesses":{"o7":{"project":"web","slug":"menu","task":"private"}},
            "guardrails":["rework","tests"],"rollback":false,"horizon":10,"reportIncluded":false,
            "comparison":{"trigger":1,"from":1,"before":before,"after":null,"provenance":settings},
            "report":{"at":2,"suite":"abc","baseline":"def","runner":"offline","metric":"tests","trials":1,
                "status":"inconclusive","reason":"offline","scores":[{
                    "id":"ref","model":"claude-test","effort":"medium","prompt":"standard","rules":"def",
                    "passed":1,"wins":0,"losses":0,"controls":1,"elapsedMs":24,"fresh":20,"costMicros":70,
                    "transcript":"private"
                }]},"raw":"private"});
        let crossed = |v: &Value| {
            serde_json::to_value(reading(&asked(json!({})), v.clone()).unwrap()).unwrap()
        };
        let reply = crossed(&first);
        assert_eq!(reply["learning"], true);
        assert_eq!(reply["blockedLessons"]["web"], 2);
        assert_eq!(reply["study"]["last"]["refused"], 2);
        assert_eq!(reply["study"]["diagnostics"]["pilot"]["unknown"], 1);
        let learned = &reply["study"]["improvements"][0]["learning"];
        assert_eq!(learned["canVerify"], false);
        // A fresh proposal has no comparison after activation and no cited verdict.
        let mut fresh = first.clone();
        fresh["study"]["improvements"][0]["learning"]
            .as_object_mut()
            .unwrap()
            .remove("witnesses");
        let ordinary = crossed(&fresh);
        let open = &ordinary["study"]["improvements"][0]["learning"];
        assert_eq!(open["stage"], "open");
        assert!(open.get("witnesses").is_none());
        assert!(open.get("workGeneration").is_none());
        let mut started = fresh.clone();
        let tracked = &mut started["study"]["improvements"][0]["learning"];
        tracked["stage"] = json!("working");
        tracked["workKind"] = json!("thread");
        tracked["workGeneration"] = json!("original");
        assert_eq!(
            crossed(&started)["study"]["improvements"][0]["learning"]["workGeneration"],
            "original"
        );
        let mut legacy = first.clone();
        let old = &mut legacy["study"]["improvements"][0]["learning"];
        old["bound"] = json!(false);
        old["needsConfirmation"] = json!(true);
        old["legacyTarget"] = json!({"confirmation":"private"});
        let shown = crossed(&legacy);
        assert_eq!(
            shown["study"]["improvements"][0]["learning"]["needsConfirmation"],
            true
        );
        assert!(!shown.to_string().contains("private"));
        assert_eq!(
            learned["comparison"]["provenance"]["model"],
            json!({"distinct":1,"unknown":0})
        );
        assert_eq!(
            learned["comparison"]["before"]["provenance"]["rules"]["unknown"],
            0
        );
        assert_eq!(
            learned["witnesses"]["o7"],
            json!({"project":"web","slug":"menu"})
        );
        assert_eq!(learned["report"]["scores"][0]["fresh"], 20);
        assert_eq!(learned["comparison"]["before"]["ids"], json!(["o1"]));
        assert!(!reply.to_string().contains("private"));
        first["study"]["improvements"][0]["learning"]["stage"] = json!("bogus");
        assert!(reading(&asked(json!({})), first).is_err());
        let mut detail = one();
        detail["order"]["phase"] = json!("delivered");
        detail["order"]["closedAt"] = json!(9);
        detail["order"]["learning"] = json!({"revision":1,"outcome":"escaped","cause":"review","pr":4,"suggestions":[6],
            "traces":{"complete":false,"countersComplete":true,"traces":1,"repeatedReads":2,"harnesses":["pi"],"path":"private"}});
        let answer = reading(&asked(json!({"order":"web-1"})), detail).unwrap();
        let shown = serde_json::to_value(answer).unwrap();
        assert_eq!(shown["order"]["learning"]["traces"]["repeatedReads"], 2);
        assert_eq!(
            shown["order"]["learning"]["traces"]["countersComplete"],
            true
        );
        assert_eq!(shown["order"]["learning"]["pr"], 4);
        assert!(!shown.to_string().contains("private"));
    }

    #[test]
    fn what_a_study_read_crosses_and_what_it_does_not_know_stays_out() {
        let crossed = |page: &Value| {
            let shown = reading(&asked(json!({})), page.clone()).expect("a page");
            serde_json::to_value(shown).unwrap()["study"].clone()
        };
        let mut told = page();
        let mut last = told["study"]["last"].clone();
        last["id"] = json!("study-2");
        last["projects"] = json!({"api":3,"web":7});
        last["tools"] = json!({"claude":8,"codex":3,"unknown":1});
        last["traces"] = json!({"none":2,"part":1,"whole":7});
        let mut earlier = last.clone();
        earlier["id"] = json!("study-1");
        told["study"]["last"] = last;
        told["study"]["earlier"] = json!([earlier]);
        told["study"]["improvements"][0]["study"] = json!("study-1");
        told["study"]["improvements"][0]["evidence"][0]["id"] = json!("o-1");
        told["study"]["improvements"][0]["evidence"][0]["project"] = json!("web");
        assert_eq!(crossed(&told), told["study"]);

        let mut kept = page();
        for unknown in ["tools", "traces"] {
            kept["study"]["last"][unknown] = json!(null);
        }
        assert_eq!(crossed(&kept), page()["study"], "null is not zero");
    }

    #[test]
    fn one_wrong_row_refuses_the_page() {
        for (path, value) in [
            ("/version", json!(2)),
            ("/open/0/id", json!("web-0")),
            ("/open/0/id", json!("../x")),
            ("/open/0/phase", json!("lost")),
            ("/open/0/who", json!("root")),
            ("/open/0/closedAt", json!(3)),
            ("/closed/0/closedAt", json!(null)),
            ("/open/0/pr/url", json!("javascript:alert(1)")),
            ("/open/0/pr/checks/0/state", json!("lost")),
            ("/open/0/pr/optional/more", json!(-1)),
            ("/open/0/expectations/0/state", json!("given")),
            ("/next", json!("web-1")),
            ("/study/last/status", json!("lost")),
            ("/study/improvements/0/id", json!("../x")),
            ("/study/improvements/0/state", json!("merged")),
        ] {
            let mut wrong = page();
            *wrong.pointer_mut(path).unwrap() = value;
            assert!(reading(&asked(json!({})), wrong).is_err(), "{path}");
        }
    }

    #[test]
    fn malformed_requests_never_leave_the_window() {
        for value in [
            json!({"order":"web-1","before":"web-0"}),
            json!({"after":"0a","before":"web-0"}),
            json!({"after":""}),
            json!({"order":""}),
            json!({"order":"a b"}),
            json!({"before":"e".repeat(129)}),
        ] {
            assert!(!asked(value.clone()).valid(), "{value}");
        }
        assert!(serde_json::from_value::<Request>(json!({"id":"web-1"})).is_err());
        assert!(asked(json!({})).valid());
    }

    #[test]
    fn structured_hold_crosses_and_unknown_kinds_still_cross_for_sentence_fallback() {
        let mut with_held = page();
        with_held["open"][0]["held"] = json!({
            "kind": "command",
            "machine": "atelier",
            "file": "/opt/fleet/bin/fleet",
            "install": "plugin"
        });
        let shown =
            serde_json::to_value(reading(&asked(json!({})), with_held.clone()).unwrap()).unwrap();
        assert_eq!(shown["open"][0]["held"], with_held["open"][0]["held"]);

        let mut future = page();
        future["open"][0]["held"] = json!({
            "kind": "futureHold",
            "machine": "atelier",
            "install": "futureInstall"
        });
        let shown =
            serde_json::to_value(reading(&asked(json!({})), future.clone()).unwrap()).unwrap();
        assert_eq!(shown["open"][0]["held"], future["open"][0]["held"]);

        let mut bad = page();
        bad["open"][0]["held"] = json!({"kind": "../bad"});
        let shown = serde_json::to_value(reading(&asked(json!({})), bad).unwrap()).unwrap();
        assert!(shown["open"][0].get("held").is_none(), "{shown}");

        let mut wrong_shape = page();
        wrong_shape["open"][0]["held"] = json!({"kind": "futureHold", "count": "not-a-number"});
        let shown = serde_json::to_value(reading(&asked(json!({})), wrong_shape).unwrap()).unwrap();
        assert!(shown["open"][0].get("held").is_none(), "{shown}");
    }
}
