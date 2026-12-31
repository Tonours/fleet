//! A failure is counted once per order. A zero needs evidence too.

use super::learning::Metric;
use super::look::{CI, CheckState, Pull, UNREAD_MARKS};
use super::{Orders, expected, last, review};
use crate::daemon::socket::CallResult;
use crate::storage::db::{Order, OrderFact};
use crate::time::parse_ms;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

const RECENT: usize = 40;
const METRICS: [Metric; 12] = [
    Metric::Check,
    Metric::Tests,
    Metric::Review,
    Metric::Threat,
    Metric::Expectation,
    Metric::Stall,
    Metric::Attention,
    Metric::Plan,
    Metric::Rework,
    Metric::Cost,
    Metric::Context,
    Metric::Tool,
];

/// Several proposals, the pilot and the recent totals can share an order.
/// Keep one reading per reply so the next request sees owner corrections.
#[derive(Default)]
pub(super) struct Readings {
    scanned: BTreeMap<String, Reading>,
    measured: BTreeMap<String, Rc<Reading>>,
}

impl Readings {
    /// Keep just the counts when a page or a study already has the record.
    /// Look up the owner's assessment and the trace coverage on first use.
    pub(super) fn scan(&mut self, order: &Order, facts: &[OrderFact]) {
        self.scanned
            .insert(order.id.clone(), Reading::from_facts(order, facts));
    }

    pub(super) fn get(&mut self, orders: &Orders, order: &Order) -> CallResult<Rc<Reading>> {
        if let Some(value) = self.measured.get(&order.id) {
            return Ok(Rc::clone(value));
        }
        let value = Rc::new(match self.scanned.remove(&order.id) {
            Some(read) => orders.finish_reading(order, read)?,
            None => orders.reading(order)?,
        });
        self.measured.insert(order.id.clone(), Rc::clone(&value));
        Ok(value)
    }
}

#[derive(Default)]
pub(super) struct Reading {
    pub id: String,
    project: String,
    provenance: Value,
    pub measures: BTreeMap<Metric, u64>,
    elapsed: Option<i64>,
    plan: bool,
    questions: Option<u64>,
    contested: usize,
    reviews: usize,
    versions: usize,
    retries: usize,
    unruled: bool,
    partial_cost: bool,
    outcome: String,
    cause: String,
    restarted: bool,
}

impl Reading {
    fn signal(&mut self, metric: Metric, applicable: bool, failed: bool) {
        if applicable {
            self.measures.insert(metric, u64::from(failed));
        }
    }

    fn handovers(&mut self, facts: &[OrderFact]) {
        let submitted: BTreeSet<_> = facts
            .iter()
            .filter(|f| f.kind == "submit")
            .filter_map(|f| f.body["head"].as_str())
            .collect();
        let mut checked = BTreeSet::new();
        let mut read = BTreeSet::new();
        let mut failed = false;
        let mut weakened = false;
        for fact in facts.iter().filter(|f| f.kind == "pull") {
            let Ok(pull) = serde_json::from_value::<Pull>(fact.body["pull"].clone()) else {
                continue;
            };
            if !submitted.contains(pull.head.as_str()) {
                continue;
            }
            if pull.unruled.is_some() {
                self.unruled = true;
            } else {
                failed |= pull.checks.iter().any(|c| c.state == CheckState::Failed);
                if !pull.checks.is_empty()
                    && pull.checks.iter().all(|c| c.state == CheckState::Passed)
                {
                    checked.insert(pull.head.clone());
                }
            }
            if pull.weakened.iter().all(|m| m != UNREAD_MARKS) {
                read.insert(pull.head);
                weakened |= pull.weakened.iter().any(|m| !m.ends_with(CI));
            }
        }
        let complete = |seen: usize| !submitted.is_empty() && seen == submitted.len();
        self.signal(Metric::Check, failed || complete(checked.len()), failed);
        self.signal(Metric::Tests, weakened || complete(read.len()), weakened);
    }

    fn reviewed(&mut self, facts: &[OrderFact]) {
        let expectations = expected::kept(facts);
        let mut checked = false;
        let mut contradicted = false;
        for fact in facts
            .iter()
            .filter(|f| f.kind == "review_end" && f.body["status"] == "complete")
        {
            let end = &fact.body;
            let metric = match end["axis"].as_str() {
                Some("threat") => Metric::Threat,
                Some("logic") => Metric::Review,
                _ => continue,
            };
            self.reviews += 1;
            let high = review::blocking(end) > 0;
            if high || end["findings"].is_array() {
                self.measures
                    .entry(metric)
                    .and_modify(|v| *v |= u64::from(high))
                    .or_insert(u64::from(high));
            }
            if metric == Metric::Review && !expectations.is_empty() {
                let state = |key: &String| &end["expectations"][key]["state"];
                contradicted |= expectations.keys().any(|key| state(key) == "contradicted");
                checked |= expectations.keys().all(|key| state(key) == "shown");
            }
        }
        self.signal(Metric::Expectation, checked || contradicted, contradicted);
    }

