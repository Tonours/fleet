//! Separate from conversation support so an L2 peer remains usable.
use crate::board::Choice;
use serde::{Deserialize, Serialize};

pub const METHODS: [&str; 2] = ["desktop-decision", "desktop-answer"];

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Answer {
    id: String,
    keys: Vec<String>,
    text: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Item {
    id: String,
    status: String,
    can_review: Option<bool>,
    seen: Option<String>,
    opened: Option<u64>,
    asker: Option<String>,
    thread: Option<String>,
    project: Option<String>,
    text: Option<String>,
    #[serde(default)]
    options: Vec<Choice>,
    recommended: Option<String>,
    recommended_text: Option<String>,
    answer: Option<Resolution>,
    by: Option<String>,
    mode: Option<String>,
    min: Option<u8>,
    max: Option<u8>,
    reason: Option<String>,
    comparison: Option<String>,
    renders: Option<[OptionRender; 2]>,
}

#[derive(Debug, Serialize, Deserialize)]
struct OptionRender {
    key: String,
    digest: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    png: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Resolution {
    key: Option<String>,
    text: Option<String>,
    at: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct Recipient {
    thread: String,
    label: Option<String>,
    state: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResultView {
    state: String,
    id: Option<String>,
    operation: Option<String>,
    revision: Option<String>,
    title: Option<String>,
    cost: Option<String>,
    waiting: Option<Vec<String>>,
    deadline: Option<i64>,
    replaces: Option<String>,
    successor: Option<String>,
    #[serde(default)]
    ancestors: Vec<String>,
    committed: Option<String>,
    #[serde(default)]
    questions: Vec<Item>,
    #[serde(default)]
    recipients: Vec<Recipient>,
}

#[test]
fn option_renders_survive_only_on_the_detail_that_supplied_them() {
    use serde_json::json;
    let renders = json!([
        {"key":"b","png":"first","digest":"one"},
        {"key":"a","png":"second","digest":"two"}
    ]);
    let raw = json!({"state":"open","id":"g","revision":"rev","deadline":3600001,"waiting":["root","child"],"questions":[
        {"id":"q1","status":"open","renders":renders},
        {"id":"q2","status":"open"}
    ]});
    let view: ResultView = serde_json::from_value(raw).unwrap();
    let value = serde_json::to_value(view).unwrap();
    assert_eq!(value["questions"][0]["renders"], renders);
    assert!(value["questions"][1]["renders"].is_null());
    assert_eq!(value["revision"], "rev");
    assert_eq!(value["waiting"], json!(["root", "child"]));
    assert_eq!(value["deadline"], 3600001);
    let mut stale = value;
    stale["state"] = json!("conflict");
    for r in stale["questions"][0]["renders"].as_array_mut().unwrap() {
        r.as_object_mut().unwrap().remove("png");
    }
    let view: ResultView = serde_json::from_value(stale.clone()).unwrap();
    assert_eq!(serde_json::to_value(view).unwrap(), stale);
}
