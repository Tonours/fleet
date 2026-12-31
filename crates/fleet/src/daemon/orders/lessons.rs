//! What the last orders of a project say of its line. Fleet counts what came
//! back and names one thing to add for it. Its owner adds it, or not (ADR 0057).

use super::look::{CI, CheckState, Pull, UNREAD_MARKS};
use super::workflow::{Step, Workflow, added};
use super::{Orders, WAKES};
use crate::daemon::socket::CallResult;
use crate::storage::db::{Order, OrderFact};
use crate::time::parse_ms;
use regex::Regex;
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::rc::Rc;
use std::sync::LazyLock;

/// Orders that say something of the line of now, and the ones read to find them.
const LAST: usize = 10;
const READ: usize = 40;
/// Proposals and effects a reply holds at most, each.
const MAX_SHOWN: usize = 20;

/// What went wrong in the closed orders of a project that count, by order.
pub type Known = HashMap<String, Rc<Evidence>>;

pub struct Evidence {
    hits: BTreeSet<Trouble>,
    measured: BTreeSet<Trouble>,
}

/// The file a finding is about: the one its `file:` line names, else the first
/// path in it. A name goes on to its end, so that `a.ts.backup` is not `a.ts`.
static PATHS: LazyLock<[Regex; 2]> = LazyLock::new(|| {
    let name = r"[A-Za-z0-9_.-]{1,60}\.[A-Za-z0-9]{1,10}";
    let end = r"(?:[^\p{L}\p{N}_./-]|\.(?:\s|$)|$)";
    let folder = "(?:[A-Za-z0-9_.-]{1,60}/)";
    [
        format!(r"(?mi)^[\s*-]{{0,6}}file[\s:*`]{{1,6}}({folder}{{0,12}}{name}){end}"),
        format!(r"(?:^|[\s`(:])({folder}{{1,12}}{name}){end}"),
    ]
    // The patterns are constants, valid by construction.
    .map(|pattern| Regex::new(&pattern).expect("valid pattern"))
});

fn file_of(text: &str) -> Option<&str> {
    let found = PATHS.iter().find_map(|pattern| pattern.captures(text));
    let path = found?.get(1)?.as_str();
    (!path.split('/').any(|part| part == "..")).then_some(path)
}

/// Something that went wrong in an order, and can come back in the next one.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Trouble {
    /// A required check failed on a version that was handed over.
    Check(String),
    /// The change removed a test, or kept one from running.
    Tests,
    /// The Threat review found something high.
    Threat,
    /// The agent was woken until the owner had to look.
    Stall,
    /// Reviews found a fault in this file. The last kind: it alone can be many.
    File(String),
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
                    name: "weakened-tests".into(),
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
fn troubles(facts: &[OrderFact]) -> Evidence {
    let mut measured = BTreeSet::new();
    let of = |kind: &'static str| facts.iter().filter(move |fact| fact.kind == kind);
    let handed: HashSet<&str> = of("submit")
        .filter_map(|fact| fact.body["head"].as_str())
        .collect();
    let mut found = BTreeSet::new();
    let pulls = of("pull")
        .filter_map(|fact| serde_json::from_value::<Pull>(fact.body["pull"].clone()).ok());
    for pull in pulls.filter(|pull| handed.contains(pull.head.as_str())) {
        // The owner chose the name of a check their base requires, and of no other.
        let ruled = pull.unruled.is_none();
        if ruled {
            for check in &pull.checks {
                if matches!(check.state, CheckState::Passed | CheckState::Failed) {
                    measured.insert(Trouble::Check(check.name.clone()));
                }
            }
        }
        if pull.weakened.iter().all(|test| test != UNREAD_MARKS) {
            measured.insert(Trouble::Tests);
        }
        let failed = pull.checks.into_iter().filter(|_| ruled);
        // A name that could end the quotes around it stays out of a proposal.
        let failed = failed.filter(|check| {
            let plain = |c: char| c != '`' && !c.is_control();
            check.state == CheckState::Failed && check.name.chars().all(plain)
        });
        found.extend(failed.map(|check| Trouble::Check(check.name)));
        let test = |what: &String| what != UNREAD_MARKS && !what.ends_with(CI);
        if pull.weakened.iter().any(test) {
            found.insert(Trouble::Tests);
        }
    }
    if of("wake").next().is_some() {
        measured.insert(Trouble::Stall);
    }
    if of("stalled").next().is_some() {
        found.insert(Trouble::Stall);
    }
    for end in of("review_end").filter(|end| end.body["status"] == "complete") {
        if end.body["axis"] == "threat" {
            measured.insert(Trouble::Threat);
        }
        for one in end.body["findings"].as_array().into_iter().flatten() {
            if one["severity"] == "high" && end.body["axis"] == "threat" {
                found.insert(Trouble::Threat);
            }
            let text = one["text"].as_str().unwrap_or_default();
            if one["severity"] != "low"
                && let Some(path) = file_of(text)
            {
                found.insert(Trouble::File(path.to_string()));
            }
        }
    }
    measured.extend(found.iter().cloned());
    Evidence {
        hits: found,
        measured,
    }
}

