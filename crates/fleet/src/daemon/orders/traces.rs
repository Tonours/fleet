//! The local reader receives only candidate paths and the pane's own
//! time window. Neither the paths nor the pane's arguments enter a report.

use super::{Order, Orders};
use crate::daemon::socket::CallResult;
use crate::harness::transcripts::{Budget, TranscriptKind, cwd_forms, study_files};
use crate::storage::db::SessionRecord;
use crate::time::{iso_string, parse_ms};
use serde_json::{Value, json};
use std::io::Read;
use std::path::Path;

fn source(file: &Path) -> Option<Vec<u8>> {
    const MAX: u64 = 2 * 1024 * 1024;
    if !file.is_file() {
        return None;
    }
    let input = std::fs::File::open(file).ok()?;
    if !input.metadata().ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    if input.take(MAX + 1).read_to_end(&mut bytes).ok()? as u64 > MAX {
        return None;
    }
    Some(bytes)
}

fn digest(file: &Path) -> Option<String> {
    Some(crate::json::sha256_hex_of(&source(file)?))
}

/// Changes in the installed parser or measurement vocabulary affect the
/// evidence even when the entry point itself has not changed.
pub(super) fn reader_digest(script: &Path) -> Option<String> {
    // Node resolves relative imports from the real entry point, even when
    // the installed script is a link into another checkout.
    let script = script.canonicalize().ok()?;
    let bytes = source(&script)?;
    // The installed Etabli reader is a direct Node entry point. A wrapper
    // can choose an executable and modules we cannot identify from its path.
    let shebang = bytes.split(|byte| *byte == b'\n').next()?;
    if shebang != b"#!/usr/bin/env node" && shebang != b"#!/usr/bin/node" {
        return None;
    }
    let entry = crate::json::sha256_hex_of(&bytes);
    let lib = script.parent()?.join("lib");
    // Older readers have no library. An installed file that cannot be
    // measured (including a dangling link) invalidates the whole reading.
    match lib.symlink_metadata() {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Some(entry),
        Ok(_) if lib.is_dir() => {}
        _ => return None,
    }
    let mut modules = Vec::new();
    for name in [
        "factory-events.mjs",
        "factory-traces.mjs",
        "factory-metrics.mjs",
        "verified-usage.mjs",
    ] {
        let path = lib.join(name);
        modules.push(match path.symlink_metadata() {
            Ok(_) => Some(digest(&path)?),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(_) => return None,
        });
    }
    if modules.iter().all(Option::is_none) {
        return Some(entry);
    }
    Some(crate::json::sha256_hex(
        &json!([entry, modules]).to_string(),
    ))
}

/// Installed Markdown accepted by the trial runner. A partial tree has no
/// reliable fingerprint, even if some of the instructions could be read.
fn instructions(root: &Path) -> Option<String> {
    let mut pending = Vec::new();
    for name in ["claude/claude-global.md", "workflow", "skills/shared"] {
        let path = root.join(name);
        match path.symlink_metadata() {
            Ok(_) => pending.push(path),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                let parent = path.parent()?;
                match parent.symlink_metadata() {
                    Ok(_) if parent.is_dir() => (),
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
                    _ => return None,
                }
            }
            Err(_) => return None,
        }
    }
    let mut remaining = 512usize;
    let mut bytes = 4 * 1024 * 1024u64;
    let mut files = std::collections::BTreeMap::new();
    while let Some(path) = pending.pop() {
        let meta = path.symlink_metadata().ok()?;
        if meta.is_dir() {
            for entry in path.read_dir().ok()? {
                remaining = remaining.checked_sub(1)?;
                pending.push(entry.ok()?.path());
            }
        } else if !meta.is_file() {
            return None;
        } else if path.extension().is_some_and(|ext| ext == "md") {
            bytes = bytes.checked_sub(meta.len())?;
            let relative = path.strip_prefix(root).ok()?.to_str()?;
            files.insert(relative.to_owned(), digest(&path)?);
        }
    }
    (!files.is_empty()).then(|| crate::json::sha256_hex(&json!(files).to_string()))
}

#[test]
fn dangling_instruction_roots_never_produce_a_partial_fingerprint() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir(root.join("skills")).unwrap();
    std::fs::create_dir(root.join("claude")).unwrap();
    let global = root.join("claude/claude-global.md");
    std::fs::write(&global, "global rules").unwrap();
    assert!(instructions(root).is_some());
    for path in [root.join("workflow"), root.join("skills/shared")] {
        std::os::unix::fs::symlink("missing", &path).unwrap();
        assert!(instructions(root).is_none());
        std::fs::remove_file(path).unwrap();
    }
    let skills = root.join("skills");
    std::fs::remove_dir(&skills).unwrap();
    assert!(instructions(root).is_some());
    std::os::unix::fs::symlink("missing", &skills).unwrap();
    assert!(instructions(root).is_none());
}

