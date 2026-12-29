//! What the last orders of a project say of its line. Fleet counts what came
//! back and names one thing to add for it. Its owner adds it, or not (ADR 0057).

use super::look::{CheckState, Pull};
use super::workflow::{Step, Workflow, added};
use super::{Orders, WAKES};
use crate::daemon::socket::CallResult;
use crate::storage::db::{Order, OrderFact};
use regex::Regex;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::rc::Rc;
use std::sync::LazyLock;

/// Orders that say something of the line of now, and the ones read to find them.
const LAST: usize = 10;
const READ: usize = 40;

/// The first path of a finding: the file it is about.
static PATH: LazyLock<Regex> = LazyLock::new(|| {
    // The pattern is a constant, valid by construction.
    Regex::new(r"(?:^|[\s`(:])((?:[A-Za-z0-9_.-]{1,60}/){1,12}[A-Za-z0-9_.-]{1,60}\.[a-z]{1,5})\b")
        .expect("valid pattern")
});

/// Something that went wrong in an order, and can come back in the next one.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Trouble {
    /// A required check failed on a version that was handed over.
    Check(String),
    /// Reviews found a fault in this file.
    File(String),
    /// The change removed a test, or kept one from running.
    Tests,
    /// The Threat review found something high.
    Threat,
    /// The agent was woken until the owner had to look.
    Stall,
}

/// What a line takes to answer a trouble: one of these alone.
#[derive(Debug, Default, PartialEq, Eq)]
struct Answer {
    threat: bool,
    wakes: Option<usize>,
    step: Option<Step>,
    guidance: Option<String>,
}

impl Trouble {
    fn kind(&self) -> &'static str {
        match self {
            Self::Check(_) => "check",
            Self::File(_) => "file",
            Self::Tests => "tests",
            Self::Threat => "threat",
            Self::Stall => "stall",
        }
    }

    fn value(&self) -> Option<&str> {
        match self {
            Self::Check(value) | Self::File(value) => Some(value),
            _ => None,
        }
    }

    fn id(&self) -> String {
        match self.value() {
            Some(value) => format!("{}:{value}", self.kind()),
            None => self.kind().into(),
        }
    }

    /// In how many orders it has to come back: a file is named by many reviews
    /// of an order that works on it.
    fn often(&self) -> usize {
        match self {
            Self::File(_) => 3,
            _ => 2,
        }
    }

    fn answer(&self) -> Answer {
        match self {
            Self::Check(name) => Answer {
                guidance: Some(format!(
                    "Before you hand a version over, run what the check `{name}` runs: it has failed on versions that were handed over."
                )),
                ..Answer::default()
            },
            Self::File(path) => Answer {
                guidance: Some(format!(
                    "Reviews keep finding faults in `{path}`: read it whole, with its tests, before you change it."
                )),
                ..Answer::default()
            },
            Self::Tests => Answer {
                step: Some(Step {
                    name: "tests".into(),
                    ask: "name each test this change removes, skips or loosens, and why it has to"
                        .into(),
                }),
                ..Answer::default()
            },
            Self::Threat => Answer {
                threat: true,
                ..Answer::default()
            },
            Self::Stall => Answer {
                wakes: Some(WAKES - 1),
                ..Answer::default()
            },
        }
    }
}

impl Answer {
    /// Whether a line already has it.
    fn held_by(&self, line: &Workflow) -> bool {
        (!self.threat || line.threat_always)
            && self
                .wakes
                .is_none_or(|wakes| line.wakes.unwrap_or(WAKES) <= wakes)
            && self
                .step
                .as_ref()
                .is_none_or(|step| line.steps.iter().any(|one| one.name == step.name))
            && self
                .guidance
                .as_ref()
                .is_none_or(|text| line.guidance.contains(text))
    }

    /// Whether a line has the room for it.
    fn fits(&self, line: &Workflow) -> bool {
        let mut line = line.clone();
        line.steps.extend(self.step.clone());
        line.guidance.extend(self.guidance.clone());
        line.check().is_ok()
    }

    fn shown(&self) -> Value {
        json!({
            "threatAlways": self.threat,
            "wakes": self.wakes,
            "step": self.step,
            "guidance": self.guidance,
        })
    }
}

