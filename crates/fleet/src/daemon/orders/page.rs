//! What a window shows of the orders: the ones that go on, the last ones that
//! closed, and one of them in full with what its steps cost.

use super::judge::{HoldReason, Judgement, judge};
use super::look::Pull;
use super::signals::Readings;
use super::{Asked, Judged, Orders, asked, drive, last, review};
use crate::daemon::asks::{optional_text, record, text};
use crate::daemon::projects::only;
use crate::daemon::socket::{CallError, CallResult};
use crate::daemon::threads::Recorded;
use crate::storage::db::{Order, OrderFact, OrderPhase, ThreadState};
use crate::time::{iso_string, now_ms, parse_ms};
use serde_json::{Map, Value, json};
use std::cell::Cell;
use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;
use std::time::Duration;
use tokio::sync::oneshot;

pub const METHOD: &str = "desktop-orders";
pub const ACT: &str = "desktop-order";
/// Closed orders of one page.
const PAGE: usize = 25;
/// Facts of one order, the last ones: a page stays small enough to read.
const FACTS: usize = 200;
/// Findings and questions of one review, each up to 4,000 characters.
const FOUND: usize = 50;
/// How long a call waits for a change before it answers what it has. A window
/// gives such a call that much more than the others.
const WAIT: Duration = Duration::from_secs(15);
const PEEK: Duration = Duration::from_millis(250);

/// Each phase the order entered, with when.
pub(super) fn steps(facts: &[OrderFact]) -> Vec<(OrderPhase, i64)> {
    let entered = facts.iter().filter_map(|fact| {
        let phase = OrderPhase::parse(fact.body["phase"].as_str()?)?;
        Some((phase, parse_ms(&fact.observed_at)?))
    });
    entered.collect()
}

/// When the order was put aside, and until when.
fn asides(facts: &[OrderFact], now: i64) -> Vec<(i64, i64)> {
    let mut asides: Vec<(i64, i64)> = Vec::new();
    let mut since = None;
    for fact in facts {
        let Some(at) = parse_ms(&fact.observed_at) else {
            continue;
        };
        match fact.kind.as_str() {
            "suspend" => since = Some(at),
            "resume" => asides.extend(since.take().map(|from| (from, at))),
            _ => {}
        }
    }
    asides.extend(since.map(|from| (from, now)));
    asides
}

/// Since when an order is held: the first of its last facts that each leave it so.
fn held_since(asked: &Asked, facts: &[OrderFact]) -> Option<i64> {
    let held = |facts: &[OrderFact]| {
        let pull = last(facts, "pull").map(|fact| fact.body["pull"].clone());
        let pull = pull.and_then(|pull| serde_json::from_value::<Pull>(pull).ok());
        judge(&asked.owed(pull.as_ref()), facts, pull.as_ref(), false)
            .hold
            .is_some()
    };
    let all = (0..facts.len()).rev();
    let first = all.take_while(|at| held(&facts[..=*at])).last()?;
    parse_ms(&facts[first].observed_at)
}

/// Since when a ready order can be merged: the first time this very change was ready,
/// out of draft and not put aside. A base that Fleet brings in is no other change.
fn ready_since(facts: &[OrderFact]) -> Option<i64> {
    let ready = |fact: &&OrderFact| fact.body["phase"] == "ready";
    let this = &facts.iter().rfind(ready)?.body["pull"]["change"];
    let same = |fact: &OrderFact| fact.body["pull"]["change"] == *this;
    let first = facts.iter().position(|fact| ready(&fact) && same(fact))?;
    let mut then = facts[first..].iter();
    let out = then.find(|fact| fact.body["pull"]["draft"] == false);
    let out = last(facts, "opened").or(out);
    let since = [Some(&facts[first]), out, last(facts, "resume")];
    let since = since.into_iter().flatten();
    since.filter_map(|fact| parse_ms(&fact.observed_at)).max()
}