    fn trace(&mut self, coverage: &Value) {
        let complete = coverage["countersComplete"]
            .as_bool()
            .unwrap_or(coverage["complete"] == true);
        if complete && coverage["traces"].as_u64().unwrap_or_default() > 0 {
            if let Some(reads) = coverage["repeatedReads"].as_u64() {
                self.signal(Metric::Context, true, reads > 0);
            }
            let repeated = coverage["repeatedCalls"].as_u64();
            let failed = coverage["failedCalls"].as_u64();
            let hit = repeated.is_some_and(|n| n > 0) || failed.is_some_and(|n| n > 0);
            self.signal(
                Metric::Tool,
                hit || (repeated.is_some() && failed.is_some()),
                hit,
            );
        }
    }

    fn from_facts(order: &Order, facts: &[OrderFact]) -> Self {
        let count = |kind: &str| facts.iter().filter(|f| f.kind == kind).count();
        let source = facts
            .iter()
            .filter(|f| f.kind == "phase")
            .find_map(|f| f.body.get("provenance").filter(|p| p.is_object()))
            .unwrap_or(&Value::Null);
        let mut read = Reading {
            provenance: json!({
                "recipe": order.recipe_digest, "rules":source["rules"],
                "model":source["requested"]["model"], "effort":source["requested"]["effort"]
            }),
            id: order.id.clone(),
            project: order.project.clone(),
            elapsed: order
                .closed_at
                .as_deref()
                .and_then(parse_ms)
                .zip(parse_ms(&order.created_at))
                .and_then(|(end, start)| (end >= start).then_some(end - start)),
            plan: count("plan") > 0,
            versions: count("submit"),
            retries: count("retry"),
            questions: facts
                .iter()
                .rev()
                .find_map(|f| f.body["ownerQuestions"].as_u64()),
            contested: facts
                .iter()
                .filter(|f| {
                    f.kind == "retry"
                        && f.body["contested"]
                            .as_array()
                            .is_some_and(|axes| !axes.is_empty())
                })
                .count(),
            ..Reading::default()
        };
        read.handovers(facts);
        read.reviewed(facts);
        if let Some(cost) = last(facts, "cost") {
            if cost.body["whole"] == true
                && let Some(tokens) = cost.body["total"].as_u64()
            {
                read.measures.insert(Metric::Cost, tokens);
            } else {
                read.partial_cost = true;
            }
        }
        read.signal(Metric::Stall, count("wake") > 0, count("stalled") > 0);
        read.signal(
            Metric::Attention,
            read.questions.is_some(),
            read.questions.is_some_and(|n| n > 0),
        );
        read
    }
}

impl Orders {
    pub(super) fn reading(&self, order: &Order) -> CallResult<Reading> {
        let facts = self.storage.order_facts(&order.id)?;
        self.finish_reading(order, Reading::from_facts(order, &facts))
    }

    fn finish_reading(&self, order: &Order, mut read: Reading) -> CallResult<Reading> {
        let outcome = self.outcome(order)?;
        let label = |key: &str| outcome[key].as_str().unwrap_or("unknown").to_string();
        read.outcome = label("outcome");
        read.cause = label("cause");
        read.restarted = outcome["restart"].is_string();
        read.trace(&self.storage.trace_counts(&order.id)?);
        read.signal(
            Metric::Rework,
            read.outcome != "unknown",
            read.outcome != "clear",
        );
        read.signal(
            Metric::Plan,
            read.plan && (read.outcome == "clear" || read.cause != "unknown"),
            read.cause == "plan",
        );
        Ok(read)
    }

