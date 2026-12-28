//! What keeps an order moving: its agent, once at rest, is woken with what is
//! left for it to give. No model decides it, and it ends by itself.

use super::Orders;
use super::judge::Standing;
use crate::daemon::socket::CallResult;
use crate::storage::db::OrderFact;
use serde_json::json;
use std::rc::Rc;

/// Wakes in a row that brought nothing before the owner is told.
const WAKES: usize = 3;
/// How long the agent rests before the first of them. The next ones wait longer:
/// it can have work of its own in the background.
const REST_MS: i64 = 180_000;
const WAKE: &str = "wake";
const STALLED: &str = "stalled";

/// Why the order waits for its owner, when its agent brought nothing new.
pub fn stalled(facts: &[OrderFact]) -> Option<String> {
    facts.last().filter(|fact| fact.kind == STALLED)?;
    Some(format!(
        "its agent was woken {WAKES} times and brought nothing new: look at its thread, then `fleet order retry <id>`"
    ))
}

impl Orders {
    /// Wakes the agent of an order that rests while the next piece is its own.
    pub(super) fn drive(self: &Rc<Self>, id: &str) -> CallResult<()> {
        let Some(order) = self.storage.order(id)? else {
            return Ok(());
        };
        if order.closed_at.is_some() || (self.stopping)() {
            return Ok(());
        }
        let facts = self.storage.order_facts(id)?;
        let woken = facts.iter().rev().take_while(|fact| fact.kind == WAKE);
        let woken = woken.count();
        let patience = REST_MS * [1, 3, 9][woken.min(2)];
        let rested = self.threads.rests(&order.thread)?;
        if rested.is_none_or(|rested| rested < patience) {
            return Ok(());
        }
        let (judgement, pull) = self.judged(&order)?;
        let pending = [Standing::Waiting, Standing::Unread];
        if judgement.hold.is_some()
            || judgement
                .evidence
                .iter()
                .any(|p| pending.contains(&p.state))
        {
            return Ok(());
        }
        let missing = judgement.evidence.iter();
        let missing = missing.filter(|piece| piece.state == Standing::Missing);
        // Before the PR, each other piece only says that there is none.
        let missing: Vec<_> = missing
            .take(if pull.is_some() { usize::MAX } else { 1 })
            .collect();
        if missing.is_empty() {
            return Ok(());
        }
        let names: Vec<&str> = missing.iter().map(|piece| piece.name.as_str()).collect();
        if woken >= WAKES {
            self.note(id, STALLED, &json!({ "lacks": names }))?;
            return Ok(());
        }
        let Some(thread) = self.storage.thread(&order.thread)? else {
            return Ok(());
        };
        let mut event = String::from("your order is not finished, and what it lacks is yours:");
        for piece in &missing {
            let why = piece.why.as_deref().unwrap_or("missing");
            event.push_str(&format!("\n  - {}: {why}", piece.name));
        }
        event.push_str("\n  `fleet order status` shows it in full. Give each one, or ask the owner with `fleet question` if you cannot.");
        // The same record wakes once, even if Fleet stops before the fact is written.
        self.threads
            .record_run_wake(&thread, &format!("order:{id}:{}", facts.len()), event);
        self.note(id, WAKE, &json!({ "lacks": names }))?;
        Ok(())
    }
}
