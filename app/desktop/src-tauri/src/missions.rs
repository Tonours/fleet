//! Private, independently negotiated Linear operations. Project only
//! owner-facing fields. Internal grants and request digests stay in Fleet.
use serde::{Deserialize, Serialize};
pub const METHODS: [&str; 2] = ["desktop-ticket", "desktop-plan"];

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Request {
    action: String,
    epoch: String,
    operation: Option<String>,
    id: Option<String>,
    stamp: Option<String>,
    feedback: Option<String>,
    idea: Option<Idea>,
    before: Option<u64>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Idea {
    title: String,
    team: String,
    problem: String,
    criteria: String,
    scope: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Team {
    key: String,
    state: String,
    project: String,
    token: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    id: String,
    identifier: Option<String>,
    title: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Mission {
    id: String,
    identifier: Option<String>,
    managed: bool,
    paused: bool,
    abandoned: bool,
    revision: u64,
    creation: Option<Idea>,
    delivery: String,
    observed: Option<String>,
    status: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Ticket {
    identifier: String,
    project: String,
    title: String,
    team: String,
    url: String,
    state: String,
    revision: u64,
    stale: bool,
    updated: String,
    starts: u64,
    note: Option<String>,
    moved: bool,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Plan {
    revision: u64,
    ticket_revision: u64,
    start: u64,
    branch: String,
    repo: String,
    destination: Option<String>,
    feedback: Option<String>,
    content: Option<Proposal>,
    fingerprint: Option<String>,
    state: String,
    approved: Option<String>,
    author: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Proposal {
    result: String,
    scope: String,
    risks: String,
    checks: String,
    unknowns: String,
    detail: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Approval {
    id: String,
    text: String,
    seen: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Worker {
    thread: String,
    role: String,
    state: Option<String>,
    decision: Option<String>,
    label: Option<String>,
    pr: Option<Pr>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Pr {
    number: u64,
    url: String,
    state: String,
    thread: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    state: String,
    outcome: Option<String>,
    operation: Option<String>,
    mission: Option<Mission>,
    stamp: Option<String>,
    ticket: Option<Ticket>,
    plan: Option<Plan>,
    go: Option<Approval>,
    more: Option<bool>,
    #[serde(default)]
    missions: Vec<Entry>,
    #[serde(default)]
    teams: Vec<Team>,
    #[serde(default)]
    history: Vec<Plan>,
    #[serde(default)]
    workers: Vec<Worker>,
    #[serde(default)]
    queued: Vec<String>,
    #[serde(default)]
    prs: Vec<Pr>,
}
