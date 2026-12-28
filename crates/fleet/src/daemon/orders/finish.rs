//! The last steps of an order, which need no agent: Fleet brings the base in,
//! opens the PR for its owner's merge, and tells them when an order waits.

use super::Orders;
use super::judge::BASE;
use crate::daemon::socket::CallResult;
use crate::daemon::threads::env_with_gh;
use crate::harness::run::{ReadCommandOptions, read_command};
use crate::storage::db::{EventChanges, EventKind, NewEvent, ORDER_SUBJECT, OrderPhase};
use crate::time::{iso_string, now_ms};
use serde_json::json;
use std::collections::BTreeMap;

const TIMEOUT_MS: u64 = 60_000;

impl Orders {
    /// Does what is left once the agent gave its part. Whether the order now
    /// waits for GitHub to show it.
    pub(super) async fn finish(&self, id: &str) -> CallResult<bool> {
        let Some(order) = self.storage.order(id)? else {
            return Ok(false);
        };
        let (judgement, pull) = self.judged(&order)?;
        let Some(pull) = pull.filter(|pull| pull.state == "OPEN" && judgement.hold.is_none())
        else {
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
                place,
                "-f".into(),
                head,
            ]
        } else if ready && judgement.missing().is_empty() {
            ["pr", "ready", &number, "--repo", &slug]
                .map(String::from)
                .to_vec()
        } else {
            return Ok(false);
        };
        // Once per commit: a base that conflicts is its agent's to merge, and a
        // PR put back in draft is its owner's choice.
        let known = self.finished.borrow().get(id).cloned();
        if let Some((_, done)) =
            known.filter(|(head, done)| *head == pull.head && (*done || !ready))
        {
            return Ok(done && !ready);
        }
        let Some(gh) = self.gh.as_deref() else {
            return Ok(false);
        };
        let options = ReadCommandOptions {
            env: Some(env_with_gh()),
            ..ReadCommandOptions::default()
        };
        let ran = read_command(gh, &args, TIMEOUT_MS, Some(&options)).await;
        let done = ran.is_ok();
        let last = self
            .finished
            .borrow_mut()
            .insert(id.into(), (pull.head.clone(), done));
        match ran {
            Ok(_) => {
                let what = if ready { "opened" } else { "update" };
                self.note(id, what, &json!({ "head": pull.head }))?;
            }
            Err(why) if last != Some((pull.head, false)) => {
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
        for order in self.storage.open_orders()? {
            // An order whose recipe cannot be read says so in `fleet order show`.
            if let Ok((judgement, _)) = self.judged(&order)
                && let Some(why) = judgement.hold
            {
                held.insert(format!("{ORDER_SUBJECT}{}", order.id), (order, why));
            }
        }
        let mut changes = EventChanges::default();
        for event in self.storage.open_events()? {
            if event.kind != EventKind::Thread || !event.subject.starts_with(ORDER_SUBJECT) {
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
