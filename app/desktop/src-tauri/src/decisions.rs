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
