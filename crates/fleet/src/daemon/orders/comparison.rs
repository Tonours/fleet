//! Before and after use the same repositories as the incident. Exclude every
//! order in the discovery batch, including successful ones not quoted.

use super::{
    Orders,
    learning::Metric,
    signals::{Readings, summary},
};
use crate::daemon::socket::CallResult;
use crate::storage::db::{Improvement, Learning, Order};
use crate::time::parse_ms;
use serde_json::{Value, json};

pub(super) const HORIZON: usize = 10;
const SCAN: usize = 40;

impl Orders {
    fn window(
        &self,
        one: &Improvement,
        boundary: &str,
        after: bool,
        metric: Metric,
        readings: &mut Readings,
    ) -> CallResult<Value> {
        let candidates = self
            .storage
            .comparable_orders(one, boundary, after, SCAN + 1)?;
        let mut scanned = 0;
        let mut selected = Vec::new();
        let mut available = Vec::new();
        for order in candidates.iter().take(SCAN) {
            let reading = readings.get(self, order)?;
            scanned += 1;
            if available.len() < HORIZON {
                available.push(&order.id);
            }
            if reading.measures.contains_key(&metric) {
                selected.push(reading);
                if selected.len() == HORIZON {
                    break;
                }
            }
        }
        let mut window = summary(&selected);
        window["scanned"] = json!(scanned);
        window["unknown"] = json!(scanned - selected.len());
        window["truncated"] = json!(scanned < candidates.len());
        window["ids"] = selected.iter().map(|one| json!(one.id)).collect();
        window["available"] = json!(available);
        Ok(window)
    }

    pub(super) fn comparison(
        &self,
        one: &Improvement,
        record: &Learning,
        readings: &mut Readings,
    ) -> CallResult<Value> {
        let Ok(metric) = serde_json::from_value::<Metric>(one.body["metric"].clone()) else {
            return Ok(Value::Null);
        };
        let Some(study) = self.storage.study(one.study)? else {
            return Ok(Value::Null);
        };
        let read = study
            .orders
            .iter()
            .map(|id| self.known(id))
            .collect::<CallResult<Vec<Order>>>()?;
        let Some(first) = read.iter().map(|o| o.created_at.as_str()).min() else {
            return Ok(Value::Null);
        };
        let before = self.window(one, first, false, metric, readings)?;
        let after = record
            .at("activate")
            .map(|at| self.window(one, at, true, metric, readings))
            .transpose()?;
        Ok(json!({"trigger":read.len(),"from":parse_ms(first),"before":before,"after":after}))
    }
}
