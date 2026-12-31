use super::blocks::{escaped, plain};
use super::followup;
use super::writer::Reaction;
use super::{Request, Slack};
use crate::daemon::prs::{Approval, Posted, PostedVerdict, ReviewActivity};
use crate::daemon::threads::{read_report, report_path};
use crate::storage::db::{
    SlackInboxKind, SlackKind, SlackReview, SlackReviewExecutor, StorageError, ThreadState,
};
use crate::time::{iso_string, parse_ms};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::rc::Rc;

mod retry;

use retry::{After, Next};

const PREFIX: &str = "fleet-review-result: ";
const VERIFY_MS: i64 = 10 * 60_000;
pub(crate) const DIAGNOSTIC: &str = "diagnostic";
const PUBLIC_ERROR: &str = "Une erreur est survenue pendant la review";
const POSTED: &str = "Des retours sont postés sur la PR";
const POSTED_APPROVAL: &str = "La PR est approuvée sur GitHub";
const COMMENTED_DRAFT: &str = "la PR commentée est repassée en brouillon";
const FOLLOWUP_DONE: &str =
    "\nToutes les corrections sont vérifiées. Je relis si la PR bouge avant sa fusion.";
const FOLLOWUP_CLEAN: &str = "\nJe relis si la PR bouge avant sa fusion.";

/// A review that ended without a verdict and starts again.
pub struct RetriedReview {
    /// Its head is the commit on which GitHub was seen to hold no verdict: only that one starts.
    pub run: SlackReview,
    pub auto_verdict: bool,
}

impl RetriedReview {
    /// Whether `posted`, read on GitHub, ends this review with no other run.
    pub(super) fn answered_by(&self, posted: &Posted) -> bool {
        review_link(&posted.url, &self.run)
            && match posted.verdict {
                PostedVerdict::Approved | PostedVerdict::ChangesRequested => true,
                PostedVerdict::Commented | PostedVerdict::CommentedBefore => !self.auto_verdict,
                PostedVerdict::CommentedOnDraft => false,
            }
    }

    /// Whether a new run would post again the comments `posted` holds, on a PR that is a draft now.
    pub(super) fn held_by_draft(&self, posted: &Posted) -> bool {
        review_link(&posted.url, &self.run)
            && !self.auto_verdict
            && posted.verdict == PostedVerdict::CommentedOnDraft
    }

    /// Refuses a start when a push or an answer came since: the next pass reads GitHub again.
    pub fn check(&self, head: &str, posted: Option<&Posted>) -> std::result::Result<(), String> {
        if self.run.head != head {
            Err("la PR a changé pendant la relance".into())
        } else if posted.is_some_and(|posted| self.answered_by(posted)) {
            Err("un verdict vient d'arriver sur la PR".into())
        } else if posted.is_some_and(|posted| self.held_by_draft(posted)) {
            Err(COMMENTED_DRAFT.into())
        } else {
            Ok(())
        }
    }
}

pub struct ReviewOrigin {
    pub channel: String,
    pub root_ts: String,
    pub request_ts: String,
    pub created_at: String,
    /// The message may already have a review of this PR, which this one replaces.
    pub again: bool,
    /// The review whose request this one takes over.
    pub retry: Option<RetriedReview>,
}

/// The `request_ts` of a review asked outside Slack.
pub(super) const LOCAL_PREFIX: &str = "local-";

impl ReviewOrigin {
    /// A request made outside Slack: no channel, and a timestamp of its own so
    /// that the `(channel, request_ts)` key stays unique.
    pub fn local(created_at: String) -> Self {
        let request_ts = format!("{LOCAL_PREFIX}{}", crate::ids::uuid_v4());
        Self {
            channel: String::new(),
            root_ts: request_ts.clone(),
            request_ts,
            created_at,
            again: false,
            retry: None,
        }
    }

    /// Whether the owner asked for this review, rather than a follow-up starting it by itself.
    pub fn asked(&self) -> bool {
        !followup::is_run(&self.request_ts)
    }
}

pub struct ReviewStarted {
    pub label: String,
    pub thread: String,
}

pub type ReviewStartFn = Rc<
    dyn Fn(
        Value,
        ReviewOrigin,
    ) -> Pin<Box<dyn Future<Output = std::result::Result<ReviewStarted, String>>>>,
>;
pub type ReviewApprovalFn =
    Rc<dyn Fn(SlackReview) -> Pin<Box<dyn Future<Output = std::result::Result<Approval, String>>>>>;
pub type ReviewPostedFn = Rc<
    dyn Fn(
        SlackReview,
    ) -> Pin<Box<dyn Future<Output = std::result::Result<Option<Posted>, String>>>>,
>;

pub type ReviewActivityFn = Rc<
    dyn Fn(
        String,
        i64,
    ) -> Pin<Box<dyn Future<Output = std::result::Result<ReviewActivity, String>>>>,
