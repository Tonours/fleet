//! Retiring a question is a local owner decision. Never infer withdrawal
//! from another worker's failure, or turn it into an answer to a new one.
use super::tracking::pull;
use super::*;
use crate::daemon::{shows::question_seen, slack::Slack};
use crate::storage::db::{review_requests::ReviewRequest, review_tracking::EarlierChoice};

pub(super) struct Retirement {
    prior: EarlierChoice,
    text: String,
    preview: String,
}

impl Retirement {
    pub(super) fn detail(&self) -> Value {
        json!({"question":self.prior.question,"text":self.text,"request":self.prior.request,"preview":self.preview})
    }
}

impl Proofs {
    pub(super) fn retirement(
        &self,
        r: &ReviewRequest,
        slack: Option<&Slack>,
    ) -> CallResult<Option<Retirement>> {
        let p = &r.proposal;
        let Some(pin) = &p.delegation else {
            return Ok(None);
        };
        if p.scope_version != 2
            || !slack.is_some_and(Slack::follows_reviews)
            || self.threads.halted()
            || self.db.paused()?
            || self.db.current_review(&r.operation)?.is_none()
        {
            return Ok(None);
        }
        let Some(prior) = self.db.earlier_choice(r)? else {
            return Ok(None);
        };
        if !self.linked(&pull(r))?
            || !self
                .db
                .mission(&p.issue)?
                .is_some_and(|m| m.managed && !m.paused && !m.abandoned)
            || self
                .local_delegation(&p.issue, &pin.branch, &pin.viewer)?
                .as_ref()
                != Some(pin)
        {
            return Ok(None);
        }
        let current = self.db.review_batch(&r.operation)?;
        if let Some(b) = &current
            && (!self.db.mission_binding(&b.thread)?.is_some_and(|m| {
                m.issue == p.issue && m.grant == pin.grant && m.role == "implementation"
            }) || self.threads.mission_held(&b.thread)?)
        {
            return Ok(None);
        }
        let Some(q) = self.db.question(&prior.question)? else {
            return Ok(None);
        };
        // question_seen binds the owner's rephrasing, if any. Include the
        // original wording too, even when it differs from that rephrasing.
        let preview = sha256_hex(
            &json!([
                "retire",
                r.operation,
                pin.grant,
                current.map(|b| b.id),
                prior.request,
                prior.batch,
                prior.thread,
                prior.head,
                q.id,
                q.opened,
                q.text,
                q.escalation,
                question_seen(&q)
            ])
            .to_string(),
        );
        let text = match q.escalation {
            Some(note) if note != q.text => {
                format!("{}\n\nReformulation pour le propriétaire · {note}", q.text)
            }
            _ => q.text,
        };
        Ok(Some(Retirement {
            prior,
            text,
            preview,
        }))
    }

    pub(super) fn retire(
        &self,
        r: &ReviewRequest,
        slack: Option<&Slack>,
        preview: &str,
    ) -> CallResult<Value> {
        self.db.snapshot(true, || {
            if self.db.review_retired(&r.operation, preview)? {
                return Ok(state("retired"));
            }
            let Some(choice) = self.retirement(r, slack)? else {
                return Ok(state("changed"));
            };
            if choice.preview != preview || !self.db.withdraw_question(&choice.prior.question)? {
                return Ok(state("changed"));
            }
            self.db
                .record_retirement(&r.operation, preview, &choice.prior)?;
            Ok(state("retired"))
        })
    }
}
