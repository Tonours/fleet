//! Owner-only wire types for the first outgoing review request.
use serde::{Deserialize, Serialize};
pub const METHOD: &str = "desktop-review";

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    action: String,
    epoch: String,
    repo: String,
    number: u64,
    head: Option<String>,
    seen: Option<String>,
    operation: Option<String>,
    route: Option<String>,
    text: Option<String>,
    preview: Option<String>,
    target: Option<String>,
    ts: Option<String>,
    before: Option<u64>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Choice {
    key: String,
    id: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct Destination {
    key: String,
    id: String,
    name: String,
    kind: String,
    private: bool,
    shared: bool,
    team: String,
    workspace: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct Invitation {
    head: String,
    visibility: String,
    message: String,
    scope: String,
    #[serde(rename = "scopeVersion")]
    scope_version: u32,
    audience: Destination,
    passed: u64,
    failed: u64,
    blocked: u64,
    untested: u64,
    outstanding: u64,
    missing: u64,
}

#[derive(Debug, Serialize, Deserialize)]
struct Entry {
    id: u64,
    operation: String,
    proposal: Invitation,
    state: String,
    confirmed: i64,
    dispatched: Option<i64>,
    channel: Option<String>,
    ts: Option<String>,
    revoked: Option<i64>,
    reason: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct View {
    state: String,
    history: Option<Vec<Entry>>,
    more: Option<bool>,
    routes: Option<Vec<Choice>>,
    request: Option<Entry>,
    proposal: Option<Invitation>,
    preview: Option<String>,
}
