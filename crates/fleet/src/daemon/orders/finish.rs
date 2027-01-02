//! The last steps of an order, which need no agent: Fleet brings the base in,
//! opens the PR for its owner's merge, and tells them when an order waits.

use super::judge::BASE;
use super::look::{Pull, Unread};
use super::{Orders, drive, pending};
use crate::daemon::gh::denied;
use crate::daemon::socket::CallResult;
use crate::storage::db::{
    EventChanges, EventKind, NewEvent, ORDER_SUBJECT, Order, OrderFact, OrderPhase, StorageError,
};
use crate::time::{iso_string, now_ms, parse_ms};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

const ID: &str = "query($owner:String!,$name:String!,$number:Int!){repository(owner:$owner,name:$name){pullRequest(number:$number){id headRefOid isDraft timelineItems(last:1,itemTypes:[READY_FOR_REVIEW_EVENT,CONVERT_TO_DRAFT_EVENT]){nodes{... on Node{id}}}}}}";
const OPEN: &str = "mutation($id:ID!){markPullRequestReadyForReview(input:{pullRequestId:$id}){pullRequest{id headRefOid isDraft}}}";
const DRAFT: &str = "mutation($pull:ID!){convertPullRequestToDraft(input:{pullRequestId:$pull}){pullRequest{id isDraft}}}";
const TURNS: &str = "query($node:ID!){viewer{login} node(id:$node){... on PullRequest{id state isDraft headRefOid timelineItems(last:2,itemTypes:[READY_FOR_REVIEW_EVENT,CONVERT_TO_DRAFT_EVENT]){nodes{__typename ... on Node{id} ... on ReadyForReviewEvent{actor{login}}}}}}}";
/// Fleet is about to take the PR out of draft, and does not know yet what came of it.
const OPENING: &str = "opening";
/// A PR that moved as Fleet opened it, until it is known to be as it should again.
const ASTRAY: &str = "astray";
const MENDED: &str = "mended";
const OPENED: &str = "opened";
/// Fleet asked for the draft of an astray PR, and does not know whether GitHub did it.
const REDRAFT: &str = "redraft";
/// How long GitHub may take to show the commit an update made.
const SHOWN_IN: Duration = Duration::from_secs(600);
/// How long GitHub may take to show what came of a call whose answer was lost.
const LATE_MS: i64 = 60_000;

/// What Fleet last asked GitHub to do for an order.
pub(super) struct Asked {
    number: i64,
    head: String,
    done: bool,
    at: Instant,
}

impl Asked {
    /// Whether it was about this very commit.
    fn of(&self, pull: &Pull) -> bool {
        (self.number, &self.head) == (pull.number, &pull.head)
    }

    /// GitHub shows the updated branch a moment after it took the call.
    fn shows_soon(&self) -> bool {
        self.done && self.at.elapsed() < SHOWN_IN
    }
}

/// The last call that took a PR out of draft, or may have, until it is known to be as it
/// should.
fn unsettled(facts: &[OrderFact]) -> Option<&OrderFact> {
    let known = [OPENING, ASTRAY, MENDED, OPENED];
    let last = facts.iter().rev();
    let last = last.into_iter().find(|fact| known.contains(&&*fact.kind))?;
    [OPENING, ASTRAY].contains(&&*last.kind).then_some(last)
}

/// The PR that Fleet still has to put back in draft.
fn astray(facts: &[OrderFact]) -> Option<&OrderFact> {
    unsettled(facts).filter(|fact| fact.kind == ASTRAY)
}

/// Whether the owner put the PR back in draft at this very commit, after Fleet opened it there.
fn drafted(facts: &[OrderFact], pull: &Pull) -> bool {
    let last = facts.iter().rev().find(|fact| fact.kind == MENDED);
    last.is_some_and(|fact| fact.body["number"] == pull.number && fact.body["draft"] == *pull.head)
}

impl Orders {
    /// Whether Fleet asked GitHub to bring the base of this very commit in, and
    /// nothing came of it: only the agent can merge it now.
    pub(super) fn tried_base(&self, id: &str, pull: &Pull) -> bool {
        let finished = self.finished.borrow();
        let known = finished.get(&(id.to_string(), false));
        known.is_some_and(|known| known.of(pull) && !known.shows_soon())
    }

