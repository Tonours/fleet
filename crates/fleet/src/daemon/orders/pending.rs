//! A submission that waits for GitHub: its limit on calls kept Fleet from reading the
//! PR. The record keeps the words of the agent with the commit they are of, and Fleet
//! hands them over again by itself, as if they had just been sent.

use super::look::{Unread, lacks};
use super::{Orders, drive, plan_digest, seen};
use crate::daemon::gh::{HORIZON_MS, Limit};
use crate::daemon::socket::{CallError, CallResult};
use crate::storage::db::{Order, OrderFact, Storage, StorageError};
use crate::time::{iso_string, now_ms, parse_ms};
use serde_json::{Value, json};
use std::cell::Cell;
use std::rc::Rc;

const PENDING: &str = "pending";
const DROPPED: &str = "dropped";
/// How many times Fleet asks again before it gives the submission back.
const TRIES: u32 = 10;
/// How long before it asks when GitHub does not say, doubled each time.
const FIRST_MS: i64 = 60_000;
const LONGEST_MS: i64 = 3_600_000;

tokio::task_local! {
    /// Whether the try that this task makes asked GitHub anything.
    static ASKED: Cell<bool>;
}

/// Notes that GitHub is asked.
pub(super) fn asks() {
    let _ = ASKED.try_with(|asked| asked.set(true));
}

/// Whether this is a try that limits known before it kept from asking anything.
pub(super) fn asked_nothing() -> bool {
    ASKED.try_with(|asked| !asked.get()).unwrap_or(false)
}

/// Where the record says what became last of what the agent handed over.
fn place(facts: &[OrderFact]) -> Option<usize> {
    let of = |fact: &OrderFact| [PENDING, DROPPED, "submit"].contains(&fact.kind.as_str());
    facts.iter().rposition(of)
}

fn last(facts: &[OrderFact]) -> Option<&OrderFact> {
    place(facts).map(|at| &facts[at])
}

/// The submission that waits, when the last one does.
pub fn kept(facts: &[OrderFact]) -> Option<&OrderFact> {
    last(facts).filter(|fact| fact.kind == PENDING)
}

/// What the agent last handed over, and where in the record. None while it waits, or once
/// Fleet gave it back: what was taken before it does not count again.
pub fn taken(facts: &[OrderFact]) -> Option<(usize, &OrderFact)> {
    let at = place(facts)?;
    Some((at, &facts[at])).filter(|(_, fact)| fact.kind == "submit")
}

/// Whether the agent still has to hand over again what Fleet gave back at `at`. An
/// earlier one that was given back too is of a commit and a reason that are past.
pub fn given_back(facts: &[OrderFact], at: usize) -> bool {
    place(facts) == Some(at) && facts[at].kind == DROPPED
}

/// What the status of an order says of it.
pub fn shown(facts: &[OrderFact]) -> Option<Value> {
    let body = &kept(facts)?.body;
    Some(json!({
        "state": PENDING,
        "head": body["head"],
        "why": body["why"],
        "next": body["next"],
    }))
}

/// What `next` says of it: nobody but Fleet has anything to do.
pub fn told(facts: &[OrderFact]) -> Option<String> {
    let body = &kept(facts)?.body;
    let [head, why, next] = ["head", "why", "next"].map(|key| body[key].as_str());
    Some(format!(
        "hands {} over again by itself, not before {}: {}",
        head.unwrap_or_default(),
        next.unwrap_or_default(),
        why.unwrap_or_default()
    ))
}

fn reviews(facts: &[OrderFact]) -> usize {
    facts
        .iter()
        .filter(|fact| fact.kind == "review_end")
        .count()
}

/// Why words said of the commit `then` say nothing of a change that is at `now`.
pub fn moved(now: &str, then: &str) -> String {
    format!("the change is at {now}: it changed since {then}")
}

/// Why words kept at `kept` no longer answer what they were said of.
pub fn outdated(kept: &OrderFact, facts: &[OrderFact]) -> Option<String> {
    if kept.body["plan"].as_str() != plan_digest(facts) {
        return Some("the plan changed since it was handed over".into());
    }
    (kept.body["reviews"] != json!(reviews(facts)))
        .then(|| "a review ended since it was handed over".into())
}

/// When to ask again: at the time that GitHub gives, and less and less often.
fn next_try(limit: Limit, tries: u32, now: i64) -> i64 {
    let delay = FIRST_MS.saturating_mul(1 << tries.min(16)).min(LONGEST_MS);
    let sure = tries == 0 && !limit.secondary && limit.back.is_some();
    let soonest = if sure { now } else { now + delay };
    let back = limit.back.unwrap_or(soonest);
    back.clamp(soonest, now + HORIZON_MS)
}

