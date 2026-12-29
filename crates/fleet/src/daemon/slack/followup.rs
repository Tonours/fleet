//! A review that gave a verdict keeps following its PR until it is merged or closed: after a push
//! and 5 quiet minutes, the sweep starts the same review again, in the same Slack thread when it
//! has one. An approval holds for the head it read. An author reply starts one too, unless that
//! head has passed.
use super::{ReviewOrigin, Slack, reviews};
use crate::storage::db::{ReviewFollowup, StorageError};
use crate::time::iso_string;
use serde_json::json;

/// The `request_ts` of a follow-up run: it has no Slack message of its own.
pub(super) const RUN_PREFIX: &str = "followup-";
/// A push or a reply restarts this wait, so a series of pushes starts one run.
const QUIET_MS: i64 = 5 * 60_000;
/// A PR without a push or a reply for that long is read less often.
const IDLE_MS: i64 = 7 * 24 * 60 * 60_000;
const IDLE_READ_MS: i64 = 15 * 60_000;
/// Automatic runs in a row without a head that passes: each one is a full review.
const MAX_RUNS: i64 = 5;

pub(super) fn is_run(request_ts: &str) -> bool {
    request_ts.starts_with(RUN_PREFIX)
}

/// Whether a `request_ts` is a Slack message: a follow-up run has none, and a review whose
/// message asked again gave it up.
pub(super) fn is_message(request_ts: &str) -> bool {
    request_ts.starts_with(|first: char| first.is_ascii_digit())
}

/// Whether the owner asked for the review of this `request_ts`, from Slack, Desktop or a terminal.
pub(super) fn is_request(request_ts: &str) -> bool {
    is_message(request_ts) || request_ts.starts_with(super::reviews::LOCAL_PREFIX)
}

impl Slack {
    pub(super) async fn follow_reviews(&self) -> Result<(), StorageError> {
        // A request made in the terminal needs no Slack call.
        let slack = self.reaches_slack().await;
        let mut followups = self.storage.open_review_followups()?;
        let now = (self.now)();
        followups.retain(|followup| {
            let mut read = self.followup_reads.borrow_mut();
            let due = now - followup.last_event_at <= IDLE_MS
                || read
                    .get(&followup.id)
                    .is_none_or(|at| now - at >= IDLE_READ_MS);
            let kept = due && (slack || followup.channel.is_empty());
            if kept {
                read.insert(followup.id, now);
            }
            kept
        });
        for chunk in followups.chunks(4) {
            if self.stopped.get() || super::super::gh::paused() {
                break;
            }
            let reads = futures_util::future::join_all(
                chunk
                    .iter()
                    .map(|f| (self.actions.review_activity)(f.repo.clone(), f.number)),
            )
            .await;
            for (followup, activity) in chunk.iter().zip(reads) {
                if self.stopped.get() {
                    return Ok(());
                }
                if self.storage.followup_current(followup)? {
                    self.follow_review(followup, activity).await?;
                }
            }
        }
        Ok(())
    }

