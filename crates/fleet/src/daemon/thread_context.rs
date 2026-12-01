use super::threads::{Placed, pr_ref};
use crate::storage::db::ThreadKind;
use serde_json::{Value, json};
use std::collections::BTreeSet;

pub(super) fn merge(state: &mut Value, key: &str, records: impl IntoIterator<Item = Value>) {
    let Some(object) = state.as_object_mut() else {
        return;
    };
    let Some(list) = object
        .entry(key)
        .or_insert_with(|| json!([]))
        .as_array_mut()
    else {
        return;
    };
    for record in records {
        if let Some(at) = list
            .iter()
            .position(|item| item.get("id").is_some() && item.get("id") == record.get("id"))
        {
            list[at] = record;
        } else {
            list.push(record);
        }
    }
}

pub(super) fn scope(thread: &Placed, state: &Value) -> Value {
    if thread.kind == ThreadKind::Discussion {
        return state.clone();
    }
    // Project decisions stay whole; only observational work lists are scoped.
    let mut state = state.clone();
    let mut related = BTreeSet::from([thread.id.as_str()]);
    related.extend(thread.parent.as_deref());
    if let Some(threads) = state.get("threads").and_then(Value::as_array) {
        for entry in threads {
            if entry.get("parent").and_then(Value::as_str) == Some(&thread.id) {
                related.extend(entry.get("id").and_then(Value::as_str));
            }
        }
    }
    // Own the ids before mutating the cloned snapshot they came from.
    let related: BTreeSet<String> = related.into_iter().map(str::to_string).collect();
    if let Some(threads) = state.get_mut("threads").and_then(Value::as_array_mut) {
        threads.retain(|entry| {
            entry
                .get("id")
                .and_then(Value::as_str)
                .is_none_or(|id| related.contains(id))
        });
    }
    if let Some(tickets) = state.get_mut("tickets").and_then(Value::as_array_mut) {
        tickets.retain(|entry| {
            entry
                .get("thread")
                .and_then(Value::as_str)
                .is_some_and(|id| related.contains(id))
        });
    }
    let mut prs = Vec::new();
    let mut unknown_pr = false;
    if let Some(threads) = state.get("threads").and_then(Value::as_array) {
        for entry in threads {
            if let Some(pr) = entry.get("pr").filter(|pr| !pr.is_null()) {
                match pr.get("url").and_then(Value::as_str).and_then(pr_ref) {
                    Some((number, Some(repo))) => prs.push((number, repo)),
                    _ => unknown_pr = true,
                }
            }
        }
    }
    if !unknown_pr {
        let relevant = |entry: &Value| match (
            entry.get("repo").and_then(Value::as_str),
            entry.get("number").and_then(Value::as_i64),
        ) {
            (Some(repo), Some(number)) => prs
                .iter()
                .any(|(n, r)| *n == number && r.eq_ignore_ascii_case(repo)),
            _ => true,
        };
        if let Some(records) = state.get_mut("prReviews").and_then(Value::as_array_mut) {
            records.retain(relevant);
        }
        // Watch counters describe global surveillance, not the filtered prs list.
        if let Some(records) = state
            .pointer_mut("/reviews/prs")
            .and_then(Value::as_array_mut)
        {
            records.retain(relevant);
        }
    }
    state
}
