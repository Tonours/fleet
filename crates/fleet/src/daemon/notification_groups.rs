//! Subject identities shared by desktop batches and Slack event threads.
use super::interruptions::topic_root;
use crate::storage::db::{OwnerEvent, QuestionFrom, Storage, StorageError};
use serde_json::json;

pub fn question_subject(storage: &Storage, from: &QuestionFrom) -> Result<String, StorageError> {
    Ok(match from {
        QuestionFrom::Thread(id) => thread_subject(storage, id)?,
        QuestionFrom::Agent(name) => json!(["agent", name]).to_string(),
    })
}

fn thread_subject(storage: &Storage, id: &str) -> Result<String, StorageError> {
    let root = match storage.thread(id)? {
        Some(thread) => topic_root(storage, &thread)?.0.id,
        None => id.to_string(),
    };
    Ok(json!(["thread", root]).to_string())
}

pub fn event_subject(storage: &Storage, event: &OwnerEvent) -> Result<String, StorageError> {
    if let Some(thread) = &event.thread {
        return thread_subject(storage, thread);
    }
    if let (Some(repo), Some(number)) = (event.body["repo"].as_str(), event.body["number"].as_i64())
    {
        return Ok(json!(["pr", repo, number]).to_string());
    }
    Ok(json!(["event", event.kind.as_str(), event.subject]).to_string())
}