    /// Does what is left once the agent gave its part. Whether the order now
    /// waits for GitHub to show it.
    pub(super) async fn finish(&self, id: &str) -> CallResult<bool> {
        self.mend(id).await?;
        // Nothing else is done to a PR that is open where it should not be, or that can be.
        // One that still is a draft is opened again.
        let facts = self.storage.order_facts(id)?;
        let opening = unsettled(&facts).is_some();
        if astray(&facts).is_some() {
            return Ok(false);
        }
        let Some(order) = self.storage.order(id)? else {
            return Ok(false);
        };
        let (judgement, pull) = self.judged(&order)?;
        let free = judgement.hold.is_none() && judgement.suspended.is_none();
        let Some(pull) = pull.filter(|pull| pull.state == "OPEN" && free) else {
            return Ok(false);
        };
        let mut parts = pull
            .url
            .trim_start_matches("https://github.com/")
            .split('/');
        let (Some(owner), Some(name)) = (parts.next(), parts.next()) else {
            return Ok(false);
        };
        let missing = judgement.missing();
        let ready = missing.is_empty() && order.phase == OrderPhase::Ready && pull.draft;
        if !ready && (opening || missing != [BASE]) {
            return Ok(false);
        }
        // Once per commit: a base that conflicts is its agent's to merge, and a
        // PR put back in draft is its owner's choice.
        let step = (id.to_string(), ready);
        if let Some(known) = self.finished.borrow().get(&step)
            && known.of(&pull)
            && (known.done || !ready)
        {
            return Ok(!ready && known.shows_soon());
        }
        if ready && drafted(&self.storage.order_facts(id)?, &pull) {
            return Ok(false);
        }
        // What its agent handed over last is not judged yet.
        if self.waits(id)? {
            return Ok(false);
        }
        // The owner can have paused Fleet since the sweep began.
        if self.storage.paused()? || (self.stopping)() {
            return Ok(true);
        }
        let Some(binary) = self.gh.as_deref() else {
            return Ok(false);
        };
        let ran = if ready {
            self.open_pr(&order, binary, (owner, name), &pull).await
        } else {
            let place = format!("repos/{owner}/{name}/pulls/{}/update-branch", pull.number);
            let head = format!("expected_head_sha={}", pull.head);
            let args = ["-X", "PUT", &place, "-f", &head].map(String::from);
            self.api(binary, args.to_vec()).await.map(drop)
        };
        // A limit says nothing of the PR, and another order can have met it: a sweep
        // does this once it ends.
        if ran.as_ref().is_err_and(|unread| unread.wait.is_some()) {
            return Ok(true);
        }
        let done = ran.is_ok();
        let last = self.finished.borrow_mut().insert(
            step,
            Asked {
                number: pull.number,
                head: pull.head.clone(),
                done,
                at: Instant::now(),
            },
        );
        match ran {
            Ok(_) => {
                let what = if ready { OPENED } else { "update" };
                self.note(
                    id,
                    what,
                    &json!({ "number": pull.number, "head": pull.head }),
                )?;
            }
            Err(unread) if last.is_none_or(|last| last.done || last.head != pull.head) => {
                (self.log)(&format!("orders: {id}: {}", unread.why));
            }
            Err(_) => {}
        }
        Ok(done)
    }

    /// Whether the last submission of the order still waits for GitHub.
    fn waits(&self, id: &str) -> Result<bool, StorageError> {
        Ok(pending::kept(&self.storage.order_facts(id)?).is_some())
    }