>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
enum Verdict {
    Approved,
    ChangesRequested,
    Commented,
    /// No finding, and no approval either: the owner approves.
    Clean,
    Inconclusive,
    Failed,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Result {
    verdict: Verdict,
    summary: String,
    review_url: Option<String>,
}

const APPROVED_REACTION: &str = "white_check_mark";
const CLEAN_REACTION: &str = "ok_hand";
const FEEDBACK_REACTION: &str = "table_tennis_paddle_and_ball";
const INCONCLUSIVE_REACTION: &str = "warning";
const FAILED_REACTION: &str = "x";
const VERDICT_REACTIONS: [&str; 5] = [
    APPROVED_REACTION,
    CLEAN_REACTION,
    FEEDBACK_REACTION,
    INCONCLUSIVE_REACTION,
    FAILED_REACTION,
];

impl Result {
    fn is_error(&self) -> bool {
        matches!(self.verdict, Verdict::Inconclusive | Verdict::Failed)
    }

    fn inconclusive(summary: &str) -> Self {
        Self {
            verdict: Verdict::Inconclusive,
            summary: summary.to_string(),
            review_url: None,
        }
    }
}

fn pr_url(run: &SlackReview) -> String {
    format!("https://github.com/{}/pull/{}", run.repo, run.number)
}

/// The stored verdict of a run is an approval or a review with nothing to report.
pub(super) fn has_passed(run: &SlackReview) -> bool {
    run.result
        .as_deref()
        .and_then(|text| serde_json::from_str::<Result>(text).ok())
        .is_some_and(|result| matches!(result.verdict, Verdict::Approved | Verdict::Clean))
}

fn review_link(link: &str, run: &SlackReview) -> bool {
    let prefix = pr_url(run);
    link.rsplit_once("#pullrequestreview-")
        .is_some_and(|(path, id)| {
            path.eq_ignore_ascii_case(&prefix)
                && !id.is_empty()
                && id.bytes().all(|c| c.is_ascii_digit())
        })
}

fn parse_report(text: &str, run: &SlackReview) -> Option<Result> {
    let mut lines = text
        .lines()
        .rev()
        .map(str::trim)
        .filter(|line| !line.is_empty());
    let last = lines.next()?;
    let line = if last == "```" {
        let line = lines.next()?;
        if !matches!(lines.next()?, "```" | "```json" | "```text") {
            return None;
        }
        line
    } else {
        last
    };
    let line = line
        .strip_prefix('`')
        .and_then(|line| line.strip_suffix('`'))
        .unwrap_or(line);
    let mut result: Result = serde_json::from_str(line.strip_prefix(PREFIX)?).ok()?;
    if result.verdict == Verdict::Failed {
        return None;
    }
    if result.summary.trim().is_empty()
        || result
            .review_url
            .as_deref()
            .is_some_and(|link| link.len() > 512 || !review_link(link, run))
    {
        return None;
    }
    result.summary = result.summary.trim().chars().take(1000).collect();
    Some(result)
}

// A single handoff is live until the writer settles it. A retry must fetch
// fresh GitHub evidence, including after a rate limit or an uncertain send.
pub(super) struct Prepared {
    thread: String,
    original: String,
    result: Result,
    source: SourceProof,
}

/// What GitHub says of a finished review, with the link of the review it holds.
enum Reading {
    Held(Result, Option<String>),
    /// Nothing decides yet: a relaunched discussion has no report.
    Gone,
    /// GitHub could not be read while its decision matters.
    Unread,
}

enum SourceProof {
    Deferred,
    Checked(Option<String>),
}

impl SourceProof {
    // A shortcut may have joined while the writer was busy. Leave its
    // response URL in place until the next sweep can fetch proof for it.
    fn consume(
        self,
        item: &str,
        pending: &mut std::collections::HashMap<String, Vec<super::shortcut::SourceReturn>>,
    ) -> Option<(Option<String>, Vec<super::shortcut::SourceReturn>)> {
        let link = match self {
            Self::Deferred if pending.contains_key(item) => return None,
            Self::Deferred => None,
            Self::Checked(link) => link,
        };
        Some((link, pending.remove(item).unwrap_or_default()))
    }
}

impl Slack {
    pub(super) async fn run_reviews(&self) {
        while !self.stopped.get() {
            let next = self.reviews.borrow_mut().pop_front();
            let Some(request) = next else {
                self.review_wake.notified().await;
                continue;
            };
            self.reviewing.set(true);
            let result = match &request {
                Request::FollowReviews => self.follow_reviews().await,
                Request::Review { thread } => self.stage_review(thread).await,
                Request::Ticket { thread } => self.stage_ticket(thread).await,
                _ => unreachable!("only review work enters this queue"),
            };
            if let Err(error) = result {
                self.fatal(&error);
            }
            if let Some(key) = request.key() {
                self.pending.borrow_mut().remove(&key);
            }
            self.reviewing.set(false);
        }
    }

