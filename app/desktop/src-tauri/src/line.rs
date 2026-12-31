//! The line of a project, which its owner reads and changes, and what they ask
//! of one order. The daemon answers a refusal as a reply: a refused call would
//! mean that this device lost its right.
use crate::Failure;
use crate::orders::learning::Change;
use crate::orders::named;
use serde::{Deserialize, Serialize};

pub const METHOD: &str = "desktop-line";
pub const ACT: &str = "desktop-order";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Step {
    name: String,
    ask: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Workflow {
    threat_always: bool,
    keep: Vec<String>,
    reviewers: Vec<String>,
    /// Said even when it is null: left out, it would erase the one that is set.
    #[serde(deserialize_with = "Option::deserialize")]
    wakes: Option<u8>,
    steps: Vec<Step>,
    guidance: Vec<String>,
    #[serde(default)]
    dismissed: Vec<String>,
}

/// A window that changes the line sends all of it, over the revision it read,
/// which a project that never had one lacks.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    project: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    revision: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    workflow: Option<Workflow>,
    /// A request being written, to learn which reserved names it writes as a path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    task: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Piece {
    name: String,
    when: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Recipe {
    evidence: Vec<Piece>,
    keep: Vec<String>,
    /// The names that an order may change, for a Threat review of each version.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    open: Option<Vec<String>>,
    wakes: u8,
}

/// The one thing that a proposal adds to the line.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Answer {
    threat_always: bool,
    wakes: Option<u8>,
    step: Option<Step>,
    guidance: Option<String>,
}

/// What came back in the last orders, and what would answer it.
#[derive(Debug, Serialize, Deserialize)]
struct Lesson {
    id: String,
    kind: String,
    value: Option<String>,
    orders: Vec<String>,
    of: u64,
    add: Answer,
}

#[derive(Debug, Serialize, Deserialize)]
struct Count {
    seen: u64,
    of: u64,
}

/// What came of an answer that the line has.
#[derive(Debug, Serialize, Deserialize)]
struct Effect {
    id: String,
    kind: String,
    value: Option<String>,
    before: Count,
    after: Count,
}