/// How long the order stayed in each phase, in milliseconds, without the time it
/// was put aside. An open one still stays in its last.
fn spent(facts: &[OrderFact], now: i64) -> Map<String, Value> {
    let steps = steps(facts);
    let asides = asides(facts, now);
    let mut spent = Map::new();
    for (at, (phase, since)) in steps.iter().enumerate() {
        let closes = matches!(phase, OrderPhase::Delivered | OrderPhase::Abandoned);
        let until = steps.get(at + 1).map_or(now, |(_, until)| *until);
        if !closes {
            let known = spent.get(phase.as_str()).and_then(Value::as_i64);
            let aside = asides.iter();
            let aside = aside.map(|(from, to)| (until.min(*to) - since.max(from)).max(0));
            let all = known.unwrap_or(0) + (until - since - aside.sum::<i64>()).max(0);
            spent.insert(phase.as_str().into(), json!(all));
        }
    }
    spent
}

/// What the order cost: counts of its record, no judgement.
fn tally(facts: &[OrderFact], now: i64) -> Value {
    let count = |kind: &str| facts.iter().filter(|fact| fact.kind == kind).count();
    let ends = |status: &str, axis: &str| {
        let ends = facts.iter().filter(|fact| fact.kind == "review_end");
        ends.filter(|fact| fact.body["status"] == status && fact.body["axis"] == axis)
            .count()
    };
    let ended = facts.iter().filter(|fact| fact.kind == "review_end");
    json!({
        "ms": spent(facts, now),
        "plans": count("plan"),
        "versions": count("submit"),
        "logic": ends("complete", "logic"),
        "threat": ends("complete", "threat"),
        "failed": ends("void", "logic") + ends("void", "threat"),
        "high": ended.map(|fact| review::blocking(&fact.body)).sum::<usize>(),
        "wakes": count("wake"),
        "stalls": count("stalled"),
        "retries": count("retry"),
    })
}

/// What a window shows of a fact: no text of an agent or of a reviewer, which
/// the order's evidence and reviews hold.
fn fact(fact: &OrderFact) -> Value {
    let mut shown =
        json!({ "kind": fact.kind, "by": fact.producer, "at": parse_ms(&fact.observed_at) });
    for key in [
        "phase", "axis", "round", "status", "verdict", "family", "lacks",
    ] {
        if !fact.body[key].is_null() {
            shown[key] = fact.body[key].clone();
        }
    }
    if fact.kind == "review_end" && fact.body["status"] == "complete" {
        shown["blocking"] = json!(review::blocking(&fact.body));
        shown["remarks"] = json!(review::remarks(&fact.body));
    }
    shown
}

/// How much of a request names its order.
const TITLE_CHARS: usize = 200;

/// The first line of a request, which names its order.
pub(super) fn title_of(task: &str) -> Option<String> {
    let line = task.lines().map(str::trim).find(|line| !line.is_empty())?;
    let words = line.trim_start_matches(['#', ' ']).chars();
    Some(words.take(TITLE_CHARS).collect())
}

impl Orders {
    /// The projects that take orders.
    pub(super) fn taking(&self) -> Vec<String> {
        let projects = self.projects.snapshot();
        let taking = projects.iter().filter(|project| project.orders);
        taking.map(|project| project.slug.clone()).collect()
    }

    /// The repos of each of these projects that has several: an order names one.
    pub(super) fn several_repos(&self) -> BTreeMap<String, Vec<String>> {
        let projects = self.projects.snapshot();
        let several = projects
            .iter()
            .filter(|project| project.orders && project.repos.len() > 1);
        several
            .map(|project| (project.slug.clone(), project.repos.clone()))
            .collect()
    }

