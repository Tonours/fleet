//! The native boundary forwards only the personal PR fields displayed by Desktop.
use serde::{Deserialize, Serialize};
pub const METHOD: &str = "desktop-personal";

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    epoch: String,
    repo: String,
    number: u64,
    head: String,
    base: Option<String>,
    files: Option<u32>,
    demo: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    check: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    since: Option<String>,
}
#[derive(Debug, Serialize, Deserialize)]
pub struct View {
    state: String,
    at: Option<String>,
    head: Option<String>,
    base: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    since: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    rewritten: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    total: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    more: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    truncated: Option<bool>,
    detail: Option<Detail>,
    files: Option<Vec<File>>,
    demo: Option<String>,
    availability: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    log: Option<CheckLog>,
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CheckLog {
    name: String,
    status: String,
    url: Option<String>,
    actions: bool,
    step: Option<String>,
    failed_steps: Vec<String>,
    lines: Vec<String>,
    truncated: bool,
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct File {
    path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    previous_path: Option<String>,
    status: String,
    partial: bool,
    patch: Option<String>,
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Detail {
    body: String,
    author: String,
    branch: String,
    base_branch: String,
    changed: u64,
    comments: Discussion,
    threads: Vec<Thread>,
    partial: bool,
    checks: Checks,
}
#[derive(Debug, Serialize, Deserialize)]
struct Thread {
    path: String,
    line: Option<u64>,
    #[serde(rename = "originalLine")]
    original_line: Option<u64>,
    resolved: Option<bool>,
    outdated: Option<bool>,
    discussion: Discussion,
}
#[derive(Debug, Serialize, Deserialize)]
struct Discussion {
    items: Vec<Comment>,
    partial: bool,
}
#[derive(Debug, Serialize, Deserialize)]
struct Comment {
    author: Option<String>,
    at: Option<String>,
    text: String,
    url: Option<String>,
}
#[derive(Debug, Serialize, Deserialize)]
struct Checks {
    items: Vec<Check>,
    summary: Option<String>,
    partial: bool,
}
#[derive(Debug, Serialize, Deserialize)]
struct Check {
    name: String,
    status: String,
    url: Option<String>,
}
