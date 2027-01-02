//! Versioned allowlist for the desktop projection and its two cursors.
use crate::conversation::MessageCapability;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Desktop {
    #[serde(default)]
    pub github_orgs: Vec<String>,
    #[serde(default)]
    pub mission_activity: bool,
    #[serde(default)]
    pub dialogue: bool,
    #[serde(default)]
    pub chief_actions: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message_capability: Option<MessageCapability>,
    #[serde(default)]
    pub advice: bool,
    #[serde(default)]
    pub agent_dialogue: bool,
    #[serde(default)]
    pub agent_stream: bool,
    #[serde(default)]
    pub agent_change: bool,
    #[serde(default)]
    pub agent_send: bool,
    #[serde(default)]
    pub approve_advice: bool,
    #[serde(default)]
    pub chief_fresh: bool,
    #[serde(default)]
    pub chief_stop: bool,
    #[serde(default)]
    pub skills: bool,
    #[serde(default)]
    pub decisions: bool,
    #[serde(default)]
    pub planning: bool,
    #[serde(default)]
    pub proofs: bool,
    #[serde(default)]
    pub personal_detail: bool,
    #[serde(default)]
    pub check_log: bool,
    #[serde(default)]
    pub since_read: bool,
    #[serde(default)]
    pub review_request: bool,
    #[serde(default)]
    pub attention: bool,
    #[serde(default)]
    pub access: bool,
    #[serde(default)]
    pub blockages: bool,
    #[serde(default)]
    pub orders: bool,
    #[serde(default)]
    pub lines: bool,
    #[serde(default)]
    pub jump: bool,
    #[serde(default)]
    pub proposals: bool,
    pub version: u32,
    pub feed: Feed,
    pub history: History,
    pub missions: Vec<Mission>,
    pub agents: Vec<Agent>,
    pub others: Vec<Pane>,
    pub more_live: u64,
    pub more_work: u64,
    pub hidden: u64,
    pub watch: Vec<Watch>,
    pub watch_error: bool,
    pub watch_more: u64,
    pub requests_more: u64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Cursor {
    pub epoch: String,
    pub seq: u64,
    pub witness: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Feed {
    pub version: u32,
    pub cursor: Cursor,
    pub reset: bool,
    pub truncated: bool,
    pub older: bool,
    pub newer: bool,
    pub first: Option<u64>,
    pub last: Option<u64>,
    pub events: Vec<Event>,
    pub links: BTreeMap<String, Link>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Link {
    pub root: Option<String>,
    pub id: String,
    pub incomplete: bool,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Event {
    pub seq: u64,
    pub at: String,
    pub kind: String,
    pub thread: Option<String>,
    pub root: Option<String>,
    pub project: Option<String>,
    pub slug: Option<String>,
    pub mission: Option<String>,
    pub incomplete: bool,
    pub subject: String,
    pub text: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct HistoryKey {
    pub epoch: String,
    pub at: String,
    pub id: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct History {
    pub version: u32,
    pub epoch: String,
    pub reset: bool,
    pub items: Vec<Attempt>,
    pub next: Option<HistoryKey>,
    pub total: u64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Attempt {
    pub id: String,
    pub repo: String,
    pub number: u64,
    pub head: String,
    pub at: String,
    pub state: Option<String>,
    pub attempts: Option<u64>,
    pub note: Option<String>,
    pub verdict: Option<String>,
    pub approved: bool,
    pub posted: bool,
    pub delivery: Option<String>,
    pub verifying: bool,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Watch {
    pub repo: String,
    pub number: u64,
    pub sha: Option<String>,
    pub seen_sha: Option<String>,
    pub seen_at: Option<String>,
    pub updated_at: Option<String>,
    pub state: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct TicketLink {
    pub identifier: String,
    pub title: String,
    pub url: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Mission {
    pub ticket: Option<TicketLink>,
    pub root: Option<String>,
    pub success: Option<WorkResult>,
    pub id: String,
    pub name: String,
    pub fact: String,
    pub members: Vec<Member>,
    pub decisions: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Member {
    pub generation: Option<String>,
    #[serde(rename = "privateRoot")]
    pub private_root: Option<String>,
    pub id: String,
    pub slug: String,
    pub project: String,
    pub stage: String,
    pub state: String,
    pub fact: String,
    /// The fact without its signals. A daemon older than it does not send it.
    pub base: Option<String>,
    /// Branch checked out in this thread's worktree. Absent on discussion threads and older daemons.
    #[serde(default)]
    pub branch: Option<String>,
    /// Whether a resolved thread still holds its worktree. Absent on older daemons.
    #[serde(default)]
    pub kept: bool,
    /// Whether this thread was placed on another machine. Absent on older daemons.
    #[serde(default)]
    pub remote: bool,
    pub session: Option<String>,
    pub pane: Option<AgentPane>,
    pub pr: Option<Pr>,
    pub note: Option<String>,
    pub wake: Option<String>,
    pub activity: Option<Activity>,
    pub success: Option<WorkResult>,
    pub work: Option<WorkActivity>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkActivity {
    pub phase: String,
    pub next_step: String,
    pub correction: Option<String>,
    pub observed: i64,
    pub dependencies: Vec<Dependency>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Dependency {
    #[serde(default)]
    pub failed: bool,
    pub kind: String,
    pub target: String,
    pub reason: String,
    pub since: i64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct WorkResult {
    pub source: String,
    pub reference: String,
    pub revision: String,
    pub label: String,
    pub completed: Option<i64>,
    pub observed: i64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Activity {
    pub tool: Option<String>,
    pub at: Option<String>,
    pub stalled: bool,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct AgentPane {
    pub agent: Option<String>,
    pub harness: String,
    pub state: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Pr {
    pub number: u64,
    /// A daemon older than it does not send it.
    pub title: Option<String>,
    pub state: String,
    pub url: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Agent {
    pub name: String,
    pub project: Option<String>,
    pub state: String,
    pub fact: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Pane {
    pub session: String,
    pub name: String,
    pub state: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Group {
    pub key: String,
    pub items: Vec<Personal>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Personal {
    pub repo: String,
    pub number: u64,
    pub title: String,
    pub fact: String,
    pub head: Option<String>,
    pub updated_at: Option<String>,
    pub for_you: bool,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Progress {
    pub estimate: Option<Estimate>,
    pub sample: u64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Estimate {
    pub percent: i64,
    pub late: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    #[test]
    fn the_present_fact_of_a_member_crosses_the_bridge() {
        let crossed = |raw: &Value| {
            let member: Member = serde_json::from_value(raw.clone()).unwrap();
            serde_json::to_value(member).unwrap()
        };
        let mut raw = json!({
            "id": "t", "slug": "export-csv", "project": "web", "stage": "checks", "state": "sleeping",
            "fact": "#7 · Checks failed · note: almost done", "base": "#7 · Checks failed"
        });
        assert_eq!(crossed(&raw)["base"], "#7 · Checks failed");
        // An older daemon does not send it. The member still crosses, with its whole fact.
        raw.as_object_mut().unwrap().remove("base");
        let old = crossed(&raw);
        assert_eq!(old["base"], Value::Null);
        assert_eq!(old["fact"], raw["fact"]);
    }

    #[test]
    fn the_title_of_a_pr_crosses_the_bridge_when_the_daemon_knows_it() {
        let crossed = |pr: Value| {
            let raw = json!({
                "id": "t", "slug": "api-42-ci", "project": "api", "stage": "progress", "state": "working",
                "fact": "Finishing after merge", "pr": pr
            });
            let member: Member = serde_json::from_value(raw).unwrap();
            serde_json::to_value(member).unwrap()["pr"].clone()
        };
        let mut pr =
            json!({ "number": 42, "title": "Sharpen the rights", "state": "MERGED", "url": null });
        assert_eq!(crossed(pr.clone()), pr);
        // An older daemon does not send it.
        pr.as_object_mut().unwrap().remove("title");
        assert_eq!(crossed(pr)["title"], Value::Null);
    }

    #[test]
    fn member_worktree_branch_and_kept_cross_the_bridge() {
        let crossed = |raw: &Value| {
            let member: Member = serde_json::from_value(raw.clone()).unwrap();
            serde_json::to_value(member).unwrap()
        };
        let mut raw = json!({
            "id": "t1", "slug": "fix-auth", "project": "web", "stage": "progress", "state": "working",
            "fact": "Working", "branch": "fleet/t1-fix-auth", "kept": true
        });
        let full = crossed(&raw);
        assert_eq!(full["branch"], "fleet/t1-fix-auth");
        assert_eq!(full["kept"], true);
        raw.as_object_mut().unwrap().remove("branch");
        raw.as_object_mut().unwrap().remove("kept");
        let old = crossed(&raw);
        assert_eq!(old["branch"], Value::Null);
        assert_eq!(old["kept"], false);
    }

    #[test]
    fn member_remote_crosses_the_bridge_and_defaults_false() {
        let crossed = |raw: &Value| {
            let member: Member = serde_json::from_value(raw.clone()).unwrap();
            serde_json::to_value(member).unwrap()
        };
        let mut raw = json!({
            "id": "t2", "slug": "export-distant", "project": "web", "stage": "progress", "state": "working",
            "fact": "Working", "generation": "remote:d1", "privateRoot": null, "session": null,
            "branch": "fleet/t2-export-distant", "remote": true
        });
        let placed = crossed(&raw);
        assert_eq!(placed["remote"], true);
        assert_eq!(placed["generation"], "remote:d1");
        assert_eq!(placed["privateRoot"], Value::Null);
        assert_eq!(placed["session"], Value::Null);
        raw.as_object_mut().unwrap().remove("remote");
        assert_eq!(crossed(&raw)["remote"], false);
    }
}