    /// Since when an order that waits for its owner does, when something dates it.
    fn waits_since(
        &self,
        order: &Order,
        judgement: &Judgement,
        facts: &[OrderFact],
    ) -> CallResult<Option<i64>> {
        if judgement.hold.is_some() {
            let asked = asked(&order.recipe).map_err(CallError::other)?;
            let got = drive::reached(&self.storage, order, facts)?;
            return Ok(held_since(&asked, &got));
        }
        if order.phase == OrderPhase::Ready {
            return Ok(ready_since(facts));
        }
        let Some(thread) = self.storage.thread(&order.thread)? else {
            return Ok(None);
        };
        let turned = thread.resolved_at.unwrap_or(thread.updated_at);
        let paused = turned
            .clone()
            .max(self.storage.paused_since()?.unwrap_or_default());
        let at = match thread.state {
            ThreadState::Blocked => match self.storage.board_thread_question(&thread.id)? {
                Some(asked) => asked.escalated_at.unwrap_or(paused),
                None => turned,
            },
            ThreadState::Starting | ThreadState::Sleeping => paused,
            _ => turned,
        };
        Ok(parse_ms(&at))
    }

    /// A window's line of an order, on one read of its record: the daemon answers
    /// nobody else meanwhile.
    fn row(&self, order: &Order, facts: &[OrderFact], judged: &Judged) -> CallResult<Value> {
        let (shown, hold_reason) = self.summary_with_hold(order, facts, judged)?;
        let (judgement, pull) = judged;
        let closed = order.closed_at.is_some();
        let waits = shown["next"]["who"] == "owner";
        let asked = self.storage.order_slug_asked(&order.id)?;
        // A window offers what this daemon can do, and no more.
        let acts = match (closed, &judgement.suspended) {
            (true, _) => vec![],
            (false, Some(_)) => vec!["resume"],
            (false, None) => vec!["suspend"],
        };
        let held = if closed {
            None
        } else {
            hold_reason
                .filter(HoldReason::is_whole)
                .map(|reason| reason.into_held(self.machine.clone(), self.install))
        };
        let state =
            |piece: &super::judge::Piece| json!({ "name": piece.name, "state": piece.state });
        let mut row = json!({
            "id": order.id,
            "project": order.project,
            "repo": order.repo,
            "slug": order.slug,
            "asked": asked.filter(|slug| *slug != order.slug),
            "title": shown["title"],
            "phase": order.phase,
            "who": shown["next"]["who"],
            "action": shown["next"]["action"],
            "waitsSince": if waits { self.waits_since(order, judgement, facts)? } else { None },
            "hold": if closed { Value::Null } else { shown["hold"].clone() },
            "held": held,
            "suspended": if closed { Value::Null } else { shown["suspended"].clone() },
            "caution": shown["caution"],
            "expectations": shown["expectations"],
            "acts": acts,
            "stale": shown["stale"],
            "thread": shown["thread"]["state"],
            "threadId": order.thread,
            "pr": pull.as_ref().map(|pull| json!({
                "number": pull.number,
                "url": pull.url,
                "head": pull.head,
                "weakened": pull.weakened,
                "checks": pull.checks.iter().map(|check| json!({ "name": check.name, "state": check.state })).collect::<Vec<_>>(),
                "optional": pull.optional,
            })),
            "evidence": judgement.evidence.iter().map(state).collect::<Vec<_>>(),
            "remarks": review::remarks_left(facts),
            "createdAt": parse_ms(&order.created_at),
            "closedAt": order.closed_at.as_deref().and_then(parse_ms),
            "cost": self.cost_of(order, facts),
            // Its cost is counted later, and moves nothing.
            "movedAt": facts.iter().rfind(|fact| fact.kind != "cost").and_then(|fact| parse_ms(&fact.observed_at)),
            "tally": tally(facts, now_ms()),
        });
        self.put_overlaps(order, &mut row);
        Ok(row)
    }

