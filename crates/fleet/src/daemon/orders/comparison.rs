//! Before and after use the same repositories as the incident. Exclude every
//! order in the discovery batch, including successful ones not quoted.

use super::{
    Orders,
    learning::Metric,
    signals::{Reading, Readings, provenance, summary},
};
use crate::daemon::socket::CallResult;
use crate::storage::db::{Improvement, Learning, OrderWindow};
use crate::time::parse_ms;
use serde_json::{Value, json};
use std::rc::Rc;

pub(super) const HORIZON: usize = 10;
const SCAN: usize = 40;

impl Orders {
    fn window(
        &self,
        one: &Improvement,
        window: OrderWindow<'_>,
        metric: Metric,
        readings: &mut Readings,
    ) -> CallResult<(Value, Vec<Rc<Reading>>)> {
        let candidates = self
            .storage
            .comparable_orders(one, window, SCAN + 1, None)?;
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
        Ok((window, selected))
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
        let Some(boundary) = self.storage.study_boundary(one.study)? else {
            return Ok(Value::Null);
        };
        let (before, mut observed) = self.window(
            one,
            OrderWindow::Before(&boundary, record),
            metric,
            readings,
        )?;
        let after = if record.at("activate").is_some() {
            let (after, rows) = self.window(one, OrderWindow::After(record), metric, readings)?;
            observed.extend(rows);
            Some(after)
        } else {
            None
        };
        Ok(json!({
            "trigger":boundary.trigger,"from":parse_ms(&boundary.at),"before":before,"after":after,
            "provenance":provenance(&observed),
        }))
    }
}
