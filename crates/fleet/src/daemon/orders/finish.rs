//! The last steps of an order, which need no agent: Fleet brings the base in,
//! opens the PR for its owner's merge, and tells them when an order waits.

use super::judge::BASE;
use super::look::{Pull, Unread};
use super::{Orders, drive, pending};
use crate::daemon::socket::CallResult;
use crate::storage::db::{
    EventChanges, EventKind, NewEvent, ORDER_SUBJECT, Order, OrderPhase, StorageError,
};
use crate::time::{iso_string, now_ms};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

const ID: &str = "query($owner:String!,$name:String!,$number:Int!){repository(owner:$owner,name:$name){pullRequest(number:$number){id headRefOid isDraft}}}";
const OPEN: &str = "mutation($id:ID!){markPullRequestReadyForReview(input:{pullRequestId:$id}){pullRequest{id headRefOid isDraft}}}";
const DRAFT: &str =
    "mutation($pull:ID!){convertPullRequestToDraft(input:{pullRequestId:$pull}){pullRequest{id}}}";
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
            self.ask(gh, DRAFT, &["-f", &format!("pull={id}")])
                .await
                .inspect_err(|unread| {
                    let why = unread.said();
                    (self.log)(&format!(
                        "orders: {}: PR #{} moved as Fleet opened it, and is not back in draft: {why}",
                        order.id, pull.number
                    ));
                })?;
            return Err(moved());
        }
        Ok(())
    }

    /// Tells the owner of each order that waits for them, and takes it back
    /// once the order goes on.
    pub(super) fn tell(&self) -> CallResult<()> {
        let mut held = BTreeMap::new();
        let mut unread = BTreeSet::new();
        for order in self.storage.open_orders()? {
            // Nothing of an order put aside waits for its owner, read again or not.
            if drive::suspended(&self.storage.order_facts(&order.id)?).is_some() {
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