    async fn stage_review(&self, item: &str) -> std::result::Result<(), StorageError> {
        // What an earlier pass prepared and could not send is read again here.
        *self.prepared.borrow_mut() = None;
        let Some(mut run) = self.storage.slack_review(item)? else {
            return Ok(());
        };
        if run.reaction != "pending" {
            return Ok(());
        }
        if self
            .storage
            .slack_post_of(SlackKind::Review, item, "")?
            .is_some()
        {
            return self.deliver_review(item).await;
        }
        let mut found = None;
        let mut last_error = None;
        match self.next_attempt(&run).await? {
            Next::None => {}
            Next::Wait => return self.deliver_review(item).await,
            Next::Moved => return Ok(()),
            Next::Settle(current, posted) => {
                run = *current;
                found = posted;
            }
            Next::GiveUp(result) => last_error = Some(result),
        }
        let stored = match run.result.as_deref().map(serde_json::from_str::<Result>) {
            Some(Err(_)) => return Ok(()),
            Some(Ok(result)) => Some(result),
            None => None,
        };
        // An uncertain approval may already have reached Slack. Reconcile
        // it before asking GitHub again. Other verdicts can be prepared
        // now and used only if reconciliation proves the send absent.
        if stored
            .as_ref()
            .is_some_and(|result| result.verdict == Verdict::Approved)
            && self
                .storage
                .slack_sending(SlackKind::Review, item, "")?
                .is_some()
        {
            return self.deliver_review(item).await;
        }
        // The verdict and its link come from one reading. A stored error is
        // final: its reaction may already show.
        let mut unfinished = None;
        let (mut result, link) = match last_error.or(stored) {
            Some(result) if result.is_error() => (result, None),
            stored => {
                let reported = self.completed_review(&run).await?;
                if reported.is_none() && stored.is_none() {
                    return self.deliver_review(item).await;
                }
                unfinished = Some(reported.clone().filter(Result::is_error));
                match self
                    .posted_instead(&run, reported, stored.clone(), found)
                    .await
                {
                    Reading::Held(result, link) => (result, link),
                    Reading::Gone => return self.withdraw_result(item).await,
                    Reading::Unread => match self.unconfirmed(&run)? {
                        Some(expired) => (expired, None),
                        None => return self.withdraw_result(item).await,
                    },
                }
            }
        };
        result = match self.verify_result(&run, result).await? {
            Some(result) => result,
            None => return self.withdraw_result(item).await,
        };
        // Under auto-verdict a finished run approves or requests changes: the
        // comment a failed one left is no verdict.
        if let Some(failure) = unfinished {
            let no_verdict =
                failure.filter(|_| self.auto_verdict && result.verdict == Verdict::Commented);
            if result.is_error() || no_verdict.is_some() {
                let ended = no_verdict.as_ref().unwrap_or(&result);
                match (self.try_again_later(&run, ended)?, no_verdict) {
                    (After::Planned, _) => return self.deliver_review(item).await,
                    (After::Exhausted, Some(failure)) => result = failure,
                    _ => {}
                }
            }
        }
        if !result.is_error() {
            self.storage.end_slack_review_verification(item)?;
        }
        // Only a confirmed approval is stored: another review sharing the
        // message reads this result to choose its reaction.
        let text = serde_json::to_string(&result).expect("serializable review result");
        if run.result.is_none() {
            self.storage.set_slack_review_result(item, &text)?;
        } else {
            self.storage
                .update_unposted_slack_review_result(item, &text)?;
        }
        let Some(original) = self.storage.slack_review(item)?.and_then(|run| run.result) else {
            return Ok(());
        };
        self.expire_source_returns();
        let source = if result.is_error() || run.own {
            SourceProof::Checked(None)
        } else if result.verdict == Verdict::Approved {
            SourceProof::Checked(result.review_url.clone())
        } else if result.verdict == Verdict::Clean {
            // A clean review posts nothing on GitHub: the PR itself is the link.
            SourceProof::Checked(Some(pr_url(&run)))
        } else if link.is_some() || self.source_returns.borrow().contains_key(item) {
            SourceProof::Checked(link)
        } else {
            SourceProof::Deferred
        };
        *self.prepared.borrow_mut() = Some(Prepared {
            thread: item.into(),
            original,
            result,
            source,
        });
        self.deliver_review(item).await
    }

    /// GitHub does not show the stored verdict now and nothing replaces it yet: it
    /// is read again before anything is announced. A reply Slack never confirmed is
    /// looked for first, since it settles the review if it left.
    async fn withdraw_result(&self, item: &str) -> std::result::Result<(), StorageError> {
        self.storage.withdraw_unposted_slack_review_result(item)?;
        self.deliver_review(item).await?;
        self.storage.withdraw_unposted_slack_review_result(item)?;
        Ok(())
    }

    async fn deliver_review(&self, item: &str) -> std::result::Result<(), StorageError> {
        if !self.stopped.get() {
            self.queue.borrow_mut().push_back(Request::Review {
                thread: item.into(),
            });
            self.wake.notify_one();
            // The follow-up sweep must see the preceding review's settlement.
            self.review_done.notified().await;
        }
        Ok(())
    }

