//! The preview binds the current evidence and the exact Slack audience.
//! Confirmation is the sole path to a first post. Lookup is always local.
use super::*;
use crate::daemon::slack::{
    Slack,
    redact::redact,
    review_request::{Post, timestamp},
};
use crate::storage::db::review_requests::{Invitation, ReviewRequest};
use serde::Serialize;
use tokio::time::Instant;

const SCOPE: &str = "Sur cette PR, Fleet pourra traiter les retours techniques, relancer les vérifications, répondre et solliciter de nouveau cette même audience après validation des contrôles. Les choix produit te reviennent. Aucun accord, fusion ou déploiement. Tu peux arrêter le suivi à tout moment.";

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Input {
    epoch: String,
    repo: String,
    number: i64,
    #[serde(flatten)]
    command: Command,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "action", rename_all = "camelCase")]
enum Command {
    Retire {
        target: String,
        preview: String,
    },
    Inspect {
        target: String,
        preview: Option<String>,
    },
    Activity {
        target: String,
        before: i64,
    },
    Detail {
        before: Option<i64>,
    },
    Preview {
        #[serde(flatten)]
        body: Body,
    },
    Confirm {
        operation: String,
        preview: String,
        #[serde(flatten)]
        body: Body,
    },
    Operation {
        operation: String,
    },
    Check {
        target: String,
        ts: Option<String>,
    },
    Revoke {
        target: String,
        operation: String,
    },
}

#[derive(Deserialize, Serialize)]
struct Body {
    seen: String,
    head: String,
    route: String,
    text: String,
}

pub(super) fn public_line(text: &str, limit: usize) -> bool {
    bounded(text,limit) && !text.contains(['<','>','@','/','\\']) && !text.chars().any(|c|c.is_control() || matches!(c,'\u{200b}'..='\u{200f}'|'\u{2028}'..='\u{202e}'|'\u{2060}'..='\u{206f}'|'\u{feff}')) && publication::shareable(text) && redact(text)==text
}
fn valid_key(k: &str) -> bool {
    bounded(k, 100)
        && k.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
}

fn receipt(row: &ReviewRequest) -> Value {
    json!({"version":1,"state":row.state,"request":row})
}

struct Reservation<'a>(&'a Proofs, &'a str);
impl Drop for Reservation<'_> {
    fn drop(&mut self) {
        self.0.confirming.borrow_mut().remove(self.1);
        // Only reserved rows can be retired. A failed cleanup is retried
        // on the next local lookup and on daemon startup.
        let _ = self.0.db.cancel_review(self.1, "interrupted");
    }
}

impl Proofs {
    pub async fn review(
        &self,
        slack: Option<Rc<Slack>>,
        params: Option<Value>,
    ) -> CallResult<Value> {
        let raw = params.ok_or_else(invalid)?;
        if raw.to_string().len() > 8192
            || !crate::daemon::gh::in_orgs(&self.orgs, raw["repo"].as_str().unwrap_or_default())
        {
            return Err(invalid());
        }
        let mut r: Input = serde_json::from_value(raw.clone()).map_err(|_| invalid())?;
        // Serde flatten cannot be combined with deny_unknown_fields.
        let canonical = json!(r);
        if raw
            .as_object()
            .ok_or_else(invalid)?
            .iter()
            .any(|(k, v)| !v.is_null() && canonical.get(k) != Some(v))
        {
            return Err(invalid());
        }
        r.repo.make_ascii_lowercase();
        let url = format!("https://github.com/{}/pull/{}", r.repo, r.number);
        if r.epoch != self.db.journal_epoch()?
            || pr_ref(&url) != Some((r.number, Some(r.repo.clone())))
            || r.repo.split('/').any(|p| matches!(p, "." | ".."))
        {
            return Err(invalid());
        }
        let deadline = Instant::now() + Duration::from_secs(165);
        let work = self.review_action(&r, slack.as_deref(), deadline);
        match tokio::time::timeout_at(deadline, work).await {
            Ok(result) => result,
            Err(_) => Ok(state("uncertain")),
        }
    }

