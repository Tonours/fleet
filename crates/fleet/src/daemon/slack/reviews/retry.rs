//! A review that ends without a verdict starts again by itself: the owner waits for a verdict and
//! has nothing to restart by hand.
use super::{
    PostedVerdict, Result, ReviewOrigin, Slack, SlackReview, SlackReviewExecutor, StorageError,
    ThreadState, Verdict, iso_string, parse_ms, review_link,
};
use crate::daemon::prs::Posted;
use crate::storage::db::SlackReviewRetry;
use serde_json::json;

const MINUTE_MS: i64 = 60_000;
/// The wait before each new attempt, from the failure of the one before.
const DELAYS_MS: [i64; 4] = [MINUTE_MS, 5 * MINUTE_MS, 30 * MINUTE_MS, 120 * MINUTE_MS];
/// The wait when an attempt could not even start, which does not count as one.
const UNREACHABLE_MS: i64 = 5 * MINUTE_MS;
/// How long after its request a review that cannot start is given up.
const GIVE_UP_MS: i64 = 72 * 60 * MINUTE_MS;

/// What a review that failed earlier does on this pass.
pub(super) enum Next {
    /// It waits for no other attempt.
    None,
    /// Its next attempt is not due, or could not start yet.
    Wait,
    /// Another discussion runs its request now.
    Moved,
    /// No other run is needed: its discussion resumed, or GitHub holds a verdict.
    Settle(Box<SlackReview>, Option<Posted>),
    /// No other attempt will come.
    GiveUp(Result),
}

impl Slack {
    /// Plans another attempt of a run that ended with `result` and no verdict;
    /// `false` when that result is final.
    pub(super) fn try_again_later(
        &self,
        run: &SlackReview,
        result: &Result,
    ) -> std::result::Result<bool, StorageError> {
        if run.own
            || run.executor != SlackReviewExecutor::Thread
            || self.stopped_by_owner(&run.thread)?
        {
            return Ok(false);
        }
        let attempts = self
            .storage
            .slack_review_retry(&run.thread)?
            .map_or(0, |retry| retry.attempt);
        let Some(delay) = usize::try_from(attempts)
            .ok()
            .and_then(|done| DELAYS_MS.get(done))
        else {
            return Ok(false);
        };
        let due = iso_string((self.now)() + delay);
        let text = serde_json::to_string(result).expect("serializable review result");
        // Withdrawn first: the messages it reacted to are cleaned with it.
        if !self
            .storage
            .withdraw_unposted_slack_review_result(&run.thread)?
            || !self
                .storage
                .schedule_slack_review_retry(&run.thread, &due, &text)?
        {
            return Ok(false);
        }
        (self.log)(&format!(
            "slack: review {} of {}#{} ended without a verdict ({}), attempt {} of {} at {due}",
            run.thread,
            run.repo,
            run.number,
            result.summary,
            attempts + 2,
            DELAYS_MS.len() + 1,
        ));
        Ok(true)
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
        if parse_ms(&due).is_some_and(|due| due > now) || crate::daemon::gh::paused() {
            return Ok(Next::Wait);
        }
        if self.storage.paused()? {
            return Ok(Next::Wait);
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
        let probe = SlackReview {
            head: head.clone(),
            ..run.clone()
        };
        match (self.actions.review_posted)(probe).await {
            Ok(Some(posted))
                if review_link(&posted.url, run)
                    && !(self.auto_verdict && posted.verdict == PostedVerdict::Commented) =>
            {
                return self.settle(run, &head, Some(posted));
            }
            Ok(_) => {}
            Err(error) => return self.postpone(run, &retry, &error),
        }
        if !activity.open {
            return self.give_up(run, &retry, Some("La PR est fermée ou mergée"));
        }
        let origin = ReviewOrigin {
            channel: run.channel.clone(),
            root_ts: run.root_ts.clone(),
            request_ts: run.request_ts.clone(),
            created_at: run.created_at.clone(),
            again: false,
            retry: Some(run.thread.clone()),
        };
        let params = json!({"repo": run.repo, "number": run.number});
        match (self.actions.review)(params, origin).await {
            Ok(started) => {
                let mut returns = self.source_returns.borrow_mut();
                if let Some(waiting) = returns.remove(&run.thread) {
                    returns
                        .entry(started.thread.clone())
                        .or_default()
                        .extend(waiting);
                }
                (self.log)(&format!(
                    "slack: review {} of {}#{} starts again in {}",
                    run.thread, run.repo, run.number, started.thread
                ));
                Ok(Next::Moved)
            }
            // The request moved before the start failed: its new discussion settles it.
            Err(_) if self.storage.slack_review(&run.thread)?.is_none() => Ok(Next::Moved),
            Err(error) => self.postpone(run, &retry, &error),
        }
    }

    fn settle(
        &self,
        run: &SlackReview,
        head: &str,
        posted: Option<Posted>,
    ) -> std::result::Result<Next, StorageError> {
        self.storage.end_slack_review_retry(&run.thread, head)?;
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
        let now = (self.now)();
        if parse_ms(&run.created_at).is_none_or(|asked| now - asked > GIVE_UP_MS) {
            return self.give_up(run, retry, Some(&format!("Relance impossible : {error}")));
        }
        self.storage
            .postpone_slack_review_retry(&run.thread, &iso_string(now + UNREACHABLE_MS))?;
        self.once(
            &format!("review-retry:{}", run.thread),
            &format!(
                "slack: review {} cannot start again yet: {error}",
                run.thread
            ),
        );
        Ok(Next::Wait)
    }

    fn give_up(
        &self,
        run: &SlackReview,
        retry: &SlackReviewRetry,
        reason: Option<&str>,
    ) -> std::result::Result<Next, StorageError> {
        self.storage
            .end_slack_review_retry(&run.thread, &run.head)?;
        let mut result = serde_json::from_str::<Result>(&retry.result)
            .unwrap_or_else(|_| Result::inconclusive("Je n'ai pas de verdict pour cette review"));
        if let Some(reason) = reason {
            result.verdict = Verdict::Inconclusive;
            result.summary = format!("{}\n{reason}", result.summary);
        }
        Ok(Next::GiveUp(result))
    }

    /// Resolved before its session ended, and not to free its name for another attempt.
    fn stopped_by_owner(&self, thread: &str) -> std::result::Result<bool, StorageError> {
        Ok(self.storage.thread(thread)?.is_some_and(|thread| {
            thread.state == ThreadState::Resolved
                && thread.done_at.is_none()
                && thread.resolve_reason.as_deref() != Some("superseded")
        }))
    }
}
