//! A review that ends without a verdict starts again by itself: the owner waits for a verdict and
//! has nothing to restart by hand.
use super::{
    COMMENTED_DRAFT, Result, RetriedReview, ReviewOrigin, Slack, SlackReview, SlackReviewExecutor,
    StorageError, ThreadState, Verdict, iso_string, parse_ms,
};
use crate::daemon::prs::Posted;
use crate::storage::db::{FREED_FOR_RETRY, ReviewFollowup, SlackReviewRetry};
use serde_json::json;

const MINUTE_MS: i64 = 60_000;
/// The wait before each new attempt, from the failure of the one before.
const DELAYS_MS: [i64; 4] = [MINUTE_MS, 5 * MINUTE_MS, 30 * MINUTE_MS, 120 * MINUTE_MS];
/// The wait when an attempt could not even start, which does not count as one.
const UNREACHABLE_MS: i64 = 5 * MINUTE_MS;
/// How long after its request a review stops waiting for another attempt.
const GIVE_UP_MS: i64 = 72 * 60 * MINUTE_MS;

/// What follows a run that ended without a verdict.
pub(super) enum After {
    /// Another attempt is planned.
    Planned,
    /// It had all its attempts, or its request is too old.
    Exhausted,
    /// Its result stands: the owner stopped it, or it left for Slack.
    Final,
}

/// What a review that failed earlier does on this pass.
pub(super) enum Next {
    /// It waits for no other attempt.
    None,
    /// Its next attempt is not due, or could not start yet.
    Wait,
    /// Another discussion runs its request now.
    Moved,
    /// No other run is needed: its discussion resumed, GitHub holds a verdict, or another
    /// review answers it.
    Settle(Box<SlackReview>, Option<Posted>),
    /// No other attempt will come, for this reason.
    GiveUp(Result),
}

impl Slack {
    /// Plans another attempt of a run that ended with `result` and no verdict. A
    /// discussion that never got a session reviewed nothing, so it costs no attempt.
    pub(super) fn try_again_later(
        &self,
        run: &SlackReview,
        result: &Result,
    ) -> std::result::Result<After, StorageError> {
        if run.own
            || run.executor != SlackReviewExecutor::Thread
            || self.stopped_by_owner(&run.thread)?
        {
            return Ok(After::Final);
        }
        if self.asked_again(run)? {
            return Ok(After::Planned);
        }
        let now = (self.now)();
        if expired(run, now) {
            return Ok(After::Exhausted);
        }
        let launched = self.storage.thread(&run.thread)?.is_none_or(|thread| {
            thread.state != ThreadState::Failed
                || thread.session_id.is_some()
                || thread.done_at.is_some()
        });
        let attempts = self
            .storage
            .slack_review_retry(&run.thread)?
            .map_or(0, |retry| retry.attempt);
        let delay = if launched {
            let Some(delay) = usize::try_from(attempts)
                .ok()
                .and_then(|done| DELAYS_MS.get(done))
            else {
                return Ok(After::Exhausted);
            };
            *delay
        } else {
            let age = parse_ms(&run.created_at).map_or(0, |asked| now - asked);
            (age / 2).clamp(DELAYS_MS[0], DELAYS_MS[3])
        };
        let due = due_at(run, now + delay);
        let text = serde_json::to_string(result).expect("serializable review result");
        // Withdrawn first: the messages it reacted to are cleaned with it.
        if !self
            .storage
            .withdraw_unposted_slack_review_result(&run.thread)?
            || !self
                .storage
                .schedule_slack_review_retry(&run.thread, &due, &text, launched)?
        {
            return Ok(After::Final);
        }
        (self.log)(&format!(
            "slack: review {} of {}#{} ended without a verdict ({}), attempt {} of {} at {due}",
            run.thread,
            run.repo,
            run.number,
            result.summary,
            attempts + 1 + i64::from(launched),
            DELAYS_MS.len() + 1,
        ));
        Ok(After::Planned)
    }

