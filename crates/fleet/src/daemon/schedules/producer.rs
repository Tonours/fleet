//! The selected routine's producer owns its installed calendar and its transaction.
use crate::daemon::asks::{record, text};
use crate::daemon::projects::only;
use crate::daemon::socket::{CallError, CallResult};
use crate::exec::{ExecError, ExecOptions, exec_file};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub(super) fn failure(code: &'static str, message: &str) -> CallError {
    CallError::Producer(code, format!("{code}: {message}"))
}

fn revision(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn valid_description(v: &Value) -> bool {
    v.as_str().is_some_and(|s| {
        s.chars().count() <= 200
            && !s
                .chars()
                .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
    })
}

fn valid_slots(v: &Value) -> bool {
    v.as_array().is_some_and(|slots| {
        !slots.is_empty()
            && slots.iter().all(|s| {
                s.as_object().is_some_and(|m| {
                    m.keys()
                        .all(|k| matches!(k.as_str(), "hour" | "minute" | "weekday"))
                }) && s["hour"]
                    .as_u64()
                    .is_some_and(|h| h == 0 || (3..=23).contains(&h))
                    && s["minute"].as_u64().is_some_and(|m| m < 60)
                    && (s["weekday"].is_null() || s["weekday"].as_u64().is_some_and(|w| w <= 7))
            })
    })
}

fn valid_change(key: &str, value: &Value) -> bool {
    match key {
        "description" => valid_description(value),
        "slots" => valid_slots(value),
        _ => false,
    }
}

pub(in crate::daemon) fn edit_args(params: Option<&Value>) -> CallResult<(String, String, String)> {
    let p = record(params)?;
    only(&p, &["id", "revision", "changes"], "schedule-edit")?;
    let id = text(&p, "id")?;
    let rev = text(&p, "revision")?;
    if !revision(&rev) {
        return Err(failure(
            "invalid",
            "Use the revision returned when opening the routine.",
        ));
    }
    let changes = p
        .get("changes")
        .and_then(Value::as_object)
        .ok_or_else(|| failure("invalid", "Supply a changes object."))?;
    for (key, v) in changes {
        if !valid_change(key, v) {
            return Err(failure(
                "invalid",
                "Use a single-line description of up to 200 characters and valid daily or weekly calendar slots (00:00–00:59 or 03:00–23:59).",
            ));
        }
    }
    let bytes = serde_json::to_string(changes).expect("JSON values serialize");
    if bytes.len() > 8192 {
        return Err(failure(
            "invalid",
            "The changes exceed the routine manifest size.",
        ));
    }
    Ok((id, rev, bytes))
}

pub(in crate::daemon) struct Producer {
    entry: PathBuf,
    home: PathBuf,
    dir: PathBuf,
    name: String,
}

impl Producer {
    pub(super) fn registered(
        home: &Path,
        dir: &Path,
        name: &str,
        source: Option<&str>,
        label: Option<&str>,
    ) -> CallResult<Self> {
        if !home.is_absolute() || !dir.is_absolute() || !crate::sources::routines::valid_name(name)
        {
            return Err(failure(
                "unsupported",
                "This routine has no verified local producer.",
            ));
        }
        let entry = match (source, name, label) {
            (Some("native"), "fleet-improvement", Some("com.tonours.fleet-improvement")) => {
                home.join(".local/bin/fleet-improvement")
            }
            (Some("adopt" | "install"), _, Some(_)) if name != "fleet-improvement" => {
                home.join(".claude/scripts/routine/routine.sh")
            }
            _ => {
                return Err(failure(
                    "unsupported",
                    "The registered producer does not offer an editor for this routine.",
                ));
            }
        };
        Ok(Self {
            entry,
            home: home.into(),
            dir: dir.into(),
            name: name.into(),
        })
    }

    async fn command(&self, args: &[String], timeout_ms: u64) -> CallResult<Value> {
        let opts = ExecOptions {
            timeout_ms,
            max_buffer: 16384,
            stdin: Some(vec![]),
            env: Some(vec![
                ("HOME".into(), self.home.display().to_string()),
                (
                    "PATH".into(),
                    if cfg!(target_os = "linux") {
                        "/usr/bin:/bin:/usr/sbin:/sbin:/usr/local/bin"
                    } else {
                        "/usr/bin:/bin:/usr/sbin:/sbin:/opt/homebrew/bin"
                    }
                    .into(),
                ),
                ("ETABLI_ROUTINES_DIR".into(), self.dir.display().to_string()),
            ]),
            ..Default::default()
        };
        let result = tokio::time::timeout(
            Duration::from_millis(timeout_ms + 500),
            exec_file(
                self.entry.to_str().ok_or_else(|| {
                    failure("unsupported", "Cannot resolve the installed producer.")
                })?,
                args,
                &opts,
            ),
        )
        .await;
        let (output, ok) = match result {
            Ok(Ok(r)) => (r.stdout, true),
            Ok(Err(ExecError::Exited { stdout, .. })) => (stdout, false),
            Ok(Err(ExecError::Spawn { .. })) => {
                return Err(failure(
                    "unsupported",
                    "Install or update the owning routine producer to enable editing.",
                ));
            }
            _ => {
                return Err(failure(
                    "recovery",
                    "The producer did not reply in time or exceeded its output limit. Reopen the routine to verify the installed state.",
                ));
            }
        };
        let v: Value = serde_json::from_str(&output).unwrap_or(Value::Null);
        if v["status"] == "error" {
            let code = match v["code"].as_str() {
                Some("invalid") => "invalid",
                Some("conflict") => "conflict",
                Some("busy") => "busy",
                Some("unsupported") => "unsupported",
                Some("recovery") => "recovery",
                _ => "apply",
            };
            let msg = v["message"]
                .as_str()
                .filter(|m| !m.is_empty() && m.len() <= 512 && !m.chars().any(char::is_control))
                .unwrap_or("The owning producer refused the request.");
            return Err(failure(code, msg));
        }
        if !ok || !v.is_object() {
            return Err(failure(
                "unsupported",
                "The installed producer does not support this editor.",
            ));
        }
        Ok(v)
    }

    pub(in crate::daemon) async fn invoke(
        &self,
        edit: Option<(String, String)>,
    ) -> CallResult<Value> {
        if self.command(&["capabilities".into()], 4000).await?["routine_editor"].as_u64() != Some(1)
        {
            return Err(failure(
                "unsupported",
                "Update the owning producer to enable this editor.",
            ));
        }
        let writing = edit.is_some();
        let args = match edit {
            Some((rev, changes)) => vec!["edit".into(), self.name.clone(), rev, changes],
            None => vec!["editor".into(), self.name.clone()],
        };
        let reply = self
            .command(&args, if writing { 55_000 } else { 15_000 })
            .await?;
        let fields = &reply["fields"];
        if !reply["revision"].as_str().is_some_and(revision)
            || !valid_slots(&fields["slots"])
            || !valid_description(&fields["description"])
            || (writing && !matches!(reply["status"].as_str(), Some("applied" | "unchanged")))
        {
            return Err(failure(
                "recovery",
                "The producer returned an incomplete result. Reopen the routine to verify the installed state.",
            ));
        }
        let mut out = json!({"revision":reply["revision"],"fields":{"slots":fields["slots"],"description":fields["description"]}});
        if let Some(pending) = reply.get("pendingChanges") {
            if writing
                || !pending.as_object().is_some_and(|changes| {
                    !changes.is_empty()
                        && changes.iter().all(|(key, value)| valid_change(key, value))
                })
            {
                return Err(failure(
                    "recovery",
                    "Cannot verify the interrupted routine edit.",
                ));
            }
            out["pendingChanges"] = pending.clone();
        }
        if writing {
            out["status"] = reply["status"].clone();
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::PermissionsExt};

    #[tokio::test]
    async fn registered_writer_probes_before_edit_and_carries_only_owner_fields() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path();
        let dir = home.join("registry with spaces");
        fs::create_dir(&dir).unwrap();
        let producer = Producer::registered(
            home,
            &dir,
            "backup",
            Some("adopt"),
            Some("com.example.backup"),
        )
        .unwrap();
        let script = &producer.entry;
        fs::create_dir_all(script.parent().unwrap()).unwrap();
        fs::write(
            script,
            r#"#!/bin/sh
printf '%s\n' "$1" >> "$ETABLI_ROUTINES_DIR/calls"
case "$1" in
 capabilities) [ -f "$ETABLI_ROUTINES_DIR/new" ] || exit 2
   printf '{"routine_editor":1}\n' ;;
 editor) cat "$ETABLI_ROUTINES_DIR/reply" ;;
 edit) [ "$2" = backup ] || exit 9
   printf '%s' "$4" > "$ETABLI_ROUTINES_DIR/change"
   printf '{"status":"error","code":"conflict","message":"Manifest changed."}\n'
   exit 1 ;;
esac
"#,
        )
        .unwrap();
        fs::set_permissions(script, fs::Permissions::from_mode(0o700)).unwrap();
        let rev = "a".repeat(64);
        let changes = json!({"description":"Back up reports"}).to_string();
        assert!(
            producer
                .invoke(Some((rev.clone(), changes.clone())))
                .await
                .is_err()
        );
        assert_eq!(
            fs::read_to_string(dir.join("calls")).unwrap(),
            "capabilities\n"
        );
        fs::write(dir.join("new"), "").unwrap();
        fs::write(dir.join("reply"),json!({"revision":rev,"fields":{"slots":[{"hour":9,"minute":0,"weekday":null}],"description":"Archive"}}).to_string()).unwrap();
        assert_eq!(producer.invoke(None).await.unwrap()["revision"], rev);
        assert!(matches!(
            producer.invoke(Some((rev, changes.clone()))).await,
            Err(CallError::Producer("conflict", _))
        ));
        assert_eq!(fs::read_to_string(dir.join("change")).unwrap(), changes);
        assert!(
            Producer::registered(
                home,
                &dir,
                "foreign",
                Some("native"),
                Some("com.example.foreign")
            )
            .is_err()
        );
    }
}