    fn review_lookup(
        &self,
        r: &Input,
        key: &str,
        digest: Option<&str>,
    ) -> CallResult<Option<ReviewRequest>> {
        if !valid_key(key) {
            return Err(invalid());
        }
        let Some((saved, mut row)) = self.db.review_write(key)? else {
            return Ok(None);
        };
        if row.repo != r.repo || row.number != r.number || digest.is_some_and(|d| saved != d) {
            return Err(invalid());
        }
        self.retire_orphan(&mut row)?;
        Ok(Some(row))
    }

    fn retire_orphan(&self, row: &mut ReviewRequest) -> CallResult<()> {
        if row.state == "reserved" && !self.confirming.borrow().contains(&row.operation) {
            self.db.cancel_review(&row.operation, "interrupted")?;
            row.reason = Some("interrupted".into());
            row.state = "cancelled".into();
        }
        Ok(())
    }

    fn generation(&self, r: &Input) -> CallResult<Option<i64>> {
        let mut last = self.db.outgoing_reviews(&r.repo, r.number, i64::MAX, 1)?;
        let Some(row) = last.first_mut() else {
            return Ok(Some(0));
        };
        self.retire_orphan(row)?;
        Ok((!row.pending()).then_some(row.id))
    }

    fn local_review(&self, r: &Input, key: &str) -> CallResult<Value> {
        Ok(self
            .review_lookup(r, key, None)?
            .as_ref()
            .map_or_else(|| state("absent"), receipt))
    }

    async fn review_action(
        &self,
        r: &Input,
        slack: Option<&Slack>,
        deadline: Instant,
    ) -> CallResult<Value> {
        let digest = sha256_hex(&json!(r).to_string());
        match &r.command {
            Command::Retire { target, preview } => {
                let row = self
                    .review_lookup(r, target, None)?
                    .filter(|c| c.operation == *target)
                    .ok_or_else(invalid)?;
                self.retire(&row, slack, preview)
            }
            Command::Inspect { target, preview } => {
                let row = self
                    .review_lookup(r, target, None)?
                    .filter(|c| c.operation == *target)
                    .ok_or_else(invalid)?;
                self.inspect_review(&row, preview.as_deref()).await
            }
            Command::Activity { target, before } => {
                let row = self
                    .review_lookup(r, target, None)?
                    .filter(|c| c.operation == *target)
                    .ok_or_else(invalid)?;
                Ok(
                    json!({"version":1,"state":"ok","activity":self.db.review_activity(&row.operation,*before)?}),
                )
            }
            Command::Detail { before } => {
                let mut rows =
                    self.db
                        .outgoing_reviews(&r.repo, r.number, before.unwrap_or(i64::MAX), 11)?;
                if let Some(row) = rows.first_mut() {
                    self.retire_orphan(row)?
                }
                let more = rows.len() > 10;
                rows.truncate(10);
                let choices: Vec<_> = slack
                    .into_iter()
                    .flat_map(Slack::review_routes)
                    .take(500)
                    .map(|(key, id)| json!({"key":key,"id":id}))
                    .collect();
                let mut history = Vec::new();
                for row in rows {
                    let mut entry = json!(row);
                    if row.proposal.delegation.is_some()
                        && !matches!(row.state.as_str(), "cancelled" | "refused")
                    {
                        if before.is_none()
                            && history.is_empty()
                            && let Some(choice) = self.retirement(&row, slack)?
                        {
                            entry["earlierChoice"] = choice.detail();
                        }
                        entry["watch"] = json!(
                            self.db
                                .review_watches(Some(&row.operation), now_ms(), &self.orgs)?
                                .pop()
                        );
                        entry["activity"] =
                            json!(self.db.review_activity(&row.operation, i64::MAX)?);
                    }
                    history.push(entry)
                }
                Ok(json!({"version":1,"state":"ok","routes":choices,"history":history,"more":more}))
            }
            Command::Operation { operation } => self.local_review(r, operation),
            Command::Revoke { target, operation } => {
                let interrupted = self.db.review_batch(target)?;
                let result = self.db.snapshot(true, || {
                    if let Some(old) = self.review_lookup(r, operation, Some(&digest))? {
                        return Ok(receipt(&old));
                    }
                    let row = self
                        .review_lookup(r, target, None)?
                        .filter(|c| c.operation == *target)
                        .ok_or_else(invalid)?;
                    self.db
                        .revoke_review(&row.operation, operation, &digest, now_ms())?;
                    self.local_review(r, operation)
                })?;
                self.cancel_work(interrupted).await?;
                Ok(result)
            }
            Command::Check { target, ts } => {
                if ts.as_deref().is_some_and(|t| !timestamp(t)) {
                    return Err(invalid());
                }
                let row = self
                    .review_lookup(r, target, None)?
                    .filter(|c| c.operation == *target)
                    .ok_or_else(invalid)?;
                if row.state == "unknown"
                    && let Some(s) = slack
                    && let Some(found) = s.find_review(&row, ts.as_deref()).await
                {
                    self.db
                        .finish_review(target, "delivered", Some(&found), None)?;
                }
                self.local_review(r, target)
            }
            Command::Preview { body } | Command::Confirm { body, .. } => {
                let confirm = if let Command::Confirm {
                    operation, preview, ..
                } = &r.command
                {
                    if let Some(row) = self.review_lookup(r, operation, Some(&digest))? {
                        return Ok(receipt(&row));
                    }
                    Some((operation, preview))
                } else {
                    None
                };
                let Some(slack) = slack else {
                    return Ok(state("unconfigured"));
                };
                let result = self.invite(r, body, slack, deadline, &digest).await?;
                if let Some((op, _)) = confirm
                    && let Some(row) = self.review_lookup(r, op, Some(&digest))?
                {
                    return Ok(receipt(&row));
                }
                Ok(result)
            }
        }
    }