    async fn completed_review(
        &self,
        run: &SlackReview,
    ) -> std::result::Result<Option<Result>, StorageError> {
        if run.executor == SlackReviewExecutor::Watcher {
            return Ok(Some(Result::inconclusive("pr-review-watch retired")));
        }
        let Some(thread) = self.storage.thread(&run.thread)? else {
            return Ok(Some(Result::inconclusive(
                "Je ne retrouve plus la review, je n'ai pas de verdict",
            )));
        };
        if thread.state == ThreadState::Failed {
            return Ok(Some(Result {
                verdict: Verdict::Failed,
                summary: "La review a planté, je n'ai pas de verdict".to_string(),
                review_url: None,
            }));
        }
        if thread.state != ThreadState::Resolved {
            return Ok(None);
        }
        if thread.done_at.is_none() {
            return Ok(Some(Result::inconclusive(
                "La review a été arrêtée avant la fin, je n'ai pas de verdict",
            )));
        }
        let project = Path::new(&thread.dir).parent().and_then(Path::parent);
        // A verdict read on a later commit does not make this report about it.
        let stale = self
            .storage
            .slack_review_retry(&run.thread)?
            .is_some_and(|retry| retry.stale_report);
        let report = project
            .filter(|_| !stale)
            .and_then(|project| project.to_str())
            .map(|project| report_path(project, &thread.id, &thread.slug));
        let result = report
            .as_deref()
            .and_then(|path| read_report(path).ok().flatten())
            .and_then(|text| parse_report(&text, run))
            .unwrap_or_else(|| {
                Result::inconclusive(
                    "Je n'ai pas de verdict fiable pour cette review, il faut checker le résultat sur GitHub",
                )
            });
        Ok(Some(result))
    }

    /// GitHub holds the verdict: the report only words it, and stands alone
    /// when the account neither approved nor requested changes. `stored` is the
    /// verdict an earlier attempt settled. A decision only an earlier reading
    /// showed is never announced without a new one.
    async fn posted_instead(
        &self,
        run: &SlackReview,
        reported: Option<Result>,
        stored: Option<Result>,
        found: Option<Posted>,
    ) -> Reading {
        let Some(result) = reported.clone().or(stored.clone()) else {
            return Reading::Gone;
        };
        if run.executor != SlackReviewExecutor::Thread || run.own && !result.is_error() {
            return Reading::Held(stored.unwrap_or(result), None);
        }
        let decision = |result: &Result| {
            matches!(
                result.verdict,
                Verdict::Approved | Verdict::ChangesRequested
            )
        };
        let undecided = || {
            reported
                .clone()
                .filter(|result| !result.is_error())
                .or(stored.clone().filter(|result| !decision(result)))
        };
        let unposted = || {
            undecided()
                .or(reported.clone())
                .map_or(Reading::Gone, |result| Reading::Held(result, None))
        };
        let posted = match found {
            Some(posted) => Ok(Some(posted)),
            None => (self.actions.review_posted)(run.clone()).await,
        };
        match posted {
            Ok(Some(Posted { url, verdict })) if review_link(&url, run) => {
                let proof = (verdict != PostedVerdict::CommentedBefore).then(|| url.clone());
                let (verdict, summary) = match verdict {
                    PostedVerdict::Approved => (Verdict::Approved, POSTED_APPROVAL),
                    PostedVerdict::ChangesRequested => (Verdict::ChangesRequested, POSTED),
                    PostedVerdict::Commented | PostedVerdict::CommentedBefore => {
                        match undecided() {
                            Some(result) => return Reading::Held(result, proof),
                            None => (Verdict::Commented, POSTED),
                        }
                    }
                    PostedVerdict::CommentedOnDraft => return unposted(),
                };
                if result.verdict == verdict {
                    let result = Result {
                        review_url: proof.clone(),
                        ..result
                    };
                    return Reading::Held(result, proof);
                }
                (self.log)(&format!(
                    "slack: review {} reported {:?} but GitHub holds {verdict:?} at {url}",
                    run.thread, result.verdict
                ));
                let result = Result {
                    verdict,
                    summary: summary.to_string(),
                    review_url: proof.clone(),
                };
                Reading::Held(result, proof)
            }
            Ok(_) => unposted(),
            Err(error) => {
                (self.log)(&format!(
                    "slack: review {} posted review lookup failed: {error}",
                    run.thread
                ));
                // The report must not replace what GitHub decided, and an older
                // reading must not stand for the one that failed.
                let read_before = stored.as_ref().is_some_and(|stored| {
                    decision(stored) && (reported.is_none() || stored.verdict != result.verdict)
                });
                if !run.own && (run.verify_started_at.is_some() || read_before) {
                    return Reading::Unread;
                }
                // Same verdict: the report's own link, not the one an earlier reading gave.
                let stored = stored.filter(|stored| stored.verdict != result.verdict);
                Reading::Held(stored.unwrap_or(result), None)
            }
        }
    }

