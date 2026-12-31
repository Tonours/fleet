//! A portable case describes a failure class. No trace, path, command,
//! free-form text or project name is needed to reproduce the behavior.

use super::replay::Report;
use super::{Orders, learning::Metric, sha256_hex};
use crate::daemon::socket::{CallError, CallResult};
use crate::storage::db::{ImprovementState, Learning, ReplayBinding, Subject};
use serde_json::{Value, json};
use std::collections::BTreeSet;

impl Orders {
    pub(super) fn experiment(&self, id: &str) -> CallResult<Value> {
        self.case_for(id, None).map(|(case, _)| case)
    }

    fn case_for(&self, id: &str, original: Option<i64>) -> CallResult<(Value, ReplayBinding)> {
        let one = self
            .storage
            .improvement(id)?
            .filter(|one| one.state != ImprovementState::Dismissed)
            .ok_or_else(|| CallError::refused("no such pending or started improvement"))?;
        let metric = serde_json::from_value::<Metric>(one.body["metric"].clone())
            .map_err(|_| CallError::refused("this proposal predates measurements"))?;
        let record = self.storage.learning(Subject::Improvement(id))?;
        let Some(route) = self.bound_route(&one, &record)? else {
            return Err(CallError::refused("study the current target again"));
        };
        let target = match route {
            "fleet" | "etabli" => route,
            _ => "project",
        };
        let study = self
            .storage
            .study(one.study)?
            .ok_or_else(|| CallError::refused("missing study"))?;
        let cited: BTreeSet<_> = one.body["evidence"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|q| q["order"].as_str())
            .collect();
        if cited.is_empty()
            || study.orders.len() > 10
            || !cited.iter().all(|id| study.orders.iter().any(|o| o == id))
        {
            return Err(CallError::refused("this case needs a validated study"));
        }
        // A correction can leave every count unchanged. Bind the report to
        // the input revisions before reading them, through the final write.
        let observations = self.storage.replay_observations(id)?;
        let (mut eligible, mut affected) = (0, 0);
        for id in &study.orders {
            if let Some(value) = self.reading(&self.known(id)?)?.measures.get(&metric) {
                eligible += 1;
                if metric != Metric::Cost && *value > 0 {
                    affected += 1;
                }
            }
        }
        let signals = json!({
            "orders": study.orders.len(), "cited": cited.len(),
            "eligible": eligible, "affected": affected,
        });
        // The daemon recomputes this value on import. The lab never needs
        // access to the private parts of the binding.
        let revision = original.unwrap_or(record.revision);
        let digest = sha256_hex(
            &json!([
                1,
                super::replay::SUITE,
                id,
                revision,
                one.study,
                one.body,
                record.get("launch"),
                target,
                signals,
                observations
            ])
            .to_string(),
        );
        let case = json!({
            "schema_version": 1, "id": id, "revision": revision, "binding": digest,
            "suite": super::replay::SUITE,
            "metric": metric, "target": target, "signals": signals,
        });
        Ok((
            case,
            ReplayBinding {
                digest,
                observations,
            },
        ))
    }

    pub(super) fn import_replay(&self, id: &str, revision: i64, report: &Report) -> CallResult<()> {
        let (case, binding) = self.case_for(id, None)?;
        if case["revision"] != revision {
            return Err(super::learning::changed());
        }
        if binding.digest != report.binding
            || case["metric"] != json!(report.metric)
            || (report.changes_rules() && case["target"] != "etabli")
        {
            return Err(CallError::refused(
                "the replay does not belong to this experiment",
            ));
        }
        let body = json!({"caseRevision":revision,"data":report});
        if !self.storage.record_replay(id, revision, &binding, &body)? {
            return Err(super::learning::changed());
        }
        Ok(())
    }

    pub(super) fn replay_for_brief(
        &self,
        id: &str,
        record: &Learning,
    ) -> CallResult<(ReplayBinding, String)> {
        let saved = record.get("report");
        let revision = saved["caseRevision"]
            .as_i64()
            .ok_or_else(|| CallError::refused("import a replay first"))?;
        let report: Report = serde_json::from_value(saved["data"].clone())
            .map_err(|_| CallError::refused("invalid saved replay"))?;
        report.validate().map_err(CallError::refused)?;
        let (_, binding) = self.case_for(id, Some(revision))?;
        if binding.digest != report.binding {
            return Err(CallError::refused(
                "the observations changed, repeat the experiment",
            ));
        }
        let brief = report.brief();
        Ok((binding, brief))
    }
}

/// Keep individual trial measurements out of periodic Desktop replies.
pub(super) fn latest(record: &Learning) -> Value {
    let data = &record.get("report")["data"];
    let Some(variants) = data["variants"].as_array() else {
        return Value::Null;
    };
    let mut view = data["summary"].clone();
    if !view.is_object() {
        return Value::Null;
    }
    for key in [
        "baseline",
        "suite",
        "runner",
        "metric",
        "trials",
        "maxTrialCents",
        "budgetCents",
        "timeoutSeconds",
        "binding",
    ] {
        view[key] = data[key].clone();
    }
    view["at"] = json!(record.at("report").and_then(crate::time::parse_ms));
    if let Some(scores) = view["scores"].as_array_mut() {
        for (score, arm) in scores.iter_mut().zip(variants) {
            if score.is_object() {
                for key in ["model", "effort", "prompt", "rules"] {
                    score[key] = arm[key].clone();
                }
            }
        }
    }
    view
}