    fn invitation_hold(
        &self,
        v: &View,
        b: &Body,
        section: &str,
    ) -> CallResult<Option<&'static str>> {
        if let Some(reason) = self.held(v)? {
            return Ok(Some(reason));
        }
        if v.remote.draft != Some(false) {
            return Ok(Some("draft"));
        }
        if v.seen != b.seen || v.remote.head != b.head {
            return Ok(Some("changed"));
        }
        if section.is_empty()
            || v.current.is_empty()
            || self
                .db
                .last_proof_action(&v.pull, "publish")?
                .is_some_and(|p| p.outcome == "unknown")
            || self.db.verified_section(&v.pull)?.as_deref() != Some(section)
        {
            return Ok(Some("evidence"));
        }
        Ok(None)
    }

    async fn invite(
        &self,
        r: &Input,
        b: &Body,
        slack: &Slack,
        deadline: Instant,
        digest: &str,
    ) -> CallResult<Value> {
        if !public_line(&b.text, 1200) || !bounded(&b.route, 128) {
            return Ok(state("invalid"));
        }
        let Some(generation) = self.generation(r)? else {
            return Ok(state("active"));
        };
        let links = self.links(&r.repo, r.number)?;
        let Some((issue, _)) = links.first() else {
            return Ok(state("unlinked"));
        };
        if links.iter().any(|(i, _)| i != issue) {
            return Ok(state("ambiguous"));
        }
        let pull = Pull {
            issue: issue.clone(),
            repo: r.repo.clone(),
            number: r.number,
        };
        let Some(remote) = self.remote(&pull).await else {
            return Ok(state("unavailable"));
        };
        let (Some(repository), Some(pr)) = (remote.repository.clone(), remote.pull.clone()) else {
            return Ok(state("unavailable"));
        };
        let v = self.view(pull, remote)?;
        let section = publication::region(&v.remote.body)
            .map(publication::canonical)
            .unwrap_or_default();
        if let Some(reason) = self.invitation_hold(&v, b, &section)? {
            return Ok(state(reason));
        }
        let repeat = self.db.outstanding_checks(&v.pull, &v.remote.head)?;
        let mut shared = std::collections::HashSet::new();
        if publication::markdown(&v, &shared, &repeat).as_deref() != Some(&section) {
            let Some(images) = self.verified_images(&v).await else {
                return Ok(state("mediaUnavailable"));
            };
            shared = images;
            if publication::markdown(&v, &shared, &repeat).as_deref() != Some(&section) {
                return Ok(state("evidence"));
            }
        }
        let Some(route) = slack.review_route(&b.route).await else {
            return Ok(state("destination"));
        };
        let url = format!("https://github.com/{}/pull/{}", r.repo, r.number);
        let message = format!(
            "{}\n{}\nVérifications dans la PR · {}#v%C3%A9rifications",
            b.text, url, url
        );
        let count = |result: &str| {
            v.current
                .iter()
                .filter(|p| p.observation.check.result == result)
                .count()
        };
        let delegation = if slack.follows_reviews() {
            let Some(pin) = self.delegation(&v)? else {
                return Ok(state("changed"));
            };
            Some(pin)
        } else {
            None
        };
        let proposal = Invitation {
            issue: issue.clone(),
            repository,
            pull: pr,
            head: b.head.clone(),
            seen: b.seen.clone(),
            generation,
            evidence: sha256_hex(&section),
            visibility: v.remote.visibility.clone(),
            audience: route.target.clone(),
            message,
            scope: if delegation.is_some(){SCOPE} else {"Cette demande est enregistrée sans suivi automatique. Activer le suivi plus tard ne lancera aucune relance sur cette demande."}.into(),
scope_version: if delegation.is_some(){2}else{1}, delegation,
            passed: count("passed"),
            failed: count("failed"),
            blocked: count("blocked"),
            untested: count("untested"),
            outstanding: repeat.len(),
            missing: v
                .current
                .iter()
                .filter(|p| p.observation.check.kind == "ui" && !shared.contains(&p.id))
                .count(),
        };
        let token = sha256_hex(&json!([r.epoch, r.repo, r.number, proposal]).to_string());
        if !route.available()
            || self.invitation_hold(&v, b, &section)?.is_some()
            || self.generation(r)? != Some(generation)
        {
            return Ok(state("changed"));
        }
        let Command::Confirm {
            preview, operation, ..
        } = &r.command
        else {
            return Ok(json!({"version":1,"state":"prepared","preview":token,"proposal":proposal}));
        };
        if preview != &token {
            return Ok(state("changed"));
        }
        let reserved = self.db.snapshot(true, || -> CallResult<bool> {
            if self.review_lookup(r, operation, Some(digest))?.is_some()
                || self.generation(r)? != Some(generation)
            {
                return Ok(false);
            }
            Ok(self
                .db
                .reserve_review(&v.pull, &proposal, operation, preview, digest, now_ms())?)
        })?;
        if !reserved {
            return Ok(state("changed"));
        }
        self.confirming.borrow_mut().insert(operation.clone());
        let _claim = Reservation(self, operation);
        let cancel = |reason: &str| -> CallResult<Value> {
            self.db.cancel_review(operation, reason)?;
            self.local_review(r, operation)
        };
        let Some(channel) = route.open().await else {
            return cancel("destination");
        };
        let Some(checked) = slack.review_route(&b.route).await else {
            return cancel("destination");
        };
        if checked.target != proposal.audience {
            return cancel("changed");
        }
        let Some(latest) = self.remote(&v.pull).await else {
            return cancel("unavailable");
        };
        if latest != v.remote
            || !checked.available()
            || (proposal.delegation.is_some() && self.delegation(&v)? != proposal.delegation)
        {
            return cancel("changed");
        }
        if deadline.saturating_duration_since(Instant::now()) < Duration::from_secs(16) {
            return cancel("deadline");
        }
        let hold = self.db.snapshot(true, || -> CallResult<_> {
            if let Some(reason) = self.invitation_hold(&v, b, &section)? {
                return Ok(Some(reason));
            }
            let claimed = self.db.dispatch_review(operation, &channel, now_ms())?;
            Ok((!claimed).then_some("changed"))
        })?;
        if let Some(reason) = hold {
            return cancel(reason);
        }
        match checked.post(&channel, &proposal.message, operation).await {
            Post::Delivered(ts) => {
                self.db
                    .finish_review(operation, "delivered", Some(&ts), None)?
            }
            Post::Refused => {
                self.db
                    .finish_review(operation, "refused", None, Some("slackRefused"))?
            }
            Post::Unknown => {
                self.db
                    .finish_review(operation, "unknown", None, Some("noReceipt"))?
            }
        }
        self.local_review(r, operation)
    }
}