    async fn verify_result(
        &self,
        run: &SlackReview,
        mut result: Result,
    ) -> std::result::Result<Option<Result>, StorageError> {
        if result.verdict != Verdict::Approved {
            return Ok(Some(result));
        }
        if run.own {
            return Ok(Some(Result::inconclusive(
                "C'est ta PR, je ne peux pas l'approve avec ton compte",
            )));
        }
        // Legacy pr-review-watch rows only persisted `Approved` after GitHub
        // approval was already confirmed on `run.head`; deliver that saved
        // verdict directly on upgrade even if a newer commit has since landed.
        if run.executor == SlackReviewExecutor::Watcher {
            return Ok(Some(result));
        }
        match (self.actions.review_approval)(run.clone()).await {
            Ok(Approval::Confirmed(url)) if review_link(&url, run) => {
                result.review_url = Some(url);
                Ok(Some(result))
            }
            Ok(Approval::Moved) => Ok(Some(Result::inconclusive(
                "La PR a changé depuis la review ; ce commit n’est pas approuvé.",
            ))),
            _ => self.unconfirmed(run),
        }
    }

    /// Starts or continues the wait for a verdict GitHub does not confirm:
    /// nothing until `VERIFY_MS`, then the result that ends it.
    fn unconfirmed(&self, run: &SlackReview) -> std::result::Result<Option<Result>, StorageError> {
        let now = (self.now)();
        self.storage
            .begin_slack_review_verification(&run.thread, &iso_string(now))?;
        let since = match run.verify_started_at.as_deref() {
            Some(started) => parse_ms(started).unwrap_or(now - VERIFY_MS),
            None => now,
        };
        if now.saturating_sub(since) < VERIFY_MS {
            self.once(
                &format!("review-verify:{}", run.thread),
                "slack: review verdict not confirmed on GitHub yet; retrying on the next sweep",
            );
            return Ok(None);
        }
        Ok(Some(Result::inconclusive(
            "Je n'arrive pas à confirmer le verdict sur GitHub après 10 min, il faut checker la PR",
        )))
    }

    pub(super) async fn prepare_review_post(
        &self,
        item: &str,
    ) -> std::result::Result<bool, StorageError> {
        let Some(run) = self.storage.slack_review(item)? else {
            return Ok(false);
        };
        let Some(Prepared {
            mut result, source, ..
        }) = self
            .prepared
            .borrow_mut()
            .take_if(|p| p.thread == item && run.result.as_ref() == Some(&p.original))
        else {
            return Ok(false);
        };
        self.expire_source_returns();
        let Some((source_link, returns)) =
            source.consume(item, &mut self.source_returns.borrow_mut())
        else {
            return Ok(false);
        };
        if let Some(link) =
            source_link.filter(|url| result.verdict == Verdict::Clean || review_link(url, &run))
        {
            let status = match result.verdict {
                Verdict::Approved => "Approved",
                Verdict::ChangesRequested => "Des retours restent à corriger",
                Verdict::Clean => "Rien à signaler, pas d'approval",
                Verdict::Commented if run.own => "Review terminée, sans auto-approval",
                _ => "Review terminée, des commentaires à lire",
            };
            let text = format!(
                "{status} · commit {} · {link}",
                &run.head[..run.head.len().min(7)]
            );
            let mut sent = false;
            for target in returns {
                if target.expires_at <= (self.now)() {
                    continue;
                }
                sent |= self.api.respond(&target.response, &json!({"response_type":"in_channel","replace_original":false,"text":text,"unfurl_links":false,"unfurl_media":false})).await.is_ok();
            }
            if sent && self.dm_channel().await?.as_deref() == Some(run.channel.as_str()) {
                result.summary = "Verdict publié dans la conversation d'origine".into();
            }
        }
        self.storage.update_unposted_slack_review_result(
            item,
            &serde_json::to_string(&result).expect("serializable review result"),
        )
    }