    pub(super) async fn next_attempt(
        &self,
        run: &SlackReview,
    ) -> std::result::Result<Next, StorageError> {
        let Some((retry, due)) = self
            .storage
            .slack_review_retry(&run.thread)?
            .and_then(|retry| retry.due_at.clone().map(|due| (retry, due)))
        else {
            return Ok(Next::None);
        };
        if self.stopped_by_owner(&run.thread)? {
            return self.give_up(run, &retry, None);
        }
        let running = self.storage.thread(&run.thread)?.is_some_and(|thread| {
            !matches!(thread.state, ThreadState::Failed | ThreadState::Resolved)
        });
        if running {
            return self.settle(run, &run.head, None);
        }
        let now = (self.now)();
        if parse_ms(&due).is_some_and(|due| due > now) {
            return Ok(Next::Wait);
        }
        let paused = self.storage.paused()?;
        if paused || crate::daemon::gh::paused() {
            if !expired(run, now) {
                // Kept due: a wait nothing handles is told as a failure.
                self.storage
                    .postpone_slack_review_retry(&run.thread, &iso_string(now))?;
                return Ok(Next::Wait);
            }
            let reason = if paused {
                "Relance impossible : fleet est en pause"
            } else {
                "Relance impossible : GitHub ne répond pas"
            };
            return self.give_up(run, &retry, Some(reason));
        }
        let activity = match (self.actions.review_activity)(run.repo.clone(), run.number).await {
            Ok(activity) => activity,
            Err(error) => return self.postpone(run, &retry, &error),
        };
        let head = if activity.open {
            activity.head
        } else {
            run.head.clone()
        };
        // The run may have posted its verdict before it failed.
        let attempt = RetriedReview {
            run: SlackReview {
                head: head.clone(),
                ..run.clone()
            },
            auto_verdict: self.auto_verdict,
        };
        let posted = (self.actions.review_posted)(attempt.run.clone()).await;
        if self.asked_again(run)? {
            return Ok(Next::Wait);
        }
        match posted {
            Ok(Some(posted)) if attempt.answered_by(&posted) => {
                return self.settle(run, &head, Some(posted));
            }
            Ok(Some(posted)) if attempt.held_by_draft(&posted) => {
                return self.postpone(run, &retry, COMMENTED_DRAFT);
            }
            Ok(_) => {}
            Err(error) => return self.postpone(run, &retry, &error),
        }
        if !activity.open {
            return self.give_up(run, &retry, Some("La PR est fermée ou mergée"));
        }
        if expired(run, (self.now)()) {
            return self.postpone(run, &retry, "la demande a plus de trois jours");
        }
        match self.storage.later_slack_review(run, &head)? {
            Some(None) => {
                return self.postpone(run, &retry, "une autre review de la PR est en cours");
            }
            Some(Some(clean)) => {
                self.storage
                    .end_slack_review_retry(&run.thread, &head, Some(&clean))?;
                if let Some(current) = self.storage.slack_review(&run.thread)? {
                    return Ok(Next::Settle(Box::new(current), None));
                }
            }
            None => {}
        }
        let followup = self
            .storage
            .open_review_followups()?
            .into_iter()
            .find(|followup| followup.thread == run.thread);
        let origin = ReviewOrigin {
            channel: run.channel.clone(),
            root_ts: run.root_ts.clone(),
            request_ts: run.request_ts.clone(),
            created_at: run.created_at.clone(),
            again: false,
            retry: Some(attempt),
        };
        let params = json!({"repo": run.repo, "number": run.number});
        match (self.actions.review)(params, origin).await {
            Ok(started) => {
                self.move_source_returns(&run.thread, &started.thread);
                (self.log)(&format!(
                    "slack: review {} of {}#{} starts again in {}",
                    run.thread, run.repo, run.number, started.thread
                ));
                Ok(Next::Moved)
            }
            // The request moved before the start failed: its new discussion settles it.
            Err(_) if self.storage.slack_review(&run.thread)?.is_none() => {
                let moved = self
                    .storage
                    .slack_message_reviews(&run.channel, &run.request_ts)?
                    .into_iter()
                    .find(|review| {
                        review.request_ts == run.request_ts
                            && review.repo == run.repo
                            && review.number == run.number
                    });
                if let Some(moved) = moved {
                    self.move_source_returns(&run.thread, &moved.thread);
                    // Nothing was read: a push or a reply still waits for a follow-up run.
                    if let Some(followup) = followup {
                        self.storage.save_review_followup(&ReviewFollowup {
                            thread: moved.thread,
                            ..followup
                        })?;
                    }
                }
                Ok(Next::Moved)
            }
            Err(error) => self.postpone(run, &retry, &error),
        }
    }