    pub(super) fn diagnostics(&self, readings: &mut Readings) -> CallResult<Value> {
        let mut orders = self.storage.closed_orders(None, RECENT + 1)?;
        let truncated = orders.len() > RECENT;
        orders.truncate(RECENT);
        let recent = orders
            .iter()
            .map(|one| readings.get(self, one))
            .collect::<CallResult<Vec<_>>>()?;
        let mut shown = summary(&recent);
        shown["truncated"] = json!(truncated);
        let pilot = self.storage.pilot_orders()?;
        let (mut planned, mut failures, mut unknown) = (0, 0, 0);
        for order in &pilot {
            let result = readings.get(self, order)?;
            if !result.plan {
                continue;
            }
            planned += 1;
            if order.closed_at.is_none() {
                continue;
            }
            if result.cause == "plan" {
                failures += 1;
            } else if result.outcome != "clear" && result.cause == "unknown" {
                unknown += 1;
            }
        }
        let decision = if failures >= 2 {
            "reopen"
        } else if failures + unknown >= 2 {
            "undecided"
        } else {
            "monitor"
        };
        shown["pilot"] = json!({
            "orders": pilot.len(), "planned": planned, "failures": failures,
            "unknown": unknown, "decision": decision,
        });
        Ok(shown)
    }
}

/// Wilson interval for a binary indicator, descriptive only. Orders from the
/// same team need not be independent, so this never decides a verdict.
fn interval(affected: usize, n: usize) -> Option<[f64; 2]> {
    if n == 0 {
        return None;
    }
    let z = 1.959963984540054;
    let n = n as f64;
    let p = affected as f64 / n;
    let d = 1.0 + z * z / n;
    let mid = (p + z * z / (2.0 * n)) / d;
    let radius = z * (p * (1.0 - p) / n + z * z / (4.0 * n * n)).sqrt() / d;
    Some([(mid - radius).max(0.0), (mid + radius).min(1.0)])
}

/// Only counts cross the owner interface. A setting from an unrecorded
/// admission stays unknown even if the current agent has the same name.
pub(super) fn provenance(rows: &[Rc<Reading>]) -> Value {
    ["rules", "recipe", "model", "effort"]
        .into_iter()
        .map(|key| {
            let known = rows
                .iter()
                .filter_map(|row| row.provenance[key].as_str().filter(|s| !s.is_empty()));
            let unknown = rows.len() - known.clone().count();
            let distinct = known.collect::<BTreeSet<_>>().len();
            (
                key.to_owned(),
                json!({"distinct":distinct, "unknown":unknown}),
            )
        })
        .collect()
}

pub(super) fn summary(rows: &[Rc<Reading>]) -> Value {
    let mut metrics = BTreeMap::new();
    let mut recurring = Vec::new();
    for metric in METRICS {
        let eligible = rows
            .iter()
            .filter(|r| r.measures.contains_key(&metric))
            .count();
        let unknown = rows.len() - eligible;
        if metric == Metric::Cost {
            metrics.insert(metric, json!({"eligible": eligible, "unknown": unknown}));
            continue;
        }
        let hits = rows.iter().filter(|r| r.measures.get(&metric) == Some(&1));
        let projects: BTreeSet<_> = hits.clone().map(|r| &r.project).collect();
        let affected = hits.count();
        if affected >= 2 {
            recurring.push(json!({"metric": metric, "affected": affected, "projects": projects}));
        }
        metrics.insert(
            metric,
            json!({
                "eligible": eligible, "unknown": unknown,
                "affected": affected, "interval": interval(affected, eligible),
            }),
        );
    }
    let costs = rows.iter().filter_map(|r| r.measures.get(&Metric::Cost));
    let whole = costs.clone().count();
    let partial = rows.iter().filter(|r| r.partial_cost).count();
    let elapsed = rows.iter().filter_map(|r| r.elapsed);
    let mut causes = BTreeMap::new();
    let mut outcomes = BTreeMap::new();
    for r in rows {
        if r.outcome != "clear" && r.outcome != "unknown" {
            *causes.entry(&r.cause).or_insert(0) += 1;
        }
        *outcomes.entry(&r.outcome).or_insert(0) += 1;
    }
    json!({
        "orders": rows.len(), "metrics": metrics, "recurring": recurring,
        "provenance": provenance(rows),
        "causes": causes, "outcomes": outcomes,
        "restarted": rows.iter().filter(|r| r.restarted).count(),
        "questions": rows.iter().filter_map(|r| r.questions).sum::<u64>(),
        "retries": rows.iter().map(|r| r.retries).sum::<usize>(),
        "contested": rows.iter().map(|r| r.contested).sum::<usize>(),
        "reviews": rows.iter().map(|r| r.reviews).sum::<usize>(),
        "submissions": rows.iter().map(|r| r.versions).sum::<usize>(),
        "unruled": rows.iter().filter(|r| r.unruled).count(),
        "elapsed": {"known": elapsed.clone().count(), "ms": elapsed.fold(0i64, i64::saturating_add)},
        "cost": {
            "whole": whole, "partial": partial, "missing": rows.len() - whole - partial,
            "tokens": costs.copied().fold(0u64, u64::saturating_add),
        },
    })
}