    pub(super) fn review_message(
        &self,
        item: &str,
        generation: &str,
    ) -> std::result::Result<Option<Value>, StorageError> {
        let Some(run) = self.storage.slack_review(item)? else {
            return Ok(None);
        };
        let Some(mut result) = run
            .result
            .as_deref()
            .and_then(|text| serde_json::from_str::<Result>(text).ok())
        else {
            return Ok(None);
        };
        if generation == DIAGNOSTIC {
            if !result.is_error() {
                return Ok(None);
            }
            let error = self.storage.thread(item)?.and_then(|thread| thread.error);
            let detail = error
                .filter(|error| !error.trim().is_empty())
                .map(|error| format!("\n{}", error.chars().take(1000).collect::<String>()))
                .unwrap_or_default();
            let text = format!(
                "Erreur de review sur {}#{}\n{}{detail}\nhttps://github.com/{}/pull/{} · commit {}",
                run.repo,
                run.number,
                result.summary,
                run.repo,
                run.number,
                &run.head[..run.head.len().min(7)],
            );
            return Ok(Some(json!({"text": escaped(&text), "blocks": [
                {"type":"section","text":plain(&text)}
            ]})));
        }
        if !generation.is_empty() {
            return Ok(None);
        }
        if result.is_error() {
            if !run.channel.starts_with('D') {
                return Ok(None);
            }
            let Some((lead, label)) = self.pr_lead(&run, PUBLIC_ERROR)? else {
                return Ok(Some(json!({"text": PUBLIC_ERROR, "blocks": [
                    {"type":"section","text":plain(PUBLIC_ERROR)}
                ]})));
            };
            return Ok(Some(json!({"text": escaped(&label), "blocks": [
                {"type":"section","text":{"type":"mrkdwn","text":lead}}
            ]})));
        }
        if followup::is_run(&run.request_ts) {
            match result.verdict {
                Verdict::Approved => result.summary.push_str(FOLLOWUP_DONE),
                Verdict::Clean => result.summary.push_str(FOLLOWUP_CLEAN),
                _ => {}
            }
        }
        let lead = match result.verdict {
            Verdict::Approved => "approved",
            Verdict::ChangesRequested => "à corriger",
            Verdict::Clean => "clean",
            Verdict::Commented if run.own => "ta PR",
            _ => "commenté",
        };
        let status = match result.verdict {
            Verdict::Approved => "approved",
            Verdict::ChangesRequested => "à corriger",
            Verdict::Clean => "rien à signaler, pas d'approval",
            Verdict::Commented if run.own => "ta PR, approval non publiée",
            Verdict::Commented if run.executor == SlackReviewExecutor::Watcher => {
                "retours publiés, approval non confirmée"
            }
            Verdict::Commented => "commentaires non bloquants",
            Verdict::Inconclusive | Verdict::Failed => return Ok(None),
        };
        let reference = result.review_url.unwrap_or_else(|| pr_url(&run));
        let context = format!(
            "{status} · commit {} · {reference}",
            &run.head[..run.head.len().min(7)],
        );
        let Some((link, label)) = self.pr_lead(&run, &format!("C'est {lead}"))? else {
            let text = format!("{}\n{context}", result.summary);
            return Ok(Some(json!({"text": escaped(&text), "blocks": [
                {"type":"section","text":plain(&result.summary)},
                {"type":"context","elements":[plain(&context)]}
            ]})));
        };
        let text = format!("{label}\n{}\n{context}", result.summary);
        Ok(Some(json!({"text": escaped(&text), "blocks": [
            {"type":"section","text":{"type":"mrkdwn","text":link}},
            {"type":"section","text":plain(&result.summary)},
            {"type":"context","elements":[plain(&context)]}
        ]})))
    }

    /// The line that opens a reply when its request covered several PRs: the PR
    /// link as Slack markup, and the same line as plain text.
    fn pr_lead(
        &self,
        run: &SlackReview,
        phrase: &str,
    ) -> std::result::Result<Option<(String, String)>, StorageError> {
        let request = if followup::is_message(&run.request_ts) {
            &run.request_ts
        } else {
            &run.root_ts
        };
        if self
            .storage
            .slack_message_reviews(&run.channel, request)?
            .len()
            < 2
        {
            return Ok(None);
        }
        let short = format!("github.com/{}/pull/{}", run.repo, run.number);
        Ok(Some((
            format!("<https://{short}|{short}> {phrase}"),
            format!("{short} {phrase}"),
        )))
    }

    /// The reaction a message shows for the reviews it carries: `None` when it
    /// is not carrying `item` any more, `Some(None)` while one is pending. A
    /// verdict whose reply was never tried, or that waits for GitHub, may still
    /// change, so it counts as pending: the last review delivered sets the
    /// reaction.
    fn message_reaction(
        &self,
        item: &str,
        channel: &str,
        ts: &str,
    ) -> std::result::Result<Option<Option<&'static str>>, StorageError> {
        let reviews = self.storage.slack_message_reviews(channel, ts)?;
        if !reviews.iter().any(|review| review.thread == item) {
            return Ok(None);
        }
        let mut results: Vec<Option<Result>> = Vec::with_capacity(reviews.len());
        for review in &reviews {
            let result = review
                .result
                .as_deref()
                .and_then(|text| serde_json::from_str::<Result>(text).ok());
            let settled = review.thread == item
                || review.reaction != "pending"
                || result.as_ref().is_some_and(Result::is_error)
                || self
                    .storage
                    .slack_post_of(SlackKind::Review, &review.thread, "")?
                    .is_some()
                || review.verify_started_at.is_none()
                    && self
                        .storage
                        .slack_sending(SlackKind::Review, &review.thread, "")?
                        .is_some();
            results.push(result.filter(|_| settled));
        }
        if results.iter().any(Option::is_none) {
            return Ok(Some(None));
        }
        let verdicts: Vec<Verdict> = reviews
            .iter()
            .zip(results.iter().flatten())
            .map(|(review, result)| {
                if result.is_error() && followup::is_run(&review.request_ts) {
                    Verdict::ChangesRequested
                } else {
                    result.verdict
                }
            })
            .collect();
        let has = |wanted: &[Verdict]| verdicts.iter().any(|v| wanted.contains(v));
        Ok(Some(Some(
            if has(&[Verdict::ChangesRequested, Verdict::Commented]) {
                FEEDBACK_REACTION
            } else if has(&[Verdict::Failed]) {
                FAILED_REACTION
            } else if has(&[Verdict::Inconclusive]) {
                INCONCLUSIVE_REACTION
            } else if has(&[Verdict::Clean]) {
                CLEAN_REACTION
            } else {
                APPROVED_REACTION
            },
        )))
    }

