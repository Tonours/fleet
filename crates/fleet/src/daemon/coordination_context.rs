//! Recoverable observations for coordination; never a summary of authority.
use super::socket::{CallError, CallResult};
use crate::json::js_stringify;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

pub fn requested(params: Option<&Value>) -> CallResult<bool> {
    let Some(fields) = params.and_then(Value::as_object) else {
        return Ok(false);
    };
    let Some(index) = fields.get("index") else {
        return Ok(false);
    };
    let index = index
        .as_bool()
        .ok_or_else(|| CallError::range("context index must be a boolean"))?;
    if fields
        .keys()
        .any(|key| !["project", "index"].contains(&key.as_str()))
    {
        return Err(CallError::range(
            "context --index takes only an optional project, not thread, event, proposal or question",
        ));
    }
    Ok(index)
}

pub fn memory_requested(params: Option<&Value>) -> CallResult<bool> {
    let Some(fields) = params.and_then(Value::as_object) else {
        return Ok(false);
    };
    let Some(memory) = fields.get("memory") else {
        return Ok(false);
    };
    let memory = memory
        .as_bool()
        .ok_or_else(|| CallError::range("context memory must be a boolean"))?;
    if fields.len() > 1 {
        return Err(CallError::range(
            "context --memory takes no project, index, thread, event, proposal or question",
        ));
    }
    Ok(memory)
}