/// What went wrong in one order, each thing once however often it did.
fn troubles(facts: &[OrderFact]) -> BTreeSet<Trouble> {
    let of = |kind: &'static str| facts.iter().filter(move |fact| fact.kind == kind);
    let handed: Vec<&str> = of("submit")
        .filter_map(|fact| fact.body["head"].as_str())
        .collect();
    let mut found = BTreeSet::new();
    let pulls = of("pull")
        .filter_map(|fact| serde_json::from_value::<Pull>(fact.body["pull"].clone()).ok());
    for pull in pulls.filter(|pull| handed.contains(&pull.head.as_str())) {
        let failed = pull.checks.into_iter();
        let failed = failed.filter(|check| check.state == CheckState::Failed);
        found.extend(failed.map(|check| Trouble::Check(check.name)));
        if !pull.weakened.is_empty() {
            found.insert(Trouble::Tests);
        }
    }
    if of("stalled").next().is_some() {
        found.insert(Trouble::Stall);
    }
    for end in of("review_end").filter(|end| end.body["status"] == "complete") {
        for one in end.body["findings"].as_array().into_iter().flatten() {
            if one["severity"] == "high" && end.body["axis"] == "threat" {
                found.insert(Trouble::Threat);
            }
            let text = one["text"].as_str().unwrap_or_default();
            if one["severity"] != "low"
                && let Some(path) = PATH.captures(text)
            {
                found.insert(Trouble::File(path[1].to_string()));
            }
        }
    }
    found
}

/// A closed order: the line it followed, and what went wrong in it.
struct Told {
    order: Order,
    line: Workflow,
    troubles: Rc<BTreeSet<Trouble>>,
}

/// In how many of these orders a trouble came.
fn count(told: &[&Told], trouble: &Trouble) -> Value {
    let seen = told.iter().filter(|one| one.troubles.contains(trouble));
    json!({ "seen": seen.count(), "of": told.len() })
}

impl Orders {
    fn told(&self, project: &str) -> CallResult<Vec<Told>> {
        let closed = self.storage.closed_orders_of(project, READ)?;
        let mut all = Vec::new();
        for order in closed {
            // Nothing is added to the record of a closed order.
            let known = self.troubles.borrow().get(&order.id).cloned();
            let troubles = match known {
                Some(known) => known,
                None => {
                    let read = Rc::new(troubles(&self.storage.order_facts(&order.id)?));
                    let mut kept = self.troubles.borrow_mut();
                    kept.insert(order.id.clone(), Rc::clone(&read));
                    read
                }
            };
            // An order whose recipe is unreadable followed no line known here.
            let line = serde_json::from_str(&order.recipe).ok();
            let line = line.and_then(|mut recipe: Value| added(&mut recipe).ok());
            if let Some(line) = line {
                all.push(Told {
                    order,
                    line,
                    troubles,
                });
            }
        }
        Ok(all)
    }

    /// What came back in the last orders and `line` has no answer to, then what
    /// came of the answers it has.
    pub(super) fn lessons(&self, project: &str, line: &Workflow) -> CallResult<(Value, Value)> {
        let told = self.told(project)?;
        let all: BTreeSet<&Trouble> = told.iter().flat_map(|one| one.troubles.iter()).collect();
        let (mut lessons, mut effects) = (Vec::new(), Vec::new());
        for trouble in all {
            let answer = trouble.answer();
            let id = trouble.id();
            let about = json!({ "id": id, "kind": trouble.kind(), "value": trouble.value() });
            if answer.held_by(line) {
                let side = |held: bool| -> Vec<&Told> {
                    let same = told.iter().filter(|one| answer.held_by(&one.line) == held);
                    same.take(LAST).collect()
                };
                let mut shown = about;
                shown["before"] = count(&side(false), trouble);
                shown["after"] = count(&side(true), trouble);
                if shown["before"]["seen"] != 0 {
                    effects.push(shown);
                }
                continue;
            }
            let last: Vec<&Told> = told.iter().take(LAST).collect();
            let seen = last.iter().filter(|one| one.troubles.contains(trouble));
            let orders: Vec<&str> = seen.map(|one| one.order.slug.as_str()).collect();
            if orders.len() < trouble.often() || line.dismissed.contains(&id) || !answer.fits(line)
            {
                continue;
            }
            let mut shown = about;
            shown["orders"] = json!(orders);
            shown["of"] = json!(last.len());
            shown["add"] = answer.shown();
            lessons.push(shown);
        }
        Ok((json!(lessons), json!(effects)))
    }
}