    /// Takes a PR out of draft, as `gh pr ready` does, whose failure does not say when a
    /// limit ends.
    async fn open_pr(
        &self,
        order: &Order,
        gh: &str,
        (owner, name): (&str, &str),
        pull: &Pull,
    ) -> Result<(), Unread> {
        let [number, owner, name] = [
            format!("number={}", pull.number),
            format!("owner={owner}"),
            format!("name={name}"),
        ];
        let fields = ["-F", &number, "-f", &owner, "-f", &name];
        let found = self.ask(gh, ID, &fields).await?;
        let found = &found["data"]["repository"]["pullRequest"];
        let id = found["id"].as_str();
        let id = id.ok_or("GitHub gave no id of the PR")?;
        // Each step of an order moves it: its agent can have handed over another version
        // while GitHub answered, taken or not, which the next sweep judges.
        let stands = || {
            let now = self.storage.order(&order.id);
            let now = now.map_err(|error| error.to_string())?;
            Ok::<_, String>(now.as_ref() == Some(order))
        };
        let moved = || Unread::later("the order moved meanwhile".into());
        if found["headRefOid"] != *pull.head || found["isDraft"] != true || !stands()? {
            return Err(moved());
        }
        // Kept before the call: GitHub can do it and its answer never come, to this daemon
        // or to any.
        let before = &found["timelineItems"]["nodes"][0]["id"];
        let body = json!({
            "number": pull.number, "pull": id, "head": pull.head, "before": before,
        });
        let facts = self.storage.order_facts(&order.id);
        let facts = facts.map_err(|error| error.to_string())?;
        let known = unsettled(&facts);
        // One call that nothing came of is made again on the same record, as often as it
        // takes. Any other is looked into first.
        if known.is_some_and(|known| {
            ["pull", "before"]
                .iter()
                .any(|key| known.body[key] != body[key])
        }) {
            return Err(moved());
        }
        if known.is_none_or(|known| known.body != body) {
            let noted = self
                .storage
                .step_order(order, order.phase, OPENING, "daemon", &body);
            if !noted.map_err(|error| error.to_string())? {
                return Err(moved());
            }
        }
        // That record is a step of its own.
        let order = self.storage.order(&order.id);
        let order = order
            .map_err(|error| error.to_string())?
            .ok_or_else(moved)?;
        let stands = || {
            let now = self.storage.order(&order.id);
            let now = now.map_err(|error| error.to_string())?;
            Ok::<_, String>(now.as_ref() == Some(&order))
        };
        let told = self.ask(gh, OPEN, &["-f", &format!("id={id}")]).await?;
        let opened = &told["data"]["markPullRequestReadyForReview"]["pullRequest"];
        if opened["id"] != id || opened["isDraft"] != false {
            return Err("GitHub did not say that the PR is out of draft".into());
        }
        // GitHub opens the PR at whatever commit it has by then, judged or not.
        if opened["headRefOid"] != *pull.head || !stands()? {
            // Kept first: a limit can hold the next call for longer than this daemon lives.
            let noted = self.note(&order.id, ASTRAY, &body);
            if !noted.map_err(|error| error.message().to_string())? {
                // Only an order that is closed takes no note: the PR is its owner's.
                (self.log)(&format!(
                    "orders: {}: PR #{} moved as Fleet opened it, and stays open: the order is closed",
                    order.id, pull.number
                ));
                return Err(moved());
            }
            // Another version can be taken and ready by now, at the commit that it opened at.
            let ready = self.ready_at(&order.id, &body);
            let ready = ready.map_err(|error| error.message().to_string())?;
            if let Err(unread) = self.put_back(&order.id, gh, &body, ready.as_deref()).await {
                (self.log)(&format!(
                    "orders: {}: PR #{} moved as Fleet opened it, and is not back in draft yet: {}",
                    order.id,
                    pull.number,
                    unread.said()
                ));
            }
            return Err(moved());
        }
        Ok(())
    }

    /// Looks into the last call that took a PR out of draft, or may have, and tries again to
    /// put back the one that moved meanwhile. What fails is tried at the next sweep.
    async fn mend(&self, id: &str) -> CallResult<()> {
        let facts = self.storage.order_facts(id)?;
        let Some(fact) = unsettled(&facts) else {
            return Ok(());
        };
        let Some(gh) = self.gh.as_deref() else {
            return Ok(());
        };
        if self.storage.paused()? || (self.stopping)() {
            return Ok(());
        }
        let ready = self.ready_at(id, &fact.body)?;
        // The owner is told of it until then.
        let _ = self.put_back(id, gh, &fact.body, ready.as_deref()).await;
        Ok(())
    }