/// Puts on record that `dropped` no longer holds. False, and nothing is, when it is not
/// what `facts` have last, or when `order`, read before them, moved since.
fn drop_kept(
    storage: &Storage,
    order: &Order,
    facts: &[OrderFact],
    dropped: &OrderFact,
    why: &str,
) -> Result<bool, StorageError> {
    // A merge closed it, its owner put it aside, or its agent handed over another
    // meanwhile.
    if order.closed_at.is_some()
        || drive::suspended(facts).is_some()
        || kept(facts) != Some(dropped)
    {
        return Ok(false);
    }
    let why = why.trim_start_matches("order submit refused: ");
    let body = json!({ "head": dropped.body["head"], "why": why });
    storage.step_order(order, order.phase, DROPPED, "daemon", &body)
}

impl Orders {
    /// Keeps what an agent said of the commit `head` until GitHub answers. False, and
    /// nothing is kept, when the order moved meanwhile.
    pub(super) fn keep(
        &self,
        order: &Order,
        facts: &[OrderFact],
        (said, head): (&Value, &str),
        (unread, limit): (&Unread, Limit),
        again: Option<&OrderFact>,
    ) -> CallResult<bool> {
        let tries = again.map_or(0, |kept| {
            let tries = kept.body["tries"].as_u64().unwrap_or_default();
            u32::try_from(tries).unwrap_or(TRIES).saturating_add(1)
        });
        if tries >= TRIES {
            return Err(CallError::refused(format!(
                "{TRIES} tries in a row did not read the PR as it is: {}",
                unread.why
            )));
        }
        let body = json!({
            "said": said,
            "head": head,
            "plan": plan_digest(facts),
            "reviews": reviews(facts),
            "why": unread.why,
            "next": iso_string(next_try(limit, tries, now_ms())),
            "tries": tries,
        });
        let by = if again.is_some() { "daemon" } else { "agent" };
        Ok(self
            .storage
            .step_order(order, order.phase, PENDING, by, &body)?)
    }

    /// Whether GitHub can show the open PR at `there` only because it is late: the commit
    /// that `kept` is of comes after it, or git did not say that it does not.
    pub(super) async fn is_late(&self, order: &Order, kept: &OrderFact, there: &str) -> bool {
        let Some(said) = kept.body["head"].as_str().filter(|said| *said != there) else {
            return false;
        };
        match self.is_ancestor(&order.repo, there, said).await {
            Some(older) => older,
            // The commit before a push is here, as all that the pushed one comes from.
            None => lacks(&self.git, &order.repo, there).await != Some(true),
        }
    }

    /// Hands over again each submission whose time has come.
    pub(super) async fn hand_over_kept(self: &Rc<Self>) -> CallResult<()> {
        for order in self.storage.open_orders()? {
            // The id of a pruned thread can come back with an order of its own.
            let current = self.storage.open_order_of(&order.thread)?;
            if current.is_none_or(|current| current.id != order.id) {
                continue;
            }
            let facts = self.storage.order_facts(&order.id)?;
            // Fleet starts nothing for an order put aside: it waits to be taken up.
            if drive::suspended(&facts).is_some() {
                continue;
            }
            let Some(kept) = kept(&facts) else {
                self.tell_dropped(&order, &facts)?;
                continue;
            };
            let next = kept.body["next"].as_str().and_then(parse_ms);
            // A try that cannot be made is none: it would put the next one off.
            if next.is_some_and(|next| next > now_ms()) || self.limits.all_held() {
                continue;
            }
            // The one before took time: Fleet can have been paused or stopped.
            if (self.stopping)() || self.storage.paused()? {
                return Ok(());
            }
            let Some(thread) = self.storage.thread(&order.thread)? else {
                continue;
            };
            let again = self.hand_over(&thread, Some(&kept.body["said"]), Some(kept));
            match ASKED.scope(Cell::new(false), again).await {
                Ok(_) => {}
                Err(CallError::Storage(error)) => return Err(CallError::Storage(error)),
                Err(error) => self.give_back(&order.id, kept, error.message())?,
            }
        }
        Ok(())
    }

    /// Drops the words kept of another commit than the one that the PR was just read at,
    /// without waiting for their time. GitHub can show a push late: a PR that is still
    /// behind that commit says nothing yet.
    pub(super) async fn drop_moved(&self, id: &str) -> CallResult<()> {
        let order = self.known(id)?;
        let facts = self.storage.order_facts(id)?;
        let pull = seen(&order).filter(|pull| pull.state == "OPEN");
        let (Some(kept), Some(pull)) = (kept(&facts), pull) else {
            return Ok(());
        };
        let Some(said) = kept.body["head"].as_str().filter(|head| *head != pull.head) else {
            return Ok(());
        };
        // A git that cannot tell says nothing either: the words wait for their time.
        if self.is_ancestor(&order.repo, &pull.head, said).await == Some(false) {
            self.drop_seen(&order, &facts, kept, &moved(&pull.head, said))?;
        }
        Ok(())
    }