impl Orders {
    pub(super) fn provenance(&self, recipe: &str) -> Value {
        let root = self.etabli().ok();
        let scripts = root.as_ref().map(|root| root.join("scripts"));
        json!({
            "fleet":env!("CARGO_PKG_VERSION"),"recipe":recipe,
            "rules":root.as_deref().and_then(instructions),
            "recipeFile":digest(&self.workflow.join("runtime/factory-recipe.json")),
            "routing":digest(&self.workflow.join("runtime/model-routing.json")),
            "study":scripts.as_ref().and_then(|dir| reader_digest(&dir.join("factory-study"))),
            "reviewer":scripts.as_ref().and_then(|dir| digest(&dir.join("run-reviewer")))
        })
    }

    pub(super) fn windows(
        &self,
        order: &Order,
        sessions: &[SessionRecord],
    ) -> CallResult<(Vec<Value>, usize)> {
        let mut windows = Vec::new();
        let Some(closed) = order.closed_at.as_deref() else {
            return Ok((windows, 0));
        };
        'panes: for pane in sessions {
            let Some(cwd) = pane.cwd.as_deref() else {
                continue;
            };
            let to = pane.ended_at.as_deref().unwrap_or(closed).min(closed);
            let from = pane.started_at.as_str();
            let Some(end) = parse_ms(to) else {
                continue;
            };
            if windows.len() >= 32
                || from > to
                || parse_ms(from).is_none()
                || TranscriptKind::parse(&pane.harness).is_none()
                || !Path::new(cwd).is_absolute()
            {
                continue;
            }
            let Some(launch) = pane
                .launch
                .as_deref()
                .and_then(|v| serde_json::from_str::<Value>(v).ok())
            else {
                continue;
            };
            let Some(home) = launch_home(&launch) else {
                continue;
            };
            let forms = cwd_forms(cwd);
            let mut handover = None;
            for (other, overlaps) in self.storage.concurrent_session_dirs(pane, to)? {
                if !cwd_forms(&other).iter().any(|path| forms.contains(path)) {
                    continue;
                }
                if overlaps || from == to {
                    continue 'panes;
                }
                // The reader includes both endpoints. Give the boundary
                // millisecond to the pane that is starting there.
                handover = Some(iso_string(end - 1));
            }
            let to = handover.as_deref().unwrap_or(to);
            let requested = (launch["harness"]["kind"] == pane.harness)
                .then(|| launch["harness"]["model"].as_str())
                .flatten();
            windows.push(
                json!({"harness":pane.harness,"cwd":cwd,"from":from,"to":to,"home":home,
                "requestedModel":requested,"profile":pane.profile,"mode":pane.mode}),
            );
        }
        let omitted = sessions.len() - windows.len();
        Ok((windows, omitted))
    }

    pub(super) async fn locate(&self, mut input: Value) -> Result<Value, String> {
        let _reading = self.reading.lock().await;
        tokio::task::spawn_blocking(move || {
            let mut budget = Budget {
                file_bytes: 16 * 1024 * 1024,
                left: 128 * 1024 * 1024,
            };
            for order in input["orders"].as_array_mut().into_iter().flatten() {
                for pane in order["windows"].as_array_mut().into_iter().flatten() {
                    pane["files"] = json!(candidates(pane, &mut budget));
                }
            }
            input
        })
        .await
        .map_err(|error| format!("could not locate study traces: {error}"))
    }
}

fn launch_home(launch: &Value) -> Option<&str> {
    // Historical discovery requires the effective home recorded at launch.
    let home = match launch.get("home") {
        None | Some(Value::Null) => launch["traceHome"].as_str()?,
        Some(value) => value.as_str()?,
    };
    Path::new(home).is_absolute().then_some(home)
}

fn candidates(pane: &Value, budget: &mut Budget) -> Option<Vec<String>> {
    study_files(
        TranscriptKind::parse(pane["harness"].as_str()?)?,
        pane["cwd"].as_str()?,
        pane["home"].as_str()?,
        parse_ms(pane["from"].as_str()?)?,
        parse_ms(pane["to"].as_str()?)?,
        budget,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_study_requires_a_home_recorded_at_launch() {
        assert_eq!(
            launch_home(&json!({"home":null,"traceHome":"/original"})),
            Some("/original")
        );
        assert_eq!(
            launch_home(&json!({"traceHome":"/original"})),
            Some("/original")
        );
        assert_eq!(
            launch_home(&json!({"home":"/recorded","traceHome":"/ignored"})),
            Some("/recorded")
        );
        for launch in [
            Value::Null,
            json!({}),
            json!({"home":null}),
            json!({"home":42}),
            json!({"home":"relative"}),
            json!({"home":null,"traceHome":"relative"}),
        ] {
            assert_eq!(launch_home(&launch), None, "{launch}");
        }
    }
}
