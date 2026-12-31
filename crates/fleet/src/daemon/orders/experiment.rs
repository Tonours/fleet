//! A portable case describes a failure class. No trace, path, command,
//! free-form text or project name is needed to reproduce the behavior.

use super::{Orders, learning::Metric, sha256_hex};
use crate::daemon::socket::{CallError, CallResult};
use crate::storage::db::{ImprovementState, Subject};
use serde_json::{Value, json};
use std::collections::BTreeSet;

impl Orders {
    pub(super) fn experiment(&self, id: &str) -> CallResult<Value> {
        let one = self
            .storage
            .improvement(id)?
            .filter(|one| one.state != ImprovementState::Dismissed)
            .ok_or_else(|| CallError::refused("no such pending or started improvement"))?;
        let metric = serde_json::from_value::<Metric>(one.body["metric"].clone())
            .map_err(|_| CallError::refused("this proposal predates measurements"))?;
        let Some(route) = self.bound_route(&one)? else {
            return Err(CallError::refused("study the current target again"));
        };
        let target = match route {
            "fleet" | "etabli" => route,
            _ => "project",
        };
        let record = self.storage.learning(Subject::Improvement(id))?;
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
        let (mut eligible, mut affected) = (0, 0);
        for id in &study.orders {
            if let Some(value) = self.reading(&self.known(id)?)?.measures.get(&metric) {
                eligible += 1;
                if metric != Metric::Cost && *value > 0 {
                    affected += 1;
                }
            }
        }
        let signals = json!({"orders":study.orders.len(),"cited":cited.len(),"eligible":eligible,"affected":affected});
        // The daemon recomputes this value on import. The lab never needs
        // access to the private parts of the binding.
        let binding = sha256_hex(
            &json!([
                1,
                id,
                record.revision,
                one.study,
                one.body,
                record.get("launch"),
                target,
                signals
            ])
            .to_string(),
        );
        Ok(
            json!({"schema_version":1,"id":id,"revision":record.revision,"binding":binding,"metric":metric,"target":target,"signals":signals}),
        )
    }
}
