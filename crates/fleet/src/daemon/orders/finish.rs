//! The last steps of an order, which need no agent: Fleet brings the base in,
//! opens the PR for its owner's merge, and tells them when an order waits.

use super::judge::BASE;
use super::look::{Pull, Unread};
use super::{Orders, drive, pending};
use crate::daemon::socket::CallResult;
use crate::storage::db::{
    EventChanges, EventKind, NewEvent, ORDER_SUBJECT, Order, OrderFact, OrderPhase, StorageError,
};
use crate::time::{iso_string, now_ms};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

const ID: &str = "query($owner:String!,$name:String!,$number:Int!){repository(owner:$owner,name:$name){pullRequest(number:$number){id headRefOid isDraft timelineItems(last:1,itemTypes:[READY_FOR_REVIEW_EVENT,CONVERT_TO_DRAFT_EVENT]){nodes{... on Node{id}}}}}}";
const OPEN: &str = "mutation($id:ID!){markPullRequestReadyForReview(input:{pullRequestId:$id}){pullRequest{id headRefOid isDraft}}}";
const DRAFT: &str = "mutation($pull:ID!){convertPullRequestToDraft(input:{pullRequestId:$pull}){pullRequest{id isDraft}}}";
const TURNS: &str = "query($node:ID!){node(id:$node){... on PullRequest{id state isDraft headRefOid timelineItems(last:2,itemTypes:[READY_FOR_REVIEW_EVENT,CONVERT_TO_DRAFT_EVENT]){nodes{__typename ... on Node{id}}}}}}";
/// A PR that moved as Fleet opened it, until it is known to be as it should again.
const ASTRAY: &str = "astray";
const MENDED: &str = "mended";
/// How long GitHub may take to show the commit an update made.
const SHOWN_IN: Duration = Duration::from_secs(600);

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

/// The PR that Fleet still has to put back in draft.
fn astray(facts: &[OrderFact]) -> Option<&OrderFact> {
    let mut known = facts.iter().rev();
    let last = known.find(|fact| [ASTRAY, MENDED].contains(&fact.kind.as_str()))?;
    (last.kind == ASTRAY).then_some(last)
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
        // Nothing else is done to a PR that is open where it should not be.
        if astray(&self.storage.order_facts(id)?).is_some() {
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
        if !ready && missing != [BASE] {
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
                let what = if ready { "opened" } else { "update" };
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
        let told = self.ask(gh, OPEN, &["-f", &format!("id={id}")]).await?;
        let opened = &told["data"]["markPullRequestReadyForReview"]["pullRequest"];
        if opened["id"] != id || opened["isDraft"] != false {
            return Err("GitHub did not say that the PR is out of draft".into());
        }
        // GitHub opens the PR at whatever commit it has by then, judged or not.
        if opened["headRefOid"] != *pull.head || !stands()? {
            let before = &found["timelineItems"]["nodes"][0]["id"];
            let body = json!({ "number": pull.number, "pull": id, "before": before });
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
            if let Err(unread) = self.put_back(&order.id, gh, &body, None).await {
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

    /// Tries again to put back in draft the PR that moved as Fleet opened it. What fails
    /// is tried at the next sweep.
    async fn mend(&self, id: &str) -> CallResult<()> {
        let facts = self.storage.order_facts(id)?;
        let (Some(fact), Some(order)) = (astray(&facts), self.storage.order(id)?) else {
            return Ok(());
        };
        let (judgement, pull) = self.judged_on(&order, &facts)?;
        let Some(gh) = self.gh.as_deref() else {
            return Ok(());
        };
        if self.storage.paused()? || (self.stopping)() {
            return Ok(());
        }
        // It can be ready at its new commit by now: it is right that it is open.
        let ready = order.phase == OrderPhase::Ready
            && judgement.missing().is_empty()
            && judgement.hold.is_none()
            && pending::kept(&facts).is_none();
        let ready = pull.filter(|pull| ready && fact.body["number"] == pull.number);
        let ready = ready.map(|pull| pull.head);
        // The owner is told of it until then.
        let _ = self.put_back(id, gh, &fact.body, ready.as_deref()).await;
        Ok(())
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
        let why = if state != "OPEN" {
            "it is closed"
        } else if draft {
            "it is a draft"
        } else if ready == Some(head) {
            "it is ready at its new commit"
        } else if since.is_empty() {
            return Err(Unread::later(
                "GitHub does not show yet that the PR left draft".into(),
            ));
        } else if lost || since.len() > 1 || since[0]["__typename"] != "ReadyForReviewEvent" {
            "its state was chosen since"
        } else {
            let told = self.ask(gh, DRAFT, &["-f", &format!("pull={id}")]).await?;
            let back = &told["data"]["convertPullRequestToDraft"]["pullRequest"];
            if back["id"] != id || back["isDraft"] != true {
                return Err("GitHub did not say that the PR is back in draft".into());
            }
            "Fleet put it back in draft"
        };
        let noted = |kind: &str, body: &Value| {
            let noted = self.note(order, kind, body);
            noted.map_err(|error| error.message().to_string())
        };
        if ready == Some(head) && state == "OPEN" && !draft {
            let body = json!({ "number": astray["number"], "head": head });
            noted("opened", &body)?;
        }
        noted(MENDED, &json!({ "number": astray["number"], "why": why }))?;
        (self.log)(&format!(
            "orders: {order}: PR #{} moved as Fleet opened it: {why}",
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
