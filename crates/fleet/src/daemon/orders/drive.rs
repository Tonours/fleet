//! What keeps an order moving: its agent, once at rest, is woken with what is
//! left for it to give. No model decides it, and it ends by itself.

use super::Orders;
use super::judge::{Judgement, PLAN, Standing};
use super::look::{CheckState, Pull};
use crate::daemon::socket::CallResult;
use crate::storage::db::OrderFact;
use serde_json::{Value, json};
use std::rc::Rc;

/// Wakes that brought nothing before the owner is told.
const WAKES: usize = 3;
/// How long the agent rests before the first of them. The next ones wait longer.
const REST_MS: i64 = 180_000;
/// How long before a wake that finds work in the background of its pane, such as
/// a server nobody stops.
const LONGEST_MS: i64 = 9 * REST_MS;
const WAKE: &str = "wake";
const STALLED: &str = "stalled";

/// The facts from the last one back, without the reads of the PR: they say what
/// GitHub did, not what the agent gave.
fn given(facts: &[OrderFact]) -> impl Iterator<Item = &OrderFact> {
    facts.iter().rev().filter(|fact| fact.kind != "pull")
}

fn change(pull: Option<&Pull>) -> Value {
    json!(pull.map(|pull| &pull.change))
}

/// Why the order waits for its owner, when its agent brought nothing new.
pub fn stalled(facts: &[OrderFact], pull: Option<&Pull>) -> Option<String> {
    let last = given(facts).next()?;
    (last.kind == STALLED && last.body["change"] == change(pull)).then(|| {
        format!(
            "its agent was woken {WAKES} times and brought nothing new: look at its thread, then `fleet order retry <id>`"
        )
    })
}

/// What the agent has to give now, none while anything else runs or is unknown.
fn owed(judgement: &Judgement, pull: Option<&Pull>) -> Vec<(String, String)> {
    let unsettled = |pull: &Pull| {
        let mut states = pull.checks.iter().map(|check| check.state);
        states.any(|state| matches!(state, CheckState::Running | CheckState::Unread))
    };
    let missing: Vec<_> = judgement
        .evidence
        .iter()
        .filter(|piece| !piece.state.is_given())
        .collect();
    let others = missing.iter().any(|piece| piece.state != Standing::Missing);
    if judgement.hold.is_some() || others || pull.is_some_and(unsettled) {
        return Vec::new();
    }
    if pull.is_none() && missing.iter().all(|piece| piece.name != PLAN) {
        let build = "build the plan, then open its draft PR and hand it over";
        return vec![("the change".into(), build.into())];
    }
    missing
        .into_iter()
        .take(if pull.is_some() { usize::MAX } else { 1 })
        .map(|piece| {
            let why = piece.why.clone().unwrap_or_else(|| "missing".into());
            (piece.name.clone(), why)
        })
        .collect()
}

impl Orders {
    /// Wakes the agent of an order that rests while the next piece is its own.
    pub(super) async fn drive(self: &Rc<Self>, id: &str) -> CallResult<()> {
        let Some(order) = self.storage.order(id)? else {
            return Ok(());
        };
        let Some(rested) = self.threads.rests(&order.thread)? else {
            return Ok(());
        };
        if order.closed_at.is_some() {
            return Ok(());
        }
        let (judgement, pull) = self.judged(&order)?;
        let owed = owed(&judgement, pull.as_ref());
        if owed.is_empty() {
            return Ok(());
        }
        let names: Vec<&str> = owed.iter().map(|(name, _)| name.as_str()).collect();
        let body = json!({ "lacks": names, "change": change(pull.as_ref()) });
        let facts = self.storage.order_facts(id)?;
        let same = |fact: &&OrderFact| {
            let same = |key: &str| fact.body[key] == body[key];
            fact.kind == WAKE && same("lacks") && same("change")
        };
        let woken = given(&facts).take_while(same).count();
        let patience = REST_MS * [1, 3, 9][woken.min(2)];
        if rested < patience
            || (rested < LONGEST_MS && self.threads.works_aside(&order.thread).await?)
        {
            return Ok(());
        }
        // The look at the pane left time for the owner, or for a step.
        let Some(thread) = self.storage.thread(&order.thread)? else {
            return Ok(());
        };
        let moved = self.storage.order(id)?.as_ref() != Some(&order);
        if moved || (self.stopping)() || self.storage.paused()? {
            return Ok(());
        }
        if woken >= WAKES {
            self.note(id, STALLED, &body)?;
            return Ok(());
        }
        let mut event = String::from(
            "your order is not finished, and what it lacks is yours to give. `fleet order status` shows it in full; if you cannot give it, ask the owner with `fleet question`.",
        );
        for (name, why) in &owed {
            event.push_str(&format!("\n  - {name}: {why}"));
        }
        // The same record wakes once, even if Fleet stops before the fact is written.
        self.threads
            .record_run_wake(&thread, &format!("order:{id}:{}", facts.len()), event);
        self.note(id, WAKE, &body)?;
        Ok(())
    }
}
