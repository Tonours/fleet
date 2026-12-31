//! The owner may correct an observation without rewriting what the factory did.

use super::{Order, OrderPhase, Orders};
use crate::daemon::socket::{CallError, CallResult};
use crate::storage::db::Subject;
use crate::time::parse_ms;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::rc::Rc;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Record {
    id: String,
    revision: i64,
    change: Change,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
enum Change {
    Outcome(Assessment),
    Activate {},
    Verdict(super::follow::Finding),
    Dismiss {
        reason: Dismissal,
    },
    LaunchLegacy(super::study::LegacyTarget),
    Launch {
        request: Option<String>,
        #[serde(
            rename = "includeReport",
            default,
            skip_serializing_if = "std::ops::Not::not"
        )]
        include_report: bool,
    },
    Report {
        report: Box<super::replay::Report>,
    },
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Assessment {
    outcome: Outcome,
    cause: Cause,
    pr: Option<u32>,
    restart: Option<String>,
}

#[derive(PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum Outcome {
    Corrected,
    Reverted,
    Escaped,
    Clear,
    Unknown,
}

#[derive(PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
enum Cause {
    Plan,
    Execution,
    Base,
    Ci,
    Review,
    ChangedRequest,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Metric {
    Check,
    Tests,
    Threat,
    Review,
    Expectation,
    Stall,
    Attention,
    Plan,
    Rework,
    Cost,
    Context,
    Tool,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Remedy {
    Code,
    Test,
    Check,
    Tool,
    Skill,
    Workflow,
    Guidance,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
enum Dismissal {
    Fixed,
    FalsePositive,
    Costly,
    Alternative,
    Later,
    Scope,
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 128 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

impl Record {
    fn validate(&self) -> Result<(), String> {
        if !valid_id(&self.id) || !(0..=9_007_199_254_740_991).contains(&self.revision) {
            return Err("expected a subject and nonnegative revision".into());
        }
        match &self.change {
            Change::LaunchLegacy(target) => target.validate(),
            Change::Launch {
                request: Some(brief),
                ..
            } if brief.trim().is_empty()
                || brief.chars().count() > 4000
                || brief.contains('\0') =>
            {
                Err("a brief needs 1 to 4000 characters".into())
            }
            Change::Outcome(a)
                if a.pr.is_some_and(|n| n == 0 || n > i32::MAX as u32)
                    || a.restart.as_deref().is_some_and(|id| !valid_id(id)) =>
            {
                Err("give a positive PR number and a valid restart id".into())
            }
            Change::Verdict(finding) => finding.validate(),
            Change::Report { report } => report.validate(),
            _ => Ok(()),
        }
    }
}

/// Parse the typed record directly so duplicate JSON fields cannot disappear
/// when constructing the request.
pub(crate) fn file_record(bytes: &[u8]) -> Result<Value, String> {
    let record: Record =
        serde_json::from_slice(bytes).map_err(|e| format!("invalid factory record: {e}"))?;
    record.validate()?;
    let mut fields = json!(record);
    fields["act"] = json!("learn");
    Ok(fields)
}

pub(super) fn changed() -> CallError {
    CallError::refused("the assessment changed, read it again before deciding")
}

impl Orders {
    pub(super) async fn learn(self: &Rc<Self>, fields: Value, method: &str) -> CallResult<Value> {
        let record: Record = serde_json::from_value(fields)
            .map_err(|e| CallError::Range(format!("invalid factory record: {e}")))?;
        record.validate().map_err(CallError::Range)?;
        let Record {
            id,
            revision,
            change,
        } = record;
        match change {
            Change::Activate {} => self.assess_work(&id, revision, None).await?,
            Change::Verdict(finding) => self.assess_work(&id, revision, Some(finding)).await?,
            Change::LaunchLegacy(target) => {
                if method != super::study::METHOD {
                    return Err(CallError::refused(
                        "confirm the checkout with fleet order study",
                    ));
                }
                return self
                    .launch(&id, revision, None, false, Some(target), &|_| Ok(()))
                    .await;
            }
            Change::Launch {
                request,
                include_report,
            } => {
                if method == super::study::METHOD {
                    return self
                        .launch(&id, revision, request, include_report, None, &|_| Ok(()))
                        .await;
                }
                return self
                    .until_recorded(async move |orders, recorded| {
                        orders
                            .launch(&id, revision, request, include_report, None, recorded)
                            .await
                    })
                    .await;
            }
            Change::Report { report } => {
                if method != super::study::METHOD {
                    return Err(CallError::refused(
                        "import the report with fleet order study",
                    ));
                }
                self.import_replay(&id, revision, &report)?;
            }
            Change::Dismiss { reason } => self.dismiss(&id, revision, json!(reason))?,
            Change::Outcome(assessment) => self.observe(&self.known(&id)?, revision, assessment)?,
        }
        Ok(json!({"id":id}))
    }

    fn observe(&self, order: &Order, revision: i64, assessment: Assessment) -> CallResult<()> {
        if order.closed_at.is_none() {
            return Err(CallError::refused("only a closed order can be assessed"));
        }
        let abandoned = order.phase == OrderPhase::Abandoned;
        if abandoned && (assessment.outcome != Outcome::Unknown || assessment.pr.is_some()) {
            return Err(CallError::refused(
                "an abandoned order cannot have a delivery outcome or follow-up PR",
            ));
        }
        if !abandoned
            && matches!(assessment.outcome, Outcome::Unknown | Outcome::Clear)
            && (assessment.cause != Cause::Unknown || assessment.pr.is_some())
        {
            return Err(CallError::refused(
                "record the incident before its cause or follow-up PR",
            ));
        }
        if let Some(number) = assessment.pr
            && super::seen(order).is_some_and(|p| p.number == i64::from(number))
        {
            return Err(CallError::refused(
                "give a different, positive follow-up PR number",
            ));
        }
        if let Some(restart) = &assessment.restart {
            let other = self.known(restart)?;
            if !abandoned || !self.storage.follows_order(order, &other)? {
                return Err(CallError::refused(
                    "a restart must follow an abandonment in the same project and repository",
                ));
            }
        }
        if !self.storage.record_learning(
            Subject::Order(&order.id),
            revision,
            "outcome",
            &json!(assessment),
        )? {
            return Err(changed());
        }
        Ok(())
    }

    pub(super) fn assessment(&self, order: &Order) -> CallResult<Value> {
        let mut outcome = self.outcome(order)?;
        outcome["traces"] = self.storage.trace_counts(&order.id)?;
        outcome["suggestions"] = json!(self.storage.later_pulls(order)?);
        Ok(outcome)
    }

    pub(super) fn outcome(&self, order: &Order) -> CallResult<Value> {
        let record = self.storage.learning(Subject::Order(&order.id))?;
        let owner = record.get("outcome");
        let abandoned = order.phase == OrderPhase::Abandoned;
        let outcome = if abandoned {
            "abandoned"
        } else {
            owner["outcome"].as_str().unwrap_or("unknown")
        };
        let (restart, source) = if let Some(id) = owner["restart"].as_str() {
            (Some(id.to_owned()), Some("owner"))
        } else if abandoned && let Some(id) = self.storage.resumed_as(order)? {
            (Some(id), Some("request"))
        } else {
            (None, None)
        };
        Ok(json!({
            "revision": record.revision, "outcome": outcome,
            "cause": owner["cause"].as_str().unwrap_or("unknown"),
            "at": record.at("outcome").and_then(parse_ms),
            "source": record.at("outcome").map(|_| "owner"),
            "pr": owner["pr"], "restart": restart, "restartSource": source,
        }))
    }
}