    fn move_source_returns(&self, from: &str, to: &str) {
        let mut returns = self.source_returns.borrow_mut();
        if let Some(waiting) = returns.remove(from) {
            returns.entry(to.to_string()).or_default().extend(waiting);
        }
    }

    fn settle(
        &self,
        run: &SlackReview,
        head: &str,
        posted: Option<Posted>,
    ) -> std::result::Result<Next, StorageError> {
        self.storage
            .end_slack_review_retry(&run.thread, head, None)?;
        let current = SlackReview {
            head: head.to_string(),
            ..run.clone()
        };
        Ok(Next::Settle(Box::new(current), posted))
    }

    fn postpone(
        &self,
        run: &SlackReview,
        retry: &SlackReviewRetry,
        error: &str,
    ) -> std::result::Result<Next, StorageError> {
        if self.asked_again(run)? {
            return Ok(Next::Wait);
        }
        let now = (self.now)();
        if expired(run, now) {
            return self.give_up(run, retry, Some(&format!("Relance impossible : {error}")));
        }
        self.storage
            .postpone_slack_review_retry(&run.thread, &due_at(run, now + UNREACHABLE_MS))?;
        self.once(
            &format!("review-retry:{}", run.thread),
            &format!(
                "slack: review {} cannot start again yet: {error}",
                run.thread
            ),
        );
        Ok(Next::Wait)
    }

    /// The owner asked again while GitHub was read: that reading decides nothing.
    fn asked_again(&self, run: &SlackReview) -> std::result::Result<bool, StorageError> {
        Ok(self
            .storage
            .slack_review(&run.thread)?
            .is_none_or(|current| current.created_at != run.created_at))
    }

    fn give_up(
        &self,
        run: &SlackReview,
        retry: &SlackReviewRetry,
        reason: Option<&str>,
    ) -> std::result::Result<Next, StorageError> {
        let mut result = serde_json::from_str::<Result>(&retry.result)
            .unwrap_or_else(|_| Result::inconclusive("Je n'ai pas de verdict pour cette review"));
        if let Some(reason) = reason {
            result.verdict = Verdict::Inconclusive;
            result.summary = format!("{}\n{reason}", result.summary);
        }
        // Stored with the end of the wait: a stop between the two would forget
        // that this review is over.
        let text = serde_json::to_string(&result).expect("serializable review result");
        self.storage
            .end_slack_review_retry(&run.thread, &run.head, Some(&text))?;
        Ok(Next::GiveUp(result))
    }

    /// Resolved before its session ended, or with a reason: only the one that frees its
    /// name for another attempt is not a stop.
    fn stopped_by_owner(&self, thread: &str) -> std::result::Result<bool, StorageError> {
        Ok(self.storage.thread(thread)?.is_some_and(|thread| {
            thread.state == ThreadState::Resolved
                && thread
                    .resolve_reason
                    .map_or(thread.done_at.is_none(), |reason| reason != FREED_FOR_RETRY)
        }))
    }
}

/// No wait outlives the request: its end is told on time.
fn due_at(run: &SlackReview, at: i64) -> String {
    let limit = parse_ms(&run.created_at).map_or(at, |asked| asked + GIVE_UP_MS);
    iso_string(at.min(limit))
}

fn expired(run: &SlackReview, now: i64) -> bool {
    parse_ms(&run.created_at).is_none_or(|asked| now - asked >= GIVE_UP_MS)
}
