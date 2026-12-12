//! Separate methods keep binary chunks out of the board and result pages.
use serde::{Deserialize, Serialize};
pub const METHODS: [&str; 2] = ["desktop-proof", "desktop-proof-file"];

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Request {
    action: String,
    epoch: String,
    repo: String,
    number: u64,
    operation: Option<String>,
    seen: Option<String>,
    head: Option<String>,
    check: Option<Check>,
    images: Option<[String; 2]>,
    request: Option<String>,
    proof: Option<u64>,
    before: Option<u64>,
    preview: Option<String>,
    text_only: Option<bool>,
    side: Option<String>,
    digest: Option<String>,
    offset: Option<u64>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Scenario {
    scenario: String,
    title: String,
    steps: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct Check {
    scenario: String,
    title: String,
    kind: String,
    result: String,
    base: Option<String>,
    data: Option<String>,
    before: Option<String>,
    after: Option<String>,
    input: Option<String>,
    output: Option<String>,
    reason: Option<String>,
    steps: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct Image {
    digest: String,
    bytes: u64,
}

#[derive(Debug, Serialize, Deserialize)]
struct Proof {
    id: u64,
    head: String,
    check: Check,
    role: String,
    at: String,
    images: Option<[Image; 2]>,
    shared: Option<String>,
    upload: Option<String>,
    interrupted: Option<bool>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Receipt {
    state: String,
    operation: String,
    action: String,
    head: String,
    at: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    state: String,
    head: Option<String>,
    seen: Option<String>,
    base: Option<String>,
    current: Option<Vec<Proof>>,
    history: Option<Vec<Proof>>,
    more: Option<bool>,
    repeat: Option<Vec<Scenario>>,
    can_correct: Option<bool>,
    held: Option<String>,
    correction: Option<Receipt>,
    publication: Option<Receipt>,
    operation: Option<String>,
    action: Option<String>,
    at: Option<String>,
    visibility: Option<String>,
    preview: Option<String>,
    markdown: Option<String>,
    reference: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Chunk {
    state: String,
    proof: Option<u64>,
    side: Option<String>,
    offset: Option<u64>,
    bytes: Option<u64>,
    digest: Option<String>,
    chunk: Option<String>,
}
