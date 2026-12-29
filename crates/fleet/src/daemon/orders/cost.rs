//! What an order cost, in fresh tokens: the calls of its agent in each step, read
//! from the transcripts, and those of its reviewers, from their reports.

use super::{Orders, last, page::steps};
use crate::daemon::socket::{CallError, CallResult};
use crate::daemon::threads::cost::spent_in;
use crate::harness::transcripts::Budget;
use crate::storage::db::{Order, OrderFact, OrderPhase};
use crate::time::{now_ms, parse_ms};
use serde_json::{Map, Value, json};

/// How long the count of an open order holds.
const HOLDS_MS: i64 = 5 * 60 * 1000;

/// The tokens of a review that no cache gave, when its report says them.
fn reviewed(end: &OrderFact) -> Option<u64> {
    let usage = end.body["usage"].as_object()?;
    let of = |name: &str| usage.get(name).and_then(Value::as_u64).unwrap_or(0);
    // Codex counts what it read from the cache in its input, the others beside it.
    let codex = match end.body["runner"].as_str() {
        Some(runner) => runner == "codex",
        None => end.body["family"] == "openai",
    };
    let input = if codex {
        of("input_tokens").saturating_sub(of("cached_input_tokens"))
    } else {
        of("input_tokens") + of("cache_creation_tokens")
    };
    Some(input + of("output_tokens"))
}

/// The step that a window shows a phase in.
fn step(phase: OrderPhase) -> &'static str {
    match phase {
        OrderPhase::Admitted => OrderPhase::Planning.as_str(),
        phase => phase.as_str(),
    }
}

impl Orders {
    /// What is known of the cost of `order`: on record once it closed.
    pub(super) fn cost_of(&self, order: &Order, facts: &[OrderFact]) -> Value {
        if let Some(fact) = last(facts, "cost") {
            return fact.body.clone();
        }
        let costs = self.costs.borrow();
        costs
            .get(&order.id)
            .map_or(Value::Null, |(_, cost)| cost.clone())
    }

    /// Counts the open orders again, and one that closed since for good.
    pub(super) async fn count(&self) -> CallResult<()> {
        let open = self.storage.open_orders()?;
        self.costs
            .borrow_mut()
            .retain(|id, _| open.iter().any(|order| order.id == *id));
        for order in &open {
            let now = now_ms();
            let known = self.costs.borrow().get(&order.id).cloned();
            if known.as_ref().is_some_and(|(at, _)| now - at < HOLDS_MS) {
                continue;
            }
            let cost = self.counted(order, now).await?;
            if known.is_none_or(|(_, known)| known != cost) {
                self.turns.set(self.turns.get() + 1);
            }
            self.costs
                .borrow_mut()
                .insert(order.id.clone(), (now, cost));
        }
        if let Some(order) = self.storage.uncounted_order()? {
            let closed = order.closed_at.as_deref().and_then(parse_ms);
            let cost = self.counted(&order, closed.unwrap_or_else(now_ms)).await?;
            self.storage.count_order(&order, &cost)?;
        }
        Ok(())
    }

    async fn counted(&self, order: &Order, as_of: i64) -> CallResult<Value> {
        let facts = self.storage.order_facts(&order.id)?;
        let entered = steps(&facts);
        let ends = entered.iter().skip(1).map(|(_, at)| *at).chain([as_of]);
        let windows: Vec<(i64, i64)> = entered.iter().map(|(_, at)| *at).zip(ends).collect();
        let panes = self.storage.thread_sessions(&order.thread)?;
        let homes = self.homes.clone();
        let reading = self.reading.lock().await;
        let read = tokio::task::spawn_blocking(move || {
            spent_in(&panes, as_of, &windows, &homes, Budget::default())
        });
        let (spent, mut whole) = read
            .await
            .map_err(|error| CallError::other(format!("its cost was not read: {error}")))?;
        drop(reading);
        let mut by_step = Map::new();
        let mut add = |phase: OrderPhase, tokens: u64| {
            if tokens > 0 {
                let known = by_step.get(step(phase)).and_then(Value::as_u64);
                by_step.insert(step(phase).into(), json!(known.unwrap_or(0) + tokens));
            }
        };
        for ((phase, _), tokens) in entered.iter().zip(&spent) {
            add(*phase, *tokens);
        }
        let mut total: u64 = spent.iter().sum();
        for end in facts.iter().filter(|fact| fact.kind == "review_end") {
            match reviewed(end) {
                Some(tokens) => {
                    add(OrderPhase::Reviewing, tokens);
                    total += tokens;
                }
                None => whole = false,
            }
        }
        Ok(json!({ "total": total, "steps": by_step, "whole": whole }))
    }
}
