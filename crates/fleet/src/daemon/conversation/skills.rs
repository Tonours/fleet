//! The skills that the owner can name in a message, for each harness of this host.
use crate::config::schema::HarnessKind;
use crate::daemon::{
    socket::{CallError, CallResult},
    tasks::read_harness_files,
};
use crate::harness::{skills::listed, transcripts::Homes};
use serde_json::{Value, json};

pub(crate) const METHOD: &str = "desktop-skills";

pub(in crate::daemon) async fn call(
    homes: Homes,
    home: String,
    params: Option<Value>,
) -> CallResult<Value> {
    if params.is_some_and(|params| params != json!({})) {
        return Err(CallError::range("Invalid desktop parameters"));
    }
    read_harness_files(move || {
        let of = |kind| listed(kind, &homes, &home);
        json!({"version": 1, "skills": {
            "claude": of(HarnessKind::Claude),
            "codex": of(HarnessKind::Codex),
            "pi": of(HarnessKind::Pi),
        }})
    })
    .await
}