    /// Does what the owner asks of an order from a window. A refusal is an answer,
    /// not a failed call: a window takes the latter for a lost right.
    pub async fn act(self: &Rc<Self>, params: Option<&Value>) -> CallResult<Value> {
        let mut fields = record(params)?;
        let act = text(&fields, "act")?;
        fields.remove("act");
        let fields = Value::Object(fields);
        let done = match act.as_str() {
            "start" => {
                self.until_recorded(async move |orders, recorded| {
                    orders.admit(Some(&fields), true, None, recorded).await
                })
                .await
            }
            "retry" => self.retry(Some(&fields)).await,
            "abandon" => self.abandon(Some(&fields)),
            "suspend" => self.suspend(Some(&fields)),
            "resume" => self.resume(Some(&fields)).await,
            "study" => self.study_now(),
            "learn" => self.learn(fields, ACT).await,
            "improve" => {
                let id = text(&record(Some(&fields))?, "id")?;
                self.until_recorded(async move |orders, recorded| {
                    orders.improve(&id, recorded).await
                })
                .await
            }
            "dismiss" => self.set_aside(&text(&record(Some(&fields))?, "id")?),
            _ => return Err(CallError::Range(format!("{ACT} takes no act {act}"))),
        };
        let (order, refused) = match done {
            Ok(shown) => (shown["id"].clone(), None),
            Err(CallError::Storage(error)) => return Err(error.into()),
            Err(error) => (Value::Null, Some(error.message().to_string())),
        };
        Ok(json!({ "version": 1, "order": order, "refused": refused }))
    }