    /// The commit at which it is right that the PR of an `astray` fact is open: the order
    /// can be ready there by now.
    fn ready_at(&self, id: &str, astray: &Value) -> CallResult<Option<String>> {
        let Some(order) = self.storage.order(id)? else {
            return Ok(None);
        };
        let facts = self.storage.order_facts(id)?;
        let (judgement, pull) = self.judged_on(&order, &facts)?;
        let ready = order.phase == OrderPhase::Ready
            && judgement.missing().is_empty()
            && judgement.hold.is_none()
            && pending::kept(&facts).is_none();
        let pull = pull.filter(|pull| ready && astray["number"] == pull.number);
        Ok(pull.map(|pull| pull.head))
    }

    /// Puts the PR of an `astray` fact back in draft, unless it is no longer what Fleet did
    /// alone: its owner can have closed it, or chosen its state since. Both can share a
    /// login, so only the turns of the PR since then tell. Nothing is over before GitHub
    /// says that this very PR is a draft.
    async fn put_back(
        &self,
        order: &str,
        gh: &str,
        astray: &Value,
        ready: Option<&str>,
    ) -> Result<(), Unread> {
        let id = astray["pull"].as_str().ok_or("no id of the PR")?;
        let known = || {
            let known = self.storage.order(order);
            known.map_err(|error| error.to_string())
        };
        let judged = known()?;
        // Put aside or closed, it is its owner's. What changes after this read moves the
        // order, which is read again before the call.
        let facts = self.storage.order_facts(order);
        let facts = facts.map_err(|error| error.to_string())?;
        let open = judged.as_ref().is_some_and(|now| now.closed_at.is_none());
        if !open || drive::suspended(&facts).is_some() {
            return Err(Unread::later("the order is closed or put aside".into()));
        }
        let found = self.ask(gh, TURNS, &["-f", &format!("node={id}")]).await?;
        let now = &found["data"]["node"];
        let turns = now["timelineItems"]["nodes"].as_array();
        let (Some(state), Some(draft), Some(head), Some(turns), true) = (
            now["state"].as_str(),
            now["isDraft"].as_bool(),
            now["headRefOid"].as_str(),
            turns,
            now["id"] == id,
        ) else {
            return Err("GitHub did not say how the PR stands".into());
        };
        // The order can have been handed over, put aside or closed while GitHub answered,
        // and Fleet paused: `ready` is then of before, and the next sweep judges again.
        // Nothing waits between here and the call.
        let paused = self.storage.paused().map_err(|error| error.to_string())?;
        if known()? != judged || paused || (self.stopping)() {
            return Err(Unread::later("the order moved meanwhile".into()));
        }
        let before = &astray["before"];
        let known = turns.iter().position(|turn| turn["id"] == *before);
        let since = known.map_or(&turns[..], |at| &turns[at + 1..]);
        let lost = known.is_none() && !before.is_null();
        let noted = |kind: &str, body: &Value| {
            let noted = self.note(order, kind, body);
            noted.map_err(|error| error.message().to_string())
        };
        let last = unsettled(&facts);
        let opening = last.is_some_and(|fact| fact.kind == OPENING);
        let asked = facts.iter().rev();
        let asked = asked.take_while(|fact| ![OPENING, ASTRAY].contains(&&*fact.kind));
        let asked = asked.into_iter().any(|fact| fact.kind == REDRAFT);
        // Who turned it says something only when it is not the login of Fleet.
        let us = &found["data"]["viewer"]["login"];
        let by = |turn: &Value| turn["actor"]["login"].clone();
        let other = |turn: &Value| us.is_string() && by(turn).is_string() && by(turn) != *us;
        let why = if state != "OPEN" {
            "it is closed"
        } else if ready == Some(head) && !draft {
            "it is ready at its new commit"
        } else if since.is_empty() && opening && draft {
            // Nothing came of the call, so far. A ready order makes it again.
            let young = last
                .and_then(|fact| parse_ms(&fact.observed_at))
                .is_some_and(|at| now_ms() - at < LATE_MS);
            if ready == Some(head) || young {
                return Err(Unread::later("GitHub did not open the PR".into()));
            }
            "GitHub did not open it"
        } else if since.is_empty() {
            return Err(Unread::later(
                "GitHub does not show yet that the PR left draft".into(),
            ));
        } else if draft {
            "it is a draft"
        } else if lost
            || since.len() > 1
            || since[0]["__typename"] != "ReadyForReviewEvent"
            || other(&since[0])
        {
            "its state was chosen since"
        } else {
            let told = self.ask(gh, DRAFT, &["-f", &format!("pull={id}")]).await;
            let back = told.as_ref().is_ok_and(|told| {
                let back = &told["data"]["convertPullRequestToDraft"]["pullRequest"];
                back["id"] == id && back["isDraft"] == true
            });
            if !back {
                // GitHub can have done it all the same: that draft is not its owner's choice.
                let refused = told
                    .as_ref()
                    .is_err_and(|unread| unread.wait.is_some() || denied(&unread.why));
                if !refused && !asked {
                    noted(REDRAFT, &json!({ "number": astray["number"] }))?;
                }
                told?;
                return Err("GitHub did not say that the PR is back in draft".into());
            }
            "Fleet put it back in draft"
        };
        if ready == Some(head) && state == "OPEN" && !draft {
            let body = json!({ "number": astray["number"], "head": head });
            noted(OPENED, &body)?;
        }
        let mut body = json!({ "number": astray["number"], "why": why });
        if state == "OPEN" && draft && !asked && !since.is_empty() {
            body["draft"] = json!(head);
        }
        noted(MENDED, &body)?;
        (self.log)(&format!(
            "orders: {order}: PR #{} was looked at again after Fleet opened it: {why}",
            astray["number"]
        ));
        Ok(())
    }

