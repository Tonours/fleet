//! Only fields used by the desktop cross into the webview. In particular,
//! never copy proposal arguments, local paths, proofs or transcripts.
use crate::desktop::*;
use serde::{Deserialize, Serialize};

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub desktop: Option<Desktop>,
    pub daemon: Option<Daemon>,
    pub at: String,
    pub paused: bool,
    pub sources: Vec<Source>,
    pub needs_you: Needs,
    pub threads: Page<Thread>,
    pub prs: Option<PullRequests>,
}

/// Which run answered. A restart keeps the journal epoch, and can reuse the pid.
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Daemon {
    pub pid: u64,
    pub started_at: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Source {
    pub name: String,
    pub stale: bool,
    #[serde(rename = "readAt")]
    pub read_at: Option<String>,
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
#[serde(rename_all = "camelCase")]
pub struct Question {
    #[serde(default)]
    pub actionable: bool,
    #[serde(default)]
    pub members: Vec<String>,
    pub priority: Option<u8>,
    pub priority_reason: Option<String>,
    pub deadline: Option<i64>,
    pub id: Option<String>,
    pub created_at: Option<String>,
    pub project: Option<String>,
    pub recommended_text: Option<String>,
    pub recommended: Option<String>,
    #[serde(default)]
    pub options: Vec<Choice>,
    pub text: String,
    pub asker: String,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Choice {
    pub key: String,
    pub label: String,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Proposal {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub agent: String,
    pub summary: String,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Blocked {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    pub name: String,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Issue {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub project: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Thread {
    pub progress: Option<Progress>,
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
    #[serde(default)]
    pub groups: Vec<Group>,
    #[serde(rename = "readAt")]
    pub read_at: Option<String>,
    pub total: u64,
    pub read: u64,
    pub requests: Option<Vec<Review>>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Review {
    pub title: Option<String>,
    pub author: Option<String>,
    pub repo: String,
    pub number: u64,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    #[test]
    fn decision_timing_survives_without_private_watch_text() {
        let wire = json!({"asker":"agent","text":"Export ?","priority":0,
            "priorityReason":"deadline","deadline":3600001,"source":"private","action":"private"});
        let question: Question = serde_json::from_value(wire).unwrap();
        let value = serde_json::to_value(question).unwrap();
        assert_eq!(value["priorityReason"], "deadline");
        assert_eq!(value["deadline"], 3600001);
        assert!(value.get("source").is_none() && value.get("action").is_none());
    }

    #[test]
    fn a_daemon_restart_is_visible_without_its_private_figures() {
        let mut raw: Value = serde_json::from_str(include_str!("../../tests/board.json")).unwrap();
        let legacy: Snapshot = serde_json::from_value(raw.clone()).unwrap();
        assert_eq!(
            serde_json::to_value(legacy).unwrap()["daemon"],
            json!({"pid":42,"startedAt":null})
        );
        raw["daemon"] =
            json!({"pid":42,"startedAt":"2026-12-15T09:00:00.000Z","rssBytes":9,"dir":"private"});
        let value: Snapshot = serde_json::from_value(raw.clone()).unwrap();
        assert_eq!(
            serde_json::to_value(value).unwrap()["daemon"],
            json!({"pid":42,"startedAt":"2026-12-15T09:00:00.000Z"})
        );
        raw.as_object_mut().unwrap().remove("daemon");
        assert!(serde_json::from_value::<Snapshot>(raw).is_ok());
    }

    #[test]
    fn only_display_fields_reach_the_window() {
        let mut raw: Value = serde_json::from_str(include_str!("../../tests/board.json")).unwrap();
        raw["threads"]["items"][0]["dir"] = json!("private");
        raw["needsYou"]["proposals"]["items"] =
            json!([{"agent":"ui", "summary":"ready", "args":"private"}]);
        raw["needsYou"]["trust"]["items"] = json!([{"project":"api", "repo":"/private"}]);
        raw["prReviews"] = json!([{"report":"private"}]);
        let value: Snapshot = serde_json::from_value(raw).unwrap();
        assert!(!serde_json::to_string(&value).unwrap().contains("private"));
    }

    #[test]
    fn a_check_reaches_the_window_with_what_tells_it_apart() {
        let mut raw: Value = serde_json::from_str(include_str!("../../tests/board.json")).unwrap();
        let checks = [
            (
                "unknown",
                json!([{"id":"01K1","agent":"ui","summary":"sent?"}]),
            ),
            (
                "proposals",
                json!([{"id":"01K2","agent":"ui","summary":"ready"}]),
            ),
            (
                "blocked",
                json!([{"session":"fleet-api-1","name":"Import"}]),
            ),
            ("trust", json!([{"id":"9f86d081884c7d65","project":"api"}])),
        ];
        for (kind, items) in &checks {
            raw["needsYou"][*kind]["items"] = items.clone();
        }
        let value: Snapshot = serde_json::from_value(raw.clone()).unwrap();
        let shown = serde_json::to_value(value).unwrap();
        for (kind, items) in &checks {
            assert_eq!(&shown["needsYou"][*kind]["items"], items, "{kind}");
        }
        // An older daemon gives none of them: the window sees no empty one.
        raw["needsYou"]["trust"]["items"] = json!([{"project":"api"}]);
        let value: Snapshot = serde_json::from_value(raw).unwrap();
        let shown = serde_json::to_value(value).unwrap();
        assert_eq!(
            shown["needsYou"]["trust"]["items"],
            json!([{"project":"api"}])
        );
    }
}