#[derive(Debug, Serialize, Deserialize)]
struct Capacity {
    used: u64,
    max: u64,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Rule {
    field: String,
    label: String,
    exposures: u64,
    since: Option<i64>,
    last_used: Option<i64>,
    eligible: u64,
    recurrences: u64,
    last_hit: Option<i64>,
    suggestion: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Blocked {
    id: String,
    kind: String,
    value: Option<String>,
    orders: Vec<String>,
    of: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    add: Option<Answer>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Health {
    capacity: std::collections::BTreeMap<String, Capacity>,
    rules: Vec<Rule>,
    blocked: Vec<Blocked>,
    sample: u64,
    limit: u64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Reply {
    version: u8,
    project: String,
    file: String,
    revision: Option<String>,
    problem: Option<String>,
    refused: Option<String>,
    workflow: Workflow,
    recipe: Recipe,
    #[serde(default)]
    lessons: Vec<Lesson>,
    #[serde(default)]
    effects: Vec<Effect>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    health: Option<Health>,
    /// The reserved names that the request asked about writes as a path.
    #[serde(default)]
    named: Vec<String>,
    families: Vec<String>,
}

impl Request {
    /// Refused here, a malformed line costs no call.
    pub(crate) fn valid(&self) -> bool {
        named(&self.project) && (self.workflow.is_some() || self.revision.is_none())
    }
}

/// A reply is about the project asked, and one that refused nothing has the
/// line that was sent.
pub(crate) fn reading(request: &Request, result: serde_json::Value) -> Result<Reply, Failure> {
    let saved = |reply: &Reply| {
        let sent = request.workflow.as_ref();
        reply.refused.is_some() || sent.is_none_or(|sent| *sent == reply.workflow)
    };
    serde_json::from_value::<Reply>(result)
        .ok()
        .filter(|reply| reply.version == 1 && reply.project == request.project && saved(reply))
        .ok_or(Failure::Invalid)
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "act", rename_all = "lowercase", deny_unknown_fields)]
pub enum Act {
    #[serde(rename_all = "camelCase")]
    Start {
        project: String,
        slug: String,
        task: String,
        /// The folder of one of the project's repos, named when it has several.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        repo: Option<String>,
        /// What the owner expects of the change, for a daemon that takes it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expected: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        must_not_change: Option<String>,
    },
    Retry {
        id: String,
    },
    Abandon {
        id: String,
        reason: String,
    },
    Suspend {
        id: String,
        reason: String,
    },
    Resume {
        id: String,
    },
    Study {},
    Improve {
        id: String,
    },
    Learn {
        id: String,
        revision: u64,
        change: Change,
    },
    Dismiss {
        id: String,
    },
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Done {
    version: u8,
    order: Option<String>,
    refused: Option<String>,
}

impl Act {
    pub(crate) fn valid(&self) -> bool {
        match self {
            Self::Start {
                project,
                slug,
                task,
                repo,
                ..
            } => {
                named(project)
                    && named(slug)
                    && !task.trim().is_empty()
                    && repo.as_ref().is_none_or(|repo| repo.starts_with('/'))
            }
            Self::Study {} => true,
            Self::Learn {
                id,
                revision,
                change,
            } => named(id) && *revision <= 9_007_199_254_740_991 && change.valid(),
            Self::Retry { id }
            | Self::Resume { id }
            | Self::Improve { id }
            | Self::Dismiss { id } => named(id),
            Self::Abandon { id, reason } | Self::Suspend { id, reason } => {
                named(id) && !reason.trim().is_empty()
            }
        }
    }
}

/// Either the order acted on, or why nothing was done.
pub(crate) fn done(act: &Act, result: serde_json::Value) -> Result<Done, Failure> {
    let same = |done: &Done| match (act, &done.order) {
        (_, None) => done.refused.is_some(),
        // What it starts has a name of its own.
        (
            Act::Start { .. }
            | Act::Study {}
            | Act::Improve { .. }
            | Act::Learn {
                change: Change::Launch { .. },
                ..
            },
            Some(id),
        ) => named(id) && done.refused.is_none(),
        (
            Act::Retry { id: asked }
            | Act::Abandon { id: asked, .. }
            | Act::Suspend { id: asked, .. }
            | Act::Resume { id: asked }
            | Act::Learn { id: asked, .. }
            | Act::Dismiss { id: asked },
            Some(id),
        ) => asked == id && done.refused.is_none(),
    };
    serde_json::from_value::<Done>(result)
        .ok()
        .filter(|done| done.version == 1 && same(done))
        .ok_or(Failure::Invalid)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn own(wakes: Value) -> Value {
        json!({"threatAlways":true, "keep":["migrations"], "reviewers":["zai"], "wakes":wakes,
            "steps":[{"name":"changelog","ask":"add a line"}], "guidance":["Use npm."], "dismissed":["stall"]})
    }

    fn reply(workflow: Value) -> Value {
        json!({"version":1, "project":"web", "file":"/c/workflows/web.json", "revision":"r2",
            "lessons":[{"id":"check:lint","kind":"check","value":"lint","orders":["a","b"],"of":5,
                "add":{"threatAlways":false,"wakes":null,"step":null,"guidance":"Run lint."}}],
            "effects":[{"id":"threat","kind":"threat","value":null,"before":{"seen":2,"of":5},
                "after":{"seen":0,"of":1}}],
            "problem":null, "refused":null, "workflow":workflow, "families":["zai"], "x":1,
            "recipe":{"evidence":[{"name":"plan.ready","from":"repository","when":null,"ask":null}],
                "keep":["scripts"], "wakes":3}})
    }

    #[test]
    fn a_line_goes_back_whole_and_a_part_of_it_is_no_request() {
        let whole = json!({"project":"web","revision":"r1","workflow":own(json!(null))});
        let sent: Request = serde_json::from_value(whole.clone()).unwrap();
        assert!(sent.valid());
        assert_eq!(serde_json::to_value(sent).unwrap(), whole);
        let read: Request = serde_json::from_value(json!({"project":"web"})).unwrap();
        assert_eq!(
            serde_json::to_value(&read).unwrap(),
            json!({"project":"web"})
        );
        let part = |without: &str| {
            let mut part = own(json!(null));
            part.as_object_mut().unwrap().remove(without);
            part
        };
        for bad in [
            json!({"project":"web","revision":"r1","workflow":part("wakes")}),
            json!({"project":"../web"}),
            json!({"project":""}),
            json!({"project":"web","revision":"r1"}),
            json!({"project":"web","revision":"r1","workflow":part("keep")}),
            json!({"project":"web","workflow":null,"revision":"r1"}),
        ] {
            let read = serde_json::from_value::<Request>(bad.clone());
            assert!(!read.is_ok_and(|read| read.valid()), "{bad}");
        }
    }

    #[test]
    fn a_reply_has_the_line_that_was_sent_or_says_why_not() {
        let sent = json!({"project":"web","revision":"r1","workflow":own(json!(2))});
        let sent: Request = serde_json::from_value(sent).unwrap();
        let shown = reading(&sent, reply(own(json!(2)))).unwrap();
        assert!(serde_json::to_value(shown).unwrap().get("x").is_none());
        assert_eq!(
            reading(&sent, reply(own(json!(1)))).unwrap_err(),
            Failure::Invalid
        );
        let mut refused = reply(own(json!(1)));
        refused["refused"] = json!("the line of web changed");
        assert!(reading(&sent, refused).is_ok());
        let mut other = reply(own(json!(2)));
        other["project"] = json!("api");
        assert_eq!(reading(&sent, other).unwrap_err(), Failure::Invalid);
    }

    #[test]
    fn a_request_being_written_learns_which_reserved_names_it_has() {
        let asked = json!({"project":"web","task":"Leave scripts/ci.sh as it is."});
        let sent: Request = serde_json::from_value(asked.clone()).unwrap();
        assert!(sent.valid());
        assert_eq!(serde_json::to_value(&sent).unwrap(), asked);
        let named = |reply: Value| {
            let shown = reading(&sent, reply).unwrap();
            serde_json::to_value(shown).unwrap()["named"].clone()
        };
        let mut said = reply(own(json!(null)));
        assert_eq!(named(said.clone()), json!([]));
        said["named"] = json!(["scripts"]);
        assert_eq!(named(said), json!(["scripts"]));
    }

    #[test]
    fn a_full_line_keeps_its_blocked_proposals_and_rule_history() {
        let request: Request = serde_json::from_value(json!({"project":"web"})).unwrap();
        let mut line = reply(own(json!(2)));
        line["health"] = json!({"sample":9,"limit":100,
            "capacity":{"guidance":{"used":8,"max":8}},
            "blocked":[{"id":"stall","kind":"stall","orders":["one","two"],"of":8,"hidden":"x",
                "add":{"threatAlways":false,"wakes":3,"private":"x"}}],
            "rules":[{"field":"guidance","label":"Keep this","exposures":3,"eligible":2,"recurrences":2,"suggestion":"promote","lastHit":20}]
        });
        let health = &serde_json::to_value(reading(&request, line).unwrap()).unwrap()["health"];
        assert_eq!(health["rules"][0]["lastHit"], 20);
        assert_eq!(health["blocked"][0]["of"], 8);
        assert_eq!(health["blocked"][0]["add"]["wakes"], 3);
        assert!(health["blocked"][0]["add"].get("private").is_none());
        assert!(health["blocked"][0].get("hidden").is_none());
    }

    #[test]
    fn learn_is_a_typed_owner_decision_and_only_launch_returns_a_new_id() {
        let act = |change: Value| {
            serde_json::from_value::<Act>(
                json!({"act":"learn","id":"i1-1","revision":4,"change":change}),
            )
            .ok()
            .filter(Act::valid)
        };
        for wrong in [
            json!({"kind":"report","report":{}}),
            json!({"kind":"launch","request":" "}),
            json!({"kind":"activate","pr":25}),
            json!({"kind":"dismiss","reason":"unknown"}),
            json!({"kind":"outcome","outcome":"escaped","cause":"plan","pr":0}),
            json!({"kind":"outcome","outcome":"clear","cause":"alien"}),
            json!({"kind":"verdict","verdict":"helped","finding":"ok","orders":[]}),
            json!({"kind":"verdict","verdict":"helped","finding":"ok","orders":["o1","o1"]}),
        ] {
            assert!(act(wrong.clone()).is_none(), "{wrong}");
        }
        let reply = |id: &str| json!({"version":1,"order":id,"refused":null});
        for change in [
            json!({"kind":"dismiss","reason":"later"}),
            json!({"kind":"activate"}),
            json!({"kind":"verdict","verdict":"harmed","finding":"lost coverage","orders":["o3"]}),
            json!({"kind":"outcome","outcome":"reverted","cause":"changed-request","pr":2}),
        ] {
            let one = act(change.clone()).unwrap();
            assert_eq!(serde_json::to_value(&one).unwrap()["change"], change);
            assert!(done(&one, reply("i1-1")).is_ok());
            assert!(done(&one, reply("o3")).is_err());
        }
        let launch =
            act(json!({"kind":"launch","request":"Carry this proof","includeReport":true}))
                .unwrap();
        assert!(done(&launch, reply("o2")).is_ok());
        assert!(done(&launch, reply("../x")).is_err());
    }

    #[test]
    fn an_act_names_its_order_and_a_reply_is_about_it() {
        let act = |value: Value| serde_json::from_value::<Act>(value).ok().filter(Act::valid);
        for refused in [
            json!({"act":"merge","id":"o1"}),
            json!({"act":"retry"}),
            json!({"act":"retry","id":"o1","x":1}),
            json!({"act":"abandon","id":"o1","reason":" "}),
            json!({"act":"suspend","id":"o1"}),
            json!({"act":"suspend","id":"o1","reason":" "}),
            json!({"act":"resume","id":"o1","reason":"now"}),
            json!({"act":"start","project":"web","slug":"a/b","task":"x"}),
            json!({"act":"start","project":"web","slug":"a","task":"x","repo":"team/web"}),
            json!({"act":"study","id":"i1-1"}),
            json!({"act":"improve","id":"../i"}),
        ] {
            assert!(act(refused.clone()).is_none(), "{refused}");
        }
        let start =
            json!({"act":"start","project":"web","slug":"a","task":"x","repo":"/work/my web"});
        let sent = serde_json::to_value(act(start.clone()).unwrap()).unwrap();
        assert_eq!(sent, start);
        let mut expects = start;
        expects["expected"] = json!("--it opens");
        expects["mustNotChange"] = json!("the menu");
        let sent = serde_json::to_value(act(expects.clone()).unwrap()).unwrap();
        assert_eq!(sent, expects);
        let retry = act(json!({"act":"retry","id":"o1"})).unwrap();
        let answer =
            |order: Value, refused: Value| json!({"version":1,"order":order,"refused":refused});
        assert!(done(&retry, answer(json!("o1"), Value::Null)).is_ok());
        assert!(done(&retry, answer(Value::Null, json!("it is closed"))).is_ok());
        for bad in [
            answer(json!("o2"), Value::Null),
            answer(Value::Null, Value::Null),
        ] {
            assert_eq!(done(&retry, bad).unwrap_err(), Failure::Invalid);
        }
        let suspend = json!({"act":"suspend","id":"o1","reason":"later"});
        for sent in [suspend, json!({"act":"resume","id":"o1"})] {
            let asked = act(sent.clone()).unwrap();
            assert_eq!(serde_json::to_value(&asked).unwrap(), sent);
            assert!(done(&asked, answer(json!("o1"), Value::Null)).is_ok());
            assert!(done(&asked, answer(json!("o2"), Value::Null)).is_err());
        }
        let study = act(json!({"act":"study"})).unwrap();
        assert_eq!(
            serde_json::to_value(&study).unwrap(),
            json!({"act":"study"})
        );
        assert!(done(&study, answer(json!("study-1"), Value::Null)).is_ok());
        let improve = act(json!({"act":"improve","id":"i1-1"})).unwrap();
        assert!(done(&improve, answer(json!("web-3"), Value::Null)).is_ok());
        let dismiss = act(json!({"act":"dismiss","id":"i1-1"})).unwrap();
        assert!(done(&dismiss, answer(json!("i1-2"), Value::Null)).is_err());
    }
}