    /// Drops `kept`, which no longer holds for `order` as it was read with `facts`, and wakes
    /// its agent for another. What moved since leaves it as it is.
    fn drop_seen(
        &self,
        order: &Order,
        facts: &[OrderFact],
        kept: &OrderFact,
        why: &str,
    ) -> CallResult<()> {
        if !drop_kept(&self.storage, order, facts, kept, why)? {
            return Ok(());
        }
        self.tell_dropped(order, &self.storage.order_facts(&order.id)?)
    }

    /// Drops a submission that no longer holds, and wakes its agent for another.
    fn give_back(&self, id: &str, dropped: &OrderFact, why: &str) -> CallResult<()> {
        let order = self.known(id)?;
        let facts = self.storage.order_facts(id)?;
        self.drop_seen(&order, &facts, dropped, why)
    }

    /// Wakes the agent of a submission that was dropped, once. The record of the drop is
    /// what asks for it: a daemon that stopped between the two leaves it to the next one.
    fn tell_dropped(&self, order: &Order, facts: &[OrderFact]) -> CallResult<()> {
        let Some(at) = place(facts).filter(|at| facts[*at].kind == DROPPED) else {
            return Ok(());
        };
        let body = &facts[at].body;
        let name = format!("order-submit:{}:{at}", order.id);
        let key = format!("{}:{name}", order.thread);
        if self.storage.wake(&key)?.is_some() {
            return Ok(());
        }
        let Some(thread) = self.storage.thread(&order.thread)? else {
            return Ok(());
        };
        let [head, why] = ["head", "why"].map(|key| body[key].as_str().unwrap_or_default());
        let event = format!(
            "your submission of {head} waited for GitHub, and Fleet dropped it: {why}. Nothing of it counts. Mend that if it is yours to mend, then run `fleet order submit` again."
        );
        self.threads.record_run_wake(&thread, &name, event);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{DROPPED, Limit, PENDING, drop_kept, kept, next_try};
    use crate::storage::db::{NewOrder, NewThread, Storage};
    use serde_json::{Map, json};

    #[test]
    fn a_submission_newer_than_the_facts_that_were_read_is_never_dropped() {
        let dir = tempfile::tempdir().expect("folder");
        let path = dir.path().join("fleet.sqlite");
        let storage = Storage::open(path.to_str().expect("path")).expect("storage");
        for newer in [None, Some(PENDING), Some("submit")] {
            let id = format!("o-{}", newer.unwrap_or("none"));
            let thread = NewThread {
                id: format!("t-{id}"),
                project: "p".into(),
                slug: id.clone(),
                repo: Some("/r".into()),
                dir: format!("/d/{id}"),
                task: "t".into(),
                created_by: "owner".into(),
                kind: None,
                parent: None,
                model: None,
                effort: None,
                harness: None,
                profile: None,
                done_when: None,
            };
            let order = NewOrder {
                id: id.clone(),
                request: id.clone(),
                tier: "standard".into(),
                recipe: "{}".into(),
                recipe_digest: "d".into(),
                expectations: Map::new(),
            };
            storage.record_order_thread(&thread, &order).expect("order");
            let read = || storage.order(&id).expect("read").expect("an order");
            let say = |kind: &str, head: &str| {
                let order = read();
                let body = json!({ "head": head });
                let said = storage.step_order(&order, order.phase, kind, "agent", &body);
                assert!(said.expect("a fact"));
            };
            say(PENDING, "first");
            let (order, facts) = (read(), storage.order_facts(&id).expect("facts"));
            // Another daemon writes between that read and the drop.
            if let Some(kind) = newer {
                say(kind, "second");
            }
            let first = kept(&facts).expect("kept");
            let dropped = drop_kept(&storage, &order, &facts, first, "x").expect("a word");
            assert_eq!(dropped, newer.is_none(), "{newer:?}");
            let facts = storage.order_facts(&id).expect("facts");
            let last = facts.last().expect("a fact");
            assert_eq!(last.kind, newer.unwrap_or(DROPPED));
            let head = if newer.is_some() { "second" } else { "first" };
            assert_eq!(last.body["head"], head);
        }
    }

    #[test]
    fn github_says_when_to_ask_again_and_a_limit_that_lasts_is_asked_less() {
        let at = |back: Option<i64>, secondary, tries| {
            let limit = Limit {
                back,
                secondary,
                own: None,
            };
            next_try(limit, tries, 1_000) - 1_000
        };
        assert_eq!(at(Some(601_000), false, 0), 600_000);
        assert_eq!(at(Some(0), false, 0), 0, "it is over");
        assert_eq!(at(Some(0), false, 1), 120_000);
        assert_eq!(at(Some(601_000), false, 1), 600_000);
        assert_eq!(at(None, false, 0), 60_000);
        assert_eq!(at(None, false, 9), 3_600_000);
        assert_eq!(at(Some(2_000), true, 0), 60_000);
        assert_eq!(at(Some(301_000), true, 0), 300_000);
        assert_eq!(at(Some(90_001_000), true, 0), 90_000_000, "over a day");
        assert_eq!(at(Some(i64::MAX), false, 0), 30 * 24 * 3_600_000);
    }
}