    async fn follow_review(
        &self,
        original: &ReviewFollowup,
        activity: Result<crate::daemon::prs::ReviewActivity, String>,
    ) -> Result<(), StorageError> {
        let mut followup = original.clone();
        let read_key = format!("review-followup:{}:read", followup.id);
        let start_key = format!("review-followup:{}:start", followup.id);
        let pr = format!("{}#{}", followup.repo, followup.number);
        let now = (self.now)();
        let activity = match activity {
            Ok(activity) => activity,
            Err(error) => {
                self.once(
                    &read_key,
                    &format!("slack: review follow-up {pr} cannot read the PR: {error}"),
                );
                return Ok(());
            }
        };
        self.forget(&read_key);
        if !activity.open {
            self.followup_reads.borrow_mut().remove(&followup.id);
            return self.close_followup(&followup, "merged or closed");
        }
        if activity.head != followup.head {
            followup.head = activity.head;
            followup.last_event_at = now;
        }
        if let Some(at) = activity.replied_at.filter(|at| *at > followup.replied_at) {
            followup.replied_at = at;
            followup.last_event_at = now;
        }
        let last = self.storage.slack_review(&followup.thread)?;
        let running = last.as_ref().is_some_and(|run| run.reaction == "pending");
        let passed = last.as_ref().is_some_and(|run| {
            activity
                .approved_by
                .iter()
                .any(|who| who.eq_ignore_ascii_case(&run.reviewer))
                || (!running && run.head == followup.head && reviews::has_passed(run))
        });
        if passed {
            // A thank-you on a head that passed asks for no other run.
            followup.verified_at = followup.verified_at.max(followup.replied_at);
            followup.runs = 0;
        }
        // Any review of the push answers a request without a Slack thread. A thread waits for its own.
        if followup.channel.is_empty()
            && followup.head != followup.verified_head
            && self.storage.followup_answered(&followup)?
        {
            followup.verified_head = followup.head.clone();
            followup.verified_at = now;
        }
        let changed = !passed
            && (followup.head != followup.verified_head
                || followup.replied_at > followup.verified_at);
        // A run started now would join a review that no session runs.
        let held = running
            || self
                .storage
                .slack_review_attempt_waits(&followup.repo, followup.number)?;
        if held || !changed || now - followup.last_event_at < QUIET_MS {
            if &followup != original {
                self.storage.save_review_followup(&followup)?;
            }
            return Ok(());
        }
        if followup.runs >= MAX_RUNS {
            (self.log)(&format!(
                "slack: review follow-up {pr} stopped after {MAX_RUNS} runs"
            ));
            return self.close_followup(&followup, "cap");
        }
        let origin = ReviewOrigin {
            channel: followup.channel.clone(),
            root_ts: followup.root_ts.clone(),
            request_ts: format!("{RUN_PREFIX}{}", crate::ids::uuid_v4()),
            created_at: iso_string(now),
            again: false,
            retry: None,
        };
        let params = json!({"repo": followup.repo, "number": followup.number});
        let started = match (self.actions.review)(params, origin).await {
            Ok(started) => started,
            Err(error) => {
                self.once(
                    &start_key,
                    &format!("slack: review follow-up {pr} did not start: {error}"),
                );
                if &followup != original {
                    self.storage.save_review_followup(&followup)?;
                }
                return Ok(());
            }
        };
        self.forget(&start_key);
        let Some(run) = self.storage.slack_review(&started.thread)? else {
            return self.close_followup(&followup, "watcher");
        };
        let previous = std::mem::replace(&mut followup.thread, run.thread);
        followup.verified_head = run.head;
        followup.verified_at = now;
        followup.runs += 1;
        self.storage.save_review_followup(&followup)?;
        self.show_on_previous_messages(&followup, &previous)
    }

    /// The new run shows its status on the request message and wherever the previous run did. One
    /// asked in the terminal posts no verdict, so those messages keep the one they got.
    fn show_on_previous_messages(
        &self,
        followup: &ReviewFollowup,
        previous: &str,
    ) -> Result<(), StorageError> {
        if followup.channel.is_empty() {
            return Ok(());
        }
        if followup.request_ts != followup.root_ts {
            self.storage.attach_slack_review_source(
                &followup.thread,
                &followup.channel,
                &followup.request_ts,
            )?;
        }
        for source in self.storage.slack_review_sources(previous)? {
            self.storage.attach_slack_review_source(
                &followup.thread,
                &source.channel,
                &source.ts,
            )?;
        }
        Ok(())
    }

    /// `watcher` as reason: the watcher route took the PR and stores no run to follow.
    fn close_followup(&self, followup: &ReviewFollowup, reason: &str) -> Result<(), StorageError> {
        self.storage.close_review_followup(
            &followup.channel,
            &followup.root_ts,
            &followup.repo,
            followup.number,
            reason,
        )?;
        Ok(())
    }
}
