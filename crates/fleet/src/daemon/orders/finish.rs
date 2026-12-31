//! The last steps of an order, which need no agent: Fleet brings the base in,
//! opens the PR for its owner's merge, and tells them when an order waits.

use super::judge::BASE;
use super::limits::Api;
use super::look::{Pull, Unread};
use super::{Orders, drive};
use crate::daemon::gh;
use crate::daemon::socket::CallResult;
use crate::daemon::threads::env_with_gh;
use crate::harness::run::{ReadCommandOptions, read_command};
use crate::storage::db::{EventChanges, EventKind, NewEvent, ORDER_SUBJECT, OrderPhase};
use crate::time::{iso_string, now_ms};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

const TIMEOUT_MS: u64 = 60_000;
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
        let (slug, number) = (format!("{owner}/{name}"), pull.number.to_string());
        let ready = order.phase == OrderPhase::Ready && pull.draft;
        let args = if judgement.missing() == [BASE] {
            let place = format!("repos/{slug}/pulls/{number}/update-branch");
            let head = format!("expected_head_sha={}", pull.head);
            vec![
                "api".into(),
                "-X".into(),
                "PUT".into(),
                "--hostname".into(),
                "github.com".into(),
                place,
                "-f".into(),
                head,
            ]
        } else if ready && judgement.missing().is_empty() {
            [
                "pr",
                "ready",
                &number,
                "--repo",
                &format!("github.com/{slug}"),
            ]
            .map(String::from)
            .to_vec()
        } else {
            return Ok(false);
        };
        // Once per commit: a base that conflicts is its agent's to merge, and a
        // PR put back in draft is its owner's choice.
        let step = (id.to_string(), ready);
        if let Some(known) = self.finished.borrow().get(&step)
            && known.of(&pull)
            && (known.done || !ready)
        {
            return Ok(!ready && known.shows_soon());
        }
        // The owner can have paused Fleet since the sweep began.
        if self.storage.paused()? || (self.stopping)() {
            return Ok(true);
        }
        let Some(binary) = self.gh.as_deref() else {
            return Ok(false);
        };
        // Another order can have met a limit since this one was read. `gh pr ready` goes
        // through GraphQL. A later sweep does it.
        let api = if ready { Api::Graph } else { Api::Rest };
        if self.limits.held(api).is_some() {
            return Ok(true);
        }
        let options = ReadCommandOptions {
            env: Some(env_with_gh()),
            ..ReadCommandOptions::default()
        };
        let ran = read_command(binary, &args, TIMEOUT_MS, Some(&options)).await;
        let done = ran.is_ok();
        if let Err(why) = &ran {
            let unread = Unread {
                wait: gh::limit(why, ""),
                ..why.clone().into()
            };
            self.met(api, &unread);
        }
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
            Err(why) if last.is_none_or(|last| last.done || last.head != pull.head) => {
                (self.log)(&format!(
                    "orders: {id}: `gh {}` failed: {why}",
                    args.join(" ")
                ));
            }
            Err(_) => {}
        }
        Ok(done)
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