    fn review_target_current(
        &self,
        item: &str,
        channel: &str,
        ts: &str,
    ) -> std::result::Result<bool, StorageError> {
        Ok(self.message_reaction(item, channel, ts)?.is_some())
    }

    async fn reset_review_source(
        &self,
        item: &str,
        source: &crate::storage::db::SlackReviewSource,
    ) -> std::result::Result<Reaction, StorageError> {
        if !source.reset_status {
            return Ok(Reaction::Done);
        }
        let mut unavailable = false;
        for name in VERDICT_REACTIONS {
            if !self.review_target_current(item, &source.channel, &source.ts)? {
                return Ok(Reaction::Done);
            }
            match self
                .remove_reaction(&source.channel, &source.ts, name)
                .await?
            {
                Reaction::Pending => return Ok(Reaction::Pending),
                Reaction::Unavailable => unavailable = true,
                Reaction::Done => {}
            }
        }
        self.storage.mark_slack_review_source_reset(source.id)?;
        Ok(if unavailable {
            Reaction::Unavailable
        } else {
            Reaction::Done
        })
    }

    pub(super) async fn finish_review(&self, item: &str) -> std::result::Result<(), StorageError> {
        let Some(run) = self.storage.slack_review(item)? else {
            return Ok(());
        };
        if run.reaction != "pending" {
            return Ok(());
        }
        let sources = self.storage.slack_review_sources(item)?;
        let max_id = sources.last().map_or(0, |source| source.id);
        if run.result.is_none() {
            for source in sources.iter().filter(|source| !source.eyes_done) {
                if self.reset_review_source(item, source).await? == Reaction::Pending {
                    continue;
                }
                if !self.review_target_current(item, &source.channel, &source.ts)? {
                    continue;
                }
                if self.react(&source.channel, &source.ts, "eyes").await? != Reaction::Pending {
                    self.storage.mark_slack_review_source_eyes(source.id)?;
                }
            }
            return Ok(());
        }
        // A request made outside Slack (`fleet review`, the dashboard, the chief)
        // has no channel: no verdict is posted to any channel, only the verdict
        // is settled, attached Slack messages are reacted to, and definitive
        // errors still send the owner's diagnostic alert.
        let local = run.channel.is_empty();
        if local {
            if !self.prepare_review_post(item).await? {
                return Ok(());
            }
        } else if matches!(
            self.post_outcome(SlackKind::Review, item, Some(item), "")
                .await?,
            super::writer::PostOutcome::Deferred
        ) {
            return Ok(());
        }
        let orphaned = self.orphaned.borrow().contains(item);
        let Some(latest) = self.storage.slack_review(item)? else {
            return Ok(());
        };
        if local && !latest.channel.is_empty() {
            return Ok(());
        }
        let Some(result) = latest
            .result
            .and_then(|text| serde_json::from_str::<Result>(&text).ok())
        else {
            return Ok(());
        };
        if result.is_error() {
            self.post(SlackKind::Review, item, Some(item), DIAGNOSTIC)
                .await?;
        }
        if !local {
            let public = !result.is_error() || run.channel.starts_with('D');
            if public
                && !orphaned
                && self
                    .storage
                    .slack_post_of(SlackKind::Review, item, "")?
                    .is_none()
            {
                return Ok(());
            }
        }
        let mut targets = Vec::new();
        if !local {
            if followup::is_message(&run.request_ts) {
                targets.push((run.channel.as_str(), run.request_ts.as_str()));
            }
            if run.root_ts != run.request_ts {
                targets.push((run.channel.as_str(), run.root_ts.as_str()));
            }
        }
        for source in &sources {
            let target = (source.channel.as_str(), source.ts.as_str());
            if !targets.contains(&target) {
                targets.push(target);
            }
        }
        let mut unavailable = orphaned;
        let skip_local_error_sources = local && result.is_error() && !self.reaches_slack().await;
        if skip_local_error_sources {
            unavailable = true;
        } else {
            for source in &sources {
                match self.reset_review_source(item, source).await? {
                    Reaction::Pending => return Ok(()),
                    Reaction::Unavailable => unavailable = true,
                    Reaction::Done => {}
                }
            }
            for (channel, ts) in targets {
                let Some(shown) = self.message_reaction(item, channel, ts)? else {
                    continue;
                };
                if let Some(name) = shown {
                    let reaction = self.react(channel, ts, name).await?;
                    if reaction == Reaction::Pending {
                        return Ok(());
                    }
                    if !self.review_target_current(item, channel, ts)? {
                        continue;
                    }
                    let removed = self.remove_reaction(channel, ts, "eyes").await?;
                    if removed == Reaction::Pending {
                        return Ok(());
                    }
                    unavailable |=
                        reaction == Reaction::Unavailable || removed == Reaction::Unavailable;
                }
                // A message adopted from a `Review` button may still carry the
                // chief's ✅: only an approval keeps one on the anchor.
                if shown != Some(APPROVED_REACTION)
                    && channel == run.channel
                    && ts == run.request_ts
                    && self
                        .storage
                        .slack_inbox(channel, ts)?
                        .is_some_and(|row| row.kind == SlackInboxKind::Chief)
                {
                    let cleared = self.remove_reaction(channel, ts, APPROVED_REACTION).await?;
                    if cleared == Reaction::Pending {
                        return Ok(());
                    }
                    unavailable |= cleared == Reaction::Unavailable;
                }
            }
        }
        if !local
            && result.is_error()
            && self
                .storage
                .slack_post_of(SlackKind::Review, item, DIAGNOSTIC)?
                .is_none()
        {
            return Ok(());
        }
        if local
            && result.is_error()
            && self
                .storage
                .slack_post_of(SlackKind::Review, item, DIAGNOSTIC)?
                .is_none()
        {
            unavailable = true;
        }
        // Its message may have asked again or been adopted from Slack while
        // the verdict was being delivered.
        if let Some(current) = self.storage.slack_review(item)? {
            if local && !current.channel.is_empty() {
                return Ok(());
            }
            self.settle_followup(&current, &result)?;
        }
        self.storage.finish_slack_review_reaction(
            item,
            unavailable,
            &iso_string((self.now)()),
            max_id,
        )?;
        self.orphaned.borrow_mut().remove(item);
        Ok(())
    }