/// A closed order: the line it followed, and what went wrong in it.
struct Told {
    order: Order,
    line: Workflow,
    troubles: Rc<Evidence>,
}

/// In how many of these orders a trouble came.
fn count(told: &[&Told], trouble: &Trouble) -> Value {
    let seen = told
        .iter()
        .filter(|one| one.troubles.hits.contains(trouble));
    json!({ "seen": seen.count(), "of": told.len() })
}

impl Orders {
    fn told(&self, project: &str) -> CallResult<Vec<Told>> {
        let closed = self.storage.closed_orders_of(project, READ)?;
        let mut all = Vec::new();
        // Nothing is added to the record of a closed order.
        let known = self.troubles.borrow().get(project).cloned();
        let (known, mut kept) = (known.unwrap_or_default(), Known::new());
        for order in closed {
            let troubles = match known.get(&order.id) {
                Some(known) => Rc::clone(known),
                None => Rc::new(troubles(&self.storage.order_facts(&order.id)?)),
            };
            kept.insert(order.id.clone(), Rc::clone(&troubles));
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
        self.troubles.borrow_mut().insert(project.into(), kept);
        Ok(all)
    }

    /// What came back in the last orders and `line` has no answer to, then what
    /// came of the answers it has.
    pub(super) fn lessons(
        &self,
        project: &str,
        line: &Workflow,
    ) -> CallResult<(Value, Value, Value)> {
        let told = self.told(project)?;
        // An order follows the line of the day it started, whenever it closed.
        let mut started: Vec<&Told> = told.iter().collect();
        started.sort_by(|a, b| b.order.created_at.cmp(&a.order.created_at));
        let all: BTreeSet<&Trouble> = told
            .iter()
            .flat_map(|one| one.troubles.hits.iter())
            .collect();
        let (mut lessons, mut effects, mut blocked) = (Vec::new(), Vec::new(), Vec::new());
        for trouble in all {
            let answer = trouble.answer();
            let id = trouble.id();
            let about = json!({ "id": id, "kind": trouble.kind(), "value": trouble.value() });
            if answer.held_by(line) {
                // An answer can have been there, left, and come back: only this time counts.
                let side = |from: usize, held: bool| {
                    let rest = started[from..].iter();
                    rest.take_while(|one| answer.held_by(&one.line) == held)
                        .count()
                };
                let after = side(0, true);
                let before = side(after, false);
                let mut shown = about;
                shown["before"] = count(&started[after..after + before.min(LAST)], trouble);
                shown["after"] = count(&started[..after.min(LAST)], trouble);
                if shown["before"]["seen"] != 0 || shown["after"]["seen"] != 0 {
                    effects.push(shown);
                }
                continue;
            }
            let last: Vec<&Told> = told.iter().take(LAST).collect();
            let seen = last
                .iter()
                .filter(|one| one.troubles.hits.contains(trouble));
            let orders: Vec<&str> = seen.map(|one| one.order.slug.as_str()).collect();
            let same = |other: &String| other.to_lowercase() == id.to_lowercase();
            if orders.len() < trouble.often() || line.dismissed.iter().any(same) {
                continue;
            }
            let mut shown = about;
            shown["orders"] = json!(orders);
            shown["of"] = json!(last.len());
            shown["add"] = answer.shown();
            if !answer.fits(line) {
                blocked.push(shown);
                continue;
            }
            lessons.push(shown);
        }
        lessons.truncate(MAX_SHOWN);
        effects.truncate(MAX_SHOWN);
        blocked.truncate(MAX_SHOWN);
        Ok((
            json!(lessons),
            json!(effects),
            rule_health(line, &started, &blocked),
        ))
    }
}

/// The dates below describe closed orders that carried an addition. They do
/// not establish when someone first wrote it or whether an agent followed it.
fn rule_health(line: &Workflow, started: &[&Told], blocked: &[Value]) -> Value {
    let capacity = line.capacity();
    let mut rules = Vec::new();
    let all: BTreeSet<_> = started
        .iter()
        .flat_map(|one| one.troubles.measured.iter())
        .collect();
    let mut show = |field: &str,
                    label: &str,
                    held: &dyn Fn(&Workflow) -> bool,
                    matched: Option<&Trouble>| {
        let runs: Vec<_> = started
            .iter()
            .copied()
            .take_while(|one| held(&one.line))
            .collect();
        let mut eligible = 0;
        let mut recurrences = 0;
        let mut last_hit = None;
        if let Some(trouble) = matched {
            for run in runs.iter().take(LAST) {
                // A finding names a file. An empty review cannot tell us
                // which files it covered, so there is no denominator.
                if !matches!(trouble, Trouble::File(_)) && run.troubles.measured.contains(trouble) {
                    eligible += 1;
                }
                if run.troubles.hits.contains(trouble) {
                    recurrences += 1;
                    if last_hit.is_none() {
                        last_hit = parse_ms(&run.order.created_at);
                    }
                }
            }
        }
        let full = capacity[field]["used"].is_number()
            && capacity[field]["used"] == capacity[field]["max"];
        let suggestion = if recurrences >= 2 {
            Some("promote")
        } else if eligible == LAST && recurrences == 0 && field == "guidance" {
            Some("retire")
        } else if full {
            Some("consolidate")
        } else {
            None
        };
        rules.push(json!({"field":field,"label":label,"exposures":runs.len(),
            "since":runs.last().and_then(|r|parse_ms(&r.order.created_at)),
            "lastUsed":runs.first().and_then(|r|parse_ms(&r.order.created_at)),
            "eligible":eligible,"recurrences":recurrences,"lastHit":last_hit,"suggestion":suggestion}));
    };
    for text in &line.guidance {
        let problem = all
            .iter()
            .copied()
            .find(|t| t.answer().guidance.as_ref() == Some(text));
        show("guidance", text, &|l| l.guidance.contains(text), problem);
    }
    for step in &line.steps {
        let problem = all
            .iter()
            .copied()
            .find(|t| t.answer().step.is_some_and(|one| one.name == step.name));
        show(
            "steps",
            &step.name,
            &|l| l.steps.iter().any(|one| one.name == step.name),
            problem,
        );
    }
    if line.threat_always {
        show(
            "threatAlways",
            "threat",
            &|l| l.threat_always,
            Some(&Trouble::Threat),
        );
    }
    if let Some(wakes) = line.wakes {
        show(
            "wakes",
            &wakes.to_string(),
            &|l| l.wakes == Some(wakes),
            Some(&Trouble::Stall),
        );
    }
    for path in &line.keep {
        show("keep", path, &|l| l.keep.contains(path), None);
    }
    for family in &line.reviewers {
        show("reviewers", family, &|l| l.reviewers.contains(family), None);
    }
    json!({"capacity":capacity,"rules":rules,"blocked":blocked,"sample":started.len(),"limit":READ})
}

#[cfg(test)]
mod tests {
    use super::file_of;

    #[test]
    fn a_finding_names_one_file_whole() {
        for (text, file) in [
            (
                "severity: high\nfile: Cargo.toml\nline: 3",
                Some("Cargo.toml"),
            ),
            ("- **file:** `src/a.ts`", Some("src/a.ts")),
            ("in src/a.ts:12, the total", Some("src/a.ts")),
            ("see src/a.ts.", Some("src/a.ts")),
            ("file: src/settings.ts.backup-of-old", None),
            (
                "src/settings.ts.backup is read",
                Some("src/settings.ts.backup"),
            ),
            ("in src/a.ts\u{e9}", None),
            ("file: ../../secrets.txt", None),
            ("the file is e.g. fine", None),
            ("/etc/passwd.txt", None),
        ] {
            assert_eq!(file_of(text), file, "{text}");
        }
    }
}