    /// Answers as soon as the work that a window asks for is on the record, or is over
    /// without it. Its agent takes many seconds more to start, and the work itself shows
    /// what comes of that.
    pub(super) async fn until_recorded(
        self: &Rc<Self>,
        work: impl AsyncFnOnce(Rc<Self>, Recorded<'_>) -> CallResult<Value> + 'static,
    ) -> CallResult<Value> {
        let (tell, told) = oneshot::channel();
        let (orders, threads) = (Rc::clone(self), Rc::clone(&self.threads));
        tokio::task::spawn_local(async move {
            let tell = Cell::new(Some(tell));
            let recorded = |id: &str| {
                if let Some(tell) = tell.take() {
                    let _ = tell.send(Ok(json!({ "id": id })));
                }
                Ok(())
            };
            let done = work(orders, &recorded).await;
            match (tell.take(), done) {
                (Some(tell), done) => {
                    let _ = tell.send(done);
                }
                (None, Err(error)) => threads.report(&error),
                (None, Ok(_)) => {}
            }
        });
        told.await
            .map_err(|_| CallError::other("the start ended without an answer"))?
    }

    /// Names what a window shows now. It changes with the record, with how the
    /// last look at a PR ended, and with the daemon.
    fn mark(&self) -> CallResult<String> {
        let mut hasher = DefaultHasher::new();
        self.storage.orders_mark()?.hash(&mut hasher);
        self.born.hash(&mut hasher);
        self.turns.get().hash(&mut hasher);
        Ok(format!("{:016x}", hasher.finish()))
    }

    /// The first page once it is no longer the one named in `after`, or the same
    /// one when nothing moves for a while.
    pub async fn follow(&self, params: Option<&Value>) -> CallResult<Value> {
        let mut fields = record(params)?;
        if let Some(after) = optional_text(&fields, "after")? {
            only(&fields, &["after"], METHOD)?;
            let end = tokio::time::Instant::now() + WAIT;
            while self.mark()? == after && tokio::time::Instant::now() < end && !(self.stopping)() {
                crate::health::waiting(end + PEEK, tokio::time::sleep(PEEK)).await;
            }
            fields.remove("after");
        }
        // Its owner opens this one: what crosses it now, not at the last look.
        if let Some(id) = optional_text(&fields, "order")? {
            let order = self.known(&id)?;
            if order.closed_at.is_none() {
                self.overlaps(&order).await;
            }
        }
        self.page(Some(&Value::Object(fields)))
    }

    /// The orders a window shows, or one in full.
    pub fn page(&self, params: Option<&Value>) -> CallResult<Value> {
        let fields = record(params)?;
        only(&fields, &["order", "before"], METHOD)?;
        let now = iso_string(now_ms());
        // Read first: what moves while the page is read shows in the next one.
        let mark = self.mark()?;
        let before = optional_text(&fields, "before")?;
        let asked = optional_text(&fields, "order")?;
        if before.is_some() && asked.is_some() {
            return Err(CallError::Range(format!(
                "{METHOD} takes `order` or `before`, not both"
            )));
        }
        if let Some(id) = asked {
            let order = self.known(&id)?;
            let mut facts = self.storage.order_facts(&id)?;
            let judged = self.judged_on(&order, &facts)?;
            let mut shown = self.row(&order, &facts, &judged)?;
            let (judgement, pull) = judged;
            facts.retain(|fact| fact.kind != "cost");
            if order.closed_at.is_some() {
                shown["learning"] = self.assessment(&order)?;
            }
            let ends = steps(&facts).into_iter();
            shown["steps"] = ends
                .map(|(phase, at)| json!({ "phase": phase, "at": at }))
                .collect();
            shown["evidence"] = json!(judgement.evidence);
            for piece in shown["evidence"].as_array_mut().into_iter().flatten() {
                // What the agent said stays in the record: the piece is only told as its word.
                if piece["state"] == "declared" {
                    piece["why"] = Value::Null;
                }
            }
            let mut reviews = review::findings(&facts);
            for review in &mut reviews {
                let mut omitted = 0;
                for key in ["findings", "questions"] {
                    if let Some(all) = review[key].as_array_mut() {
                        omitted += all.len().saturating_sub(FOUND);
                        all.truncate(FOUND);
                    }
                }
                review["omitted"] = json!(omitted);
            }
            shown["reviews"] = json!(reviews);
            // Its owner arbitrates on it: the one text of an agent that a window gets.
            if let Some(pull) = pull.filter(|_| order.closed_at.is_none())
                && !judgement.contested.is_empty()
            {
                shown["answer"] = json!(review::answer(&facts, &pull).map(|(_, said)| said));
            }
            shown["missingAtMerge"] =
                last(&facts, "pull").map_or(Value::Null, |fact| fact.body["missing"].clone());
            let early = facts.len().saturating_sub(FACTS);
            shown["facts"] = facts[early..].iter().map(fact).collect();
            shown["earlier"] = json!(early);
            return Ok(json!({ "version": 1, "at": now, "order": shown }));
        }
        if let Some(before) = &before
            && self
                .storage
                .order(before)?
                .is_none_or(|order| order.closed_at.is_none())
        {
            return Err(CallError::Range(format!("{before} is no closed order")));
        }
        let mut closed = self.storage.closed_orders(before.as_deref(), PAGE + 1)?;
        let more = closed.len() > PAGE;
        closed.truncate(PAGE);
        // The open ones are on the first page alone.
        let open = match before {
            Some(_) => Vec::new(),
            None => self.storage.open_orders()?,
        };
        let mut readings = Readings::default();
        let mut rows = |orders: &[Order]| -> CallResult<Vec<Value>> {
            orders
                .iter()
                .map(|order| {
                    let facts = self.storage.order_facts(&order.id)?;
                    readings.scan(order, &facts, self.stale(order));
                    self.row(order, &facts, &self.judged_on(order, &facts)?)
                })
                .collect()
        };
        let open = rows(&open)?;
        let closed_rows = rows(&closed)?;
        let projects = self.taking();
        let mut lessons = Map::new();
        let mut blocked = Map::new();
        for project in &projects {
            let (found, waiting) = self.proposed(project)?;
            if found > 0 {
                lessons.insert(project.clone(), json!(found));
            }
            if waiting > 0 {
                blocked.insert(project.clone(), json!(waiting));
            }
        }
        Ok(json!({
            "version": 1,
            "at": now,
            "mark": mark,
            "projects": projects,
            "expectations": true,
            "learning": true,
            "lessons": lessons,
            "blockedLessons": blocked,
            "study": self.studied(readings, METHOD)?,
            "open": open,
            "closed": closed_rows,
            "next": closed.last().filter(|_| more).map(|order| &order.id),
        }))
    }
}