    /// Replays source reactions skipped while Slack was unreachable for a local
    /// definitive failure, before its delayed owner diagnostic is posted.
    pub(super) async fn settle_local_error_sources(
        &self,
        item: &str,
    ) -> std::result::Result<bool, StorageError> {
        let sources = self.storage.slack_review_sources(item)?;
        for source in &sources {
            if self.reset_review_source(item, source).await? == Reaction::Pending {
                return Ok(false);
            }
        }
        let mut seen = Vec::new();
        for source in &sources {
            let target = (source.channel.as_str(), source.ts.as_str());
            if seen.contains(&target) {
                continue;
            }
            seen.push(target);
            let Some(shown) = self.message_reaction(item, target.0, target.1)? else {
                continue;
            };
            if let Some(name) = shown {
                if self.react(target.0, target.1, name).await? == Reaction::Pending {
                    return Ok(false);
                }
                if !self.review_target_current(item, target.0, target.1)? {
                    continue;
                }
                if self.remove_reaction(target.0, target.1, "eyes").await? == Reaction::Pending {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }
    /// A review that the owner asked for opens the follow-up of its PR once it has a verdict, or
    /// starts it again. A follow-up run leaves it as it is, and own reviews skip it.
    fn settle_followup(
        &self,
        run: &SlackReview,
        result: &Result,
    ) -> std::result::Result<(), StorageError> {
        if run.own || run.executor != SlackReviewExecutor::Thread {
            return Ok(());
        }
        let requested = followup::is_request(&run.request_ts);
        // Its message asked again: the follow-up belongs to the review that replaced this one.
        if !requested && !followup::is_run(&run.request_ts) {
            return Ok(());
        }
        if matches!(result.verdict, Verdict::Inconclusive | Verdict::Failed) {
            return Ok(());
        }
        if requested {
            let now = (self.now)();
            // Asking again moves the date of the request, not what the run already read.
            let started = self
                .storage
                .thread(&run.thread)?
                .and_then(|thread| parse_ms(&thread.created_at));
            let started_at = started
                .into_iter()
                .chain(parse_ms(&run.created_at))
                .min()
                .unwrap_or(now);
            self.storage.open_review_followup(run, started_at, now)?;
        }
        if matches!(result.verdict, Verdict::Approved | Verdict::Clean) {
            self.storage.restart_followup_count(&run.thread)?;
        }
        self.storage.keep_asked_followup(&run.thread)
    }
}

#[test]
fn a_shortcut_joining_after_review_staging_waits_for_source_proof() {
    let mut pending = std::collections::HashMap::new();
    let staged = SourceProof::Deferred;
    pending.insert(
        "review".into(),
        vec![super::shortcut::SourceReturn {
            channel: "C123".into(),
            ts: "1.2".into(),
            expires_at: 100,
            response: super::api::ResponseUrl::parse(
                "https://hooks.slack.com/app-actions/T123/123/SecretReturn123",
                "T123",
            )
            .unwrap(),
        }],
    );
    assert!(staged.consume("review", &mut pending).is_none());
    assert_eq!(pending["review"].len(), 1);
    let checked = SourceProof::Checked(Some("verified".into()));
    let (link, targets) = checked.consume("review", &mut pending).unwrap();
    assert_eq!(link.as_deref(), Some("verified"));
    assert_eq!(targets.len(), 1);
    assert!(pending.is_empty());
}
