//! Only fields used by the desktop cross into the webview. In particular,
//! never copy proposal arguments, local paths, proofs or transcripts.
use serde::{Deserialize, Serialize};

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub at: String,
    pub paused: bool,
    pub sources: Vec<Source>,
    pub needs_you: Needs,
    pub threads: Page<Thread>,
    pub prs: Option<PullRequests>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Source {
    pub name: String,
    pub stale: bool,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub more: u64,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Needs {
    pub questions: Page<Question>,
    pub proposals: Page<Proposal>,
    pub unknown: Page<Proposal>,
    pub blocked: Page<Blocked>,
    pub trust: Page<Issue>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Question {
    pub text: String,
    pub asker: String,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Proposal {
    pub agent: String,
    pub summary: String,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Blocked {
    pub name: String,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Issue {
    pub project: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Thread {
    pub id: String,
    pub project: String,
    pub slug: String,
    pub state: String,
    pub note: Option<String>,
    pub note_at: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct PullRequests {
    pub total: u64,
    pub read: u64,
    pub requests: Option<Vec<Review>>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Review {
    pub repo: String,
    pub number: u64,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    #[test]
    fn only_display_fields_reach_the_window() {
        let mut raw: Value = serde_json::from_str(include_str!("../../tests/board.json")).unwrap();
        raw["threads"]["items"][0]["dir"] = json!("private");
        raw["needsYou"]["proposals"]["items"] =
            json!([{"agent":"ui", "summary":"ready", "args":"private"}]);
        raw["prReviews"] = json!([{"report":"private"}]);
        let value: Snapshot = serde_json::from_value(raw).unwrap();
        assert!(!serde_json::to_string(&value).unwrap().contains("private"));
    }
}
