//! Port of `test/fake-effect.ts`: an effect tool whose behavior the test
//! steers through flag files in a directory, and whose calls it reads back.

#![allow(dead_code)]

use fleet::storage::db::Precondition;
use fleet::tools::registry::{
    ApplyResult, CheckResult, EffectTool, LocalFuture, ReconcileResult, ToolEntry, ToolError,
};
use serde_json::{Value, json};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

pub const FAKE_EFFECT: &str = "fake.post";

#[derive(Debug, Clone, PartialEq)]
pub struct FakeCall {
    pub marker: String,
    pub args: Value,
}

pub fn fake_calls(dir: &Path) -> Vec<FakeCall> {
    let Ok(text) = fs::read_to_string(dir.join("calls.jsonl")) else {
        return Vec::new();
    };
    text.split('\n')
        .filter(|line| !line.is_empty())
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .map(|call| FakeCall {
            marker: call["marker"].as_str().unwrap_or_default().to_string(),
            args: call["args"].clone(),
        })
        .collect()
}

struct FakeEffect {
    dir: PathBuf,
}

impl FakeEffect {
    fn flag(&self, name: &str) -> bool {
        self.dir.join(name).exists()
    }

    async fn hold(&self, name: &str) {
        while self.flag(name) {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
}

impl EffectTool for FakeEffect {
    fn name(&self) -> &str {
        FAKE_EFFECT
    }

    fn check<'a>(
        &'a self,
        _args: &'a Value,
        preconditions: &'a [Precondition],
    ) -> LocalFuture<'a, Result<CheckResult, ToolError>> {
        Box::pin(async move {
            self.hold("hold-check").await;
            if self.flag("check-throws") {
                return Err(ToolError("the source is down".into()));
            }
            let heads: Value = fs::read_to_string(self.dir.join("heads.json"))
                .ok()
                .and_then(|text| serde_json::from_str(&text).ok())
                .unwrap_or_else(|| json!({}));
            for condition in preconditions {
                let Precondition::PrHead { repo, number, sha } = condition else {
                    continue;
                };
                let pr = format!("{repo}#{number}");
                let head = heads.get(&pr).and_then(Value::as_str);
                if head != Some(sha.as_str()) {
                    return Ok(CheckResult::Failed(format!(
                        "{pr} head is {}",
                        head.unwrap_or("unknown")
                    )));
                }
            }
            Ok(CheckResult::Ok)
        })
    }

    fn apply<'a>(
        &'a self,
        args: &'a Value,
        marker: &'a str,
    ) -> LocalFuture<'a, Result<ApplyResult, ToolError>> {
        Box::pin(async move {
            if self.flag("refuse-apply") {
                return Err(ToolError("the source refused".into()));
            }
            let n = fake_calls(&self.dir).len() + 1;
            let line = format!("{}\n", json!({ "marker": marker, "args": args }));
            let mut file = fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(self.dir.join("calls.jsonl"))
                .map_err(|error| ToolError(error.to_string()))?;
            file.write_all(line.as_bytes())
                .map_err(|error| ToolError(error.to_string()))?;
            self.hold("hold-apply").await;
            if self.flag("lose-reply") {
                return Err(ToolError("the reply was lost".into()));
            }
            Ok(ApplyResult {
                external_ref: format!("fake:{n}"),
            })
        })
    }

    fn reconcile<'a>(
        &'a self,
        _args: &'a Value,
        marker: &'a str,
    ) -> Option<LocalFuture<'a, Result<ReconcileResult, ToolError>>> {
        Some(Box::pin(async move {
            if self.flag("cannot-tell") {
                return Ok(ReconcileResult::CannotTell);
            }
            let found = fake_calls(&self.dir)
                .iter()
                .position(|call| call.marker == marker);
            Ok(match found {
                None => ReconcileResult::Absent,
                Some(index) => ReconcileResult::Applied(ApplyResult {
                    external_ref: format!("fake:{}", index + 1),
                }),
            })
        }))
    }
}

pub fn fake_effect(dir: impl Into<PathBuf>) -> ToolEntry {
    ToolEntry::Effect(Rc::new(FakeEffect { dir: dir.into() }))
}