    /// Tells the owner of each order that waits for them, and takes it back
    /// once the order goes on.
    pub(super) fn tell(&self) -> CallResult<()> {
        let mut held = BTreeMap::new();
        let mut unread = BTreeSet::new();
        for order in self.storage.open_orders()? {
            // Nothing of an order put aside waits for its owner, read again or not.
            let facts = self.storage.order_facts(&order.id)?;
            if drive::suspended(&facts).is_some() {
                continue;
            }
            if let Some(fact) = astray(&facts) {
                let why = format!(
                    "PR #{} moved as Fleet took it out of draft, and is open at a commit that Fleet did not judge: Fleet puts it back in draft as soon as GitHub takes the call",
                    fact.body["number"]
                );
                held.insert(format!("{ORDER_SUBJECT}{}", order.id), (order, why));
                continue;
            }
            // What was told of a PR stands until the PR is read again.
            if self.stale(&order) {
                unread.insert(format!("{ORDER_SUBJECT}{}", order.id));
                continue;
            }
            if let Some(fact) = unsettled(&facts)
                && super::seen(&order)
                    .is_some_and(|pull| !pull.draft && fact.body["number"] == pull.number)
            {
                let why = format!(
                    "PR #{} is out of draft, and GitHub did not say whether that is what Fleet asked for: unless its commit is ready or someone else opened it, Fleet puts it back in draft as soon as GitHub takes the call",
                    fact.body["number"]
                );
                held.insert(format!("{ORDER_SUBJECT}{}", order.id), (order, why));
                continue;
            }
            // An order whose recipe cannot be read says so in `fleet order show`.
            if let Ok((judgement, _)) = self.judged(&order)
                && let Some(why) = judgement.hold
            {
                held.insert(format!("{ORDER_SUBJECT}{}", order.id), (order, why));
            }
        }
        let mut changes = EventChanges::default();
        for event in self.storage.open_events()? {
            if event.kind != EventKind::Thread
                || !event.subject.starts_with(ORDER_SUBJECT)
                || unread.contains(&event.subject)
            {
                continue;
            }
            let same = |(_, why): &(_, String)| event.text("error") == why.as_str();
            if held.get(&event.subject).is_some_and(same) {
                held.remove(&event.subject);
            } else {
                changes.closes.push((event.id, "Order goes on".into()));
            }
        }
        changes.events = held
            .into_iter()
            .map(|(subject, (order, why))| NewEvent {
                kind: EventKind::Thread,
                subject,
                body: json!({
                    "why": "order", "slug": order.slug, "project": order.project, "error": why,
                }),
                thread: None,
            })
            .collect();
        if !changes.closes.is_empty() || !changes.events.is_empty() {
            self.storage.apply_events(&changes, &iso_string(now_ms()))?;
        }
        Ok(())
    }
}