fn text(record: &Value, key: &str) -> Option<String> {
    record
        .get(key)?
        .as_str()
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

pub const BODY_OMIT_BYTES: usize = 256;

fn omit(record: &mut Value, fields: &[&str], read: Value, bodies: bool) {
    let Some(original) = record.as_object() else {
        return;
    };
    if original.contains_key("contextOmitted") {
        return;
    }
    let mut candidate = original.clone();
    let mut omitted = Map::new();
    for field in fields {
        let Some(value) = original.get(*field) else {
            continue;
        };
        let eligible = value
            .as_str()
            .is_some_and(|text| !bodies || text.len() > BODY_OMIT_BYTES);
        if eligible {
            omitted.insert((*field).into(), json!(js_stringify(value).len()));
            candidate.remove(*field);
        }
    }
    if omitted.is_empty() {
        return;
    }
    candidate.insert(
        "contextOmitted".into(),
        json!({"fields":omitted,"read":read,"freshness":if bodies {"stored"} else {"current"}}),
    );
    let candidate = Value::Object(candidate);
    if js_stringify(&candidate).len() < js_stringify(record).len() {
        *record = candidate;
    }
}

pub fn omit_ask_fields(record: &mut Value, fields: &[&str]) {
    if let Some(id) = text(record, "id") {
        omit(
            record,
            fields,
            json!({"method":"ask-result","params":{"id":id}}),
            true,
        );
    }
}

fn asks(value: &mut Value) {
    if let Some(records) = value.as_array_mut() {
        for record in records {
            omit_ask_fields(record, &["request", "answer"]);
        }
    }
}

fn compact_reviews(reviews: &mut Value) {
    let Some(prs) = reviews.get_mut("prs").and_then(Value::as_array_mut) else {
        return;
    };
    for pr in prs {
        let Some(obj) = pr.as_object_mut() else {
            continue;
        };
        for key in ["seenSha", "seenAt", "attempt", "exitCode", "mode", "source"] {
            obj.remove(key);
        }
        for key in ["approvalPending", "clean", "tooBig", "report", "reason"] {
            if matches!(obj.get(key), Some(Value::Null | Value::Bool(false))) {
                obj.remove(key);
            }
        }
    }
}

fn omit_proposal_args(record: &mut Value) {
    let Some(original) = record.as_object() else {
        return;
    };
    if original.contains_key("contextOmitted") {
        return;
    }
    let Some(id) = text(record, "id") else {
        return;
    };
    if matches!(
        original.get("status").and_then(Value::as_str),
        Some("pending" | "approved" | "executing" | "unknown") | None
    ) {
        return;
    }
    let Some(args) = original.get("args") else {
        return;
    };
    let len = js_stringify(args).len();
    if len <= BODY_OMIT_BYTES {
        return;
    }
    let mut candidate = original.clone();
    candidate.remove("args");
    let mut omitted = Map::new();
    omitted.insert("args".into(), json!(len));
    candidate.insert(
        "contextOmitted".into(),
        json!({
            "fields": omitted,
            "read": {"method":"context","params":{"proposal":id}},
            "freshness": "current",
        }),
    );
    let candidate = Value::Object(candidate);
    if js_stringify(&candidate).len() < js_stringify(record).len() {
        *record = candidate;
    }
}

pub fn handoff_index(value: &Value) -> Value {
    let scope = value
        .pointer("/project/slug")
        .and_then(Value::as_str)
        .map_or_else(|| json!({}), |project| json!({"project":project}));
    let mut value = value.clone();
    if let Some(map) = value.as_object_mut() {
        map.remove("consultants");
    }
    if let Some(records) = value.get_mut("threads").and_then(Value::as_array_mut) {
        for record in records {
            if text(record, "id").is_some() {
                omit(
                    record,
                    &["error"],
                    json!({"method":"context","params":scope}),
                    false,
                );
            }
        }
    }
    if let Some(records) = value.get_mut("tickets").and_then(Value::as_array_mut) {
        for record in records {
            if text(record, "identifier").is_some() {
                omit(
                    record,
                    &["note"],
                    json!({"method":"context","params":{}}),
                    false,
                );
            }
        }
    }
    if let Some(records) = value.get_mut("prReviews").and_then(Value::as_array_mut) {
        for record in records {
            if text(record, "repo").is_some()
                && record
                    .get("number")
                    .and_then(Value::as_i64)
                    .is_some_and(|n| n > 0)
            {
                omit(
                    record,
                    &["note"],
                    json!({"method":"context","params":{}}),
                    false,
                );
            }
        }
    }
    if let Some(reviews) = value.get_mut("reviews") {
        compact_reviews(reviews);
    }
    if let Some(records) = value.get_mut("asks") {
        asks(records);
    }
    if let Some(records) = value.pointer_mut("/self/asks") {
        asks(records);
    }
    if let Some(records) = value
        .pointer_mut("/self/proposals")
        .and_then(Value::as_array_mut)
    {
        for record in records {
            omit_proposal_args(record);
        }
    }
    value
}

pub const INDEX_BYTES: usize = 24 * 1024;
const TARGET_BYTES: usize = 11_999; // The CLI adds a newline.
const QUESTION_DETAILS_BYTES: usize = 4_000;
const THREAD_DETAILS_BYTES: usize = 4_500;
const MAX_IDS: usize = 10;
const MAX_ID_BYTES: usize = 66; // Watchdog questions use q + e + a 64-digit digest.

pub fn parse_ids(text: &str) -> CallResult<Vec<&str>> {
    let ids: Vec<_> = text.splitn(MAX_IDS + 1, ',').collect();
    if ids.len() > MAX_IDS
        || ids.iter().any(|id| {
            id.is_empty()
                || id.len() > MAX_ID_BYTES
                || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
    {
        return Err(CallError::range(
            "context --ids expects 1 to 10 comma-separated record IDs",
        ));
    }
    Ok(ids)
}

pub fn ids_requested(params: Option<&Value>) -> CallResult<Option<Vec<&str>>> {
    let Some(fields) = params.and_then(Value::as_object) else {
        return Ok(None);
    };
    let Some(ids) = fields.get("ids") else {
        return Ok(None);
    };
    if fields
        .keys()
        .any(|key| !["project", "ids"].contains(&key.as_str()))
    {
        return Err(CallError::range(
            "context --ids takes only an optional project",
        ));
    }
    parse_ids(
        ids.as_str()
            .ok_or_else(|| CallError::range("context ids must be a string"))?,
    )
    .map(Some)
}

fn records<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value
        .get(key)
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

pub fn matches_id(record: &Value, ids: &[&str]) -> bool {
    record["id"].as_str().is_some_and(|id| ids.contains(&id))
}

fn cap(text: &str, bytes: usize) -> &str {
    &text[..text.floor_char_boundary(bytes.min(text.len()))]
}

fn encoded_preview(text: &str, budget: usize) -> &str {
    let mut bytes = 0;
    for (index, ch) in text.char_indices() {
        bytes += match ch {
            '\"' | '\\' | '\n' | '\r' | '\t' | '\u{8}' | '\u{c}' => 2,
            '\0'..='\u{1f}' => 6,
            _ => ch.len_utf8(),
        };
        if bytes > budget {
            return &text[..index];
        }
    }
    text
}

fn project_labels(threads: &[Value]) -> BTreeMap<&str, String> {
    let mut labels: BTreeMap<_, _> = threads
        .iter()
        .filter_map(|row| row["project"].as_str().map(|slug| (slug, String::new())))
        .collect();
    for (i, (project, label)) in labels.iter_mut().enumerate() {
        let preview = encoded_preview(project, 40);
        *label = if preview.len() == project.len() {
            project.to_string()
        } else {
            format!("{}~{i}", encoded_preview(project, 36))
        };
    }
    labels
}

fn shorten(record: &mut Value, field: &str, bytes: usize) -> bool {
    let Some(text) = record[field].as_str().filter(|text| text.len() > bytes) else {
        return false;
    };
    record[field] = json!(cap(text, bytes));
    true
}

fn question_detail(row: &Value) -> Value {
    let mut detail = row.clone();
    let Some(object) = detail.as_object_mut() else {
        return detail;
    };
    let duplicated = object
        .get("escalation")
        .is_some_and(|text| Some(text) == object.get("text"));
    if duplicated {
        object.shift_remove("escalation");
    }
    let mut omitted = duplicated;
    for field in ["text", "escalation"] {
        omitted |= shorten(&mut detail, field, 400);
    }
    if let Some(options) = detail.get_mut("options").and_then(Value::as_array_mut) {
        for option in options {
            if shorten(option, "label", 80) {
                option["shows"] = Value::Null;
                omitted = true;
            }
        }
    }
    if omitted {
        detail["shows"] = Value::Null;
        detail["contextOmitted"] = Value::Bool(true);
    }
    detail
}

fn thread_detail(row: &Value, labels: &BTreeMap<&str, String>) -> Value {
    let mut detail = Map::new();
    for field in [
        "id",
        "slug",
        "kind",
        "state",
        "pane",
        "parent",
        "pr",
        "prReady",
        "limitedUntil",
        "activity",
        "jobs",
        "kept",
        "session",
        "harness",
        "profile",
    ] {
        if let Some(value) = row.get(field) {
            if let Some(text) = value.as_str() {
                detail.insert(field.into(), json!(cap(text, 120)));
            } else if js_stringify(value).len() <= 220 {
                detail.insert(field.into(), value.clone());
            }
        }
    }
    if let Some(label) = row["project"].as_str().and_then(|slug| labels.get(slug)) {
        detail.insert("project".into(), json!(label));
    }
    detail.insert("contextOmitted".into(), Value::Bool(true));
    Value::Object(detail)
}

fn thread_stubs<'a>(
    rows: impl Iterator<Item = &'a Value>,
    labels: &BTreeMap<&str, String>,
) -> Value {
    let mut groups = BTreeMap::<(&str, &str), Vec<&str>>::new();
    for row in rows {
        let Some(id) = row["id"].as_str() else {
            continue;
        };
        let project = row["project"].as_str().unwrap_or_default();
        let state = row["state"].as_str().unwrap_or_default();
        groups.entry((project, state)).or_default().push(id);
    }
    json!(
        groups
            .into_iter()
            .map(|((project, state), ids)| {
                json!({"project": labels.get(project), "state": cap(state, 12), "ids": ids})
            })
            .collect::<Vec<_>>()
    )
}

pub fn index(value: &Value) -> CallResult<Value> {
    let Some(original) = value.as_object() else {
        return Ok(value.clone());
    };
    if original.contains_key("indexReads") {
        return Ok(value.clone());
    }
    let project = value.pointer("/project/slug").and_then(Value::as_str);
    let scope = project.map_or_else(
        || "fleet context".into(),
        |slug| format!("fleet context {slug}"),
    );
    let questions = records(value, "questions");
    let threads = records(value, "threads");
    let labels = project_labels(threads);
    let mut result = json!({
        "indexReads": {
            "byId": format!("{scope} --ids <id>[,<id>...]"),
            "full": scope,
            "omittedSections": [],
        },
        "questions": questions.iter().map(|row| {
            json!({"id": row["id"], "escalated": row["escalated"].as_bool().unwrap_or(false)})
        }).collect::<Vec<_>>(),
        "threads": [],
        "threadStubs": thread_stubs(threads.iter(), &labels),
    });
    if value.get("sourceEvents").is_some() {
        result["sourceEvents"] = json!(
            records(value, "sourceEvents")
                .iter()
                .take(5)
                .map(|event| {
                    let mut preview = Map::new();
                    for (field, budget) in [
                        ("id", 80),
                        ("context", 120),
                        ("key", 100),
                        ("source", 64),
                        ("state", 32),
                        ("summary", 300),
                    ] {
                        if let Some(text) = event[field].as_str() {
                            preview.insert(field.into(), json!(encoded_preview(text, budget)));
                        }
                    }
                    Value::Object(preview)
                })
                .collect::<Vec<_>>()
        );
    }
    let mut unlisted = Map::new();
    for (key, rows) in [("threads", threads), ("questions", questions)] {
        if let Some(total) = value["indexTotals"][key]
            .as_u64()
            .filter(|total| *total > rows.len() as u64)
        {
            unlisted.insert(key.into(), json!({"total": total, "listed": rows.len()}));
        }
    }
    if !unlisted.is_empty() {
        unlisted.insert("read".into(), json!("fleet context <project> --index"));
        result["unlisted"] = Value::Object(unlisted);
    }

    // The fixed envelope and ID stubs fit for 100 thread IDs (10 ASCII bytes)
    // and 100 question IDs (up to 66 ASCII bytes), even with 100 separate groups.
    // Detail and observations share the remaining space.
    let unknown: Vec<_> = original
        .keys()
        .filter(|key| {
            !matches!(
                key.as_str(),
                "questions" | "threads" | "indexTotals" | "sourceEvents"
            )
        })
        .cloned()
        .collect();
    result["indexReads"]["omittedSections"] = json!(unknown);
    let base_bytes = js_stringify(&result).len();
    let budget = if base_bytes > TARGET_BYTES {
        INDEX_BYTES - 1
    } else {
        TARGET_BYTES
    };
    let mut remaining = budget.saturating_sub(base_bytes);
    let mut question_remaining = QUESTION_DETAILS_BYTES.min(remaining);
    for (i, row) in questions.iter().enumerate() {
        let detail = question_detail(row);
        let cost = js_stringify(&detail)
            .len()
            .saturating_sub(js_stringify(&result["questions"][i]).len());
        if cost <= question_remaining {
            result["questions"][i] = detail;
            question_remaining -= cost;
            remaining -= cost;
        }
    }
    let mut thread_remaining = THREAD_DETAILS_BYTES.min(remaining);
    let mut selected = vec![false; threads.len()];
    let details = result["threads"]
        .as_array_mut()
        .expect("thread detail list");
    for (i, row) in threads.iter().enumerate() {
        if !matches!(row["state"].as_str(), Some("working" | "blocked")) {
            continue;
        }
        let detail = thread_detail(row, &labels);
        let cost = js_stringify(&detail).len() + 1;
        if cost <= thread_remaining {
            details.push(detail);
            selected[i] = true;
            thread_remaining -= cost;
        }
    }
    result["threadStubs"] = thread_stubs(
        threads
            .iter()
            .enumerate()
            .filter_map(|(i, row)| (!selected[i]).then_some(row)),
        &labels,
    );

    let compact = handoff_index(value);
    for key in [
        "paused",
        "project",
        "asks",
        "proposals",
        "projects",
        "agents",
        "self",
        "tickets",
        "reviews",
        "prReviews",
        "reviewFollowups",
        "routines",
        "handovers",
        "queue",
    ] {
        let Some(section) = compact.get(key) else {
            continue;
        };
        result[key] = section.clone();
        if js_stringify(&result).len() > budget {
            result.as_object_mut().expect("index map").shift_remove(key);
        } else {
            result["indexReads"]["omittedSections"]
                .as_array_mut()
                .expect("section list")
                .retain(|name| name.as_str() != Some(key));
        }
    }
    if js_stringify(&result).len() >= INDEX_BYTES {
        return Err(CallError::other(
            "fleet context index exceeds its byte budget",
        ));
    }
    Ok(result)
}
