//! An owner watch observes a thread directly. It never wakes the worker.
use super::socket::{CallError, CallResult};
use crate::runtime::{PaneRuntime, Sound, code};
use crate::storage::db::{DesktopWatch, EventKind, OwnerEvent, Storage, StorageError, ThreadState};
use crate::time::iso_string;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub(super) enum Change {
    Policy {
        quiet: bool,
    },
    Stop {
        conversation: String,
    },
    Start {
        conversation: String,
        thread: String,
        deadline: Option<i64>,
        source: Option<String>,
        action: Option<String>,
    },
}

pub(super) fn change(db: &Storage, input: Change, at: i64) -> CallResult<()> {
    match input {
        Change::Policy { quiet } => db.set_desktop_quiet(quiet)?,
        Change::Stop { conversation } => db.update_watch(&conversation, "stopped", at)?,
        Change::Start {
            conversation,
            thread,
            deadline,
            source,
            action,
        } => {
            let invalid = || {
                CallError::range(
                    "Watch requires a live mission and a documented deadline or no deadline",
                )
            };
            let valid = |text: &str| {
                !text.trim().is_empty()
                    && text.encode_utf16().count() <= 100
                    && !text.contains(char::is_control)
            };
            match (deadline, source.as_deref(), action.as_deref()) {
                (Some(d), Some(s), Some(a))
                    if d > at && d <= at + 315_360_000_000 && valid(s) && valid(a) => {}
                (None, None, None) => {}
                _ => return Err(invalid()),
            }
            let (label, _) = db.conversation(&conversation)?.ok_or_else(invalid)?;
            let row = db.thread(&thread)?.ok_or_else(invalid)?;
            let watches = db.desktop_watches()?;
            if !matches!(
                row.state,
                ThreadState::Starting
                    | ThreadState::Working
                    | ThreadState::Blocked
                    | ThreadState::Sleeping
            ) || db.desktop_alias(&format!("thread:{thread}"))?.as_deref() != Some(&conversation)
                || watches.len() >= 100
                || watches.iter().any(|w| w.conversation == conversation)
            {
                return Err(invalid());
            }
            db.activate_watch(&DesktopWatch {
                conversation,
                thread,
                label,
                deadline,
                source,
                action,
                checked: at,
                success: at,
                state: "active".into(),
                alert: None,
            })?;
        }
    }
    Ok(())
}

pub(super) fn operational(event: &OwnerEvent) -> bool {
    match event.kind {
        EventKind::Spend | EventKind::Budget => true,
        EventKind::Report => super::interruptions::is_routine_report(event),
        EventKind::Ready
        | EventKind::Approved
        | EventKind::Feedback
        | EventKind::Conflict
        | EventKind::Ended
        | EventKind::Red
        | EventKind::Pane
        | EventKind::Thread
        | EventKind::Ticket => false,
    }
}

pub(super) fn incident(chain: &str) -> bool {
    super::slack::quiet::class_of_question(chain) != "question"
}

pub(super) async fn check_watches(
    db: &Storage,
    runtime: &dyn PaneRuntime,
    now: &dyn Fn() -> i64,
    stopped: &std::cell::Cell<bool>,
) -> Result<(), StorageError> {
    // Re-read after each await so a stop, replacement or policy change takes effect.
    let mut attempted = std::collections::HashSet::new();
    while !stopped.get() {
        let watches = db.desktop_watches()?;
        if !watches
            .iter()
            .any(|w| w.state != "complete" && !attempted.contains(&w.conversation))
        {
            break;
        }
        let next = db.snapshot(true, || -> Result<_, StorageError> {
            let mut next = None;
            for watch in watches {
                if watch.state == "complete" || !attempted.insert(watch.conversation.clone()) {
                    continue;
                }
                let at = now();
                let state = db.thread(&watch.thread)?.map(|t| t.state);
                let status = match state {
                    None => "missing",
                    Some(ThreadState::Resolved) => "complete",
                    Some(ThreadState::Failed) => "failed",
                    _ => "active",
                };
                db.update_watch(&watch.conversation, status, at)?;
                if let (Some(due), Some(source), Some(action)) =
                    (watch.deadline, watch.source, watch.action)
                    && state == Some(ThreadState::Blocked)
                    && (0..=3600000).contains(&(due - at))
                    && watch.alert.is_none()
                    && db.desktop_quiet()?
                    && db.reserve_alert(&watch.conversation, due)?
                {
                    let body = format!("{} · {} · {}", iso_string(due), source, action);
                    next = Some((
                        watch.conversation,
                        due,
                        format!("Échéance menacée · {}", watch.label),
                        body,
                    ));
                    break;
                }
            }
            Ok(next)
        })?;
        let Some((id, due, title, body)) = next else {
            break;
        };
        match runtime
            .notification_show_with_heading(
                &title,
                &body,
                Sound::Request,
                Some((&title, "Fleet")),
                None,
            )
            .await
        {
            Ok(()) => db.settle_alert(&id, due, true)?,
            Err(e)
                if matches!(
                    e.code.as_str(),
                    code::NOTIFICATION_NOT_STARTED
                        | code::UNSUPPORTED
                        | "refused"
                        | "notification_unavailable"
                ) =>
            {
                db.settle_alert(&id, due, false)?
            }
            // A timeout or generic process failure does not prove non-delivery.
            Err(_) => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::open_storage;
    use serde_json::json;
    #[test]
    fn desktop_policy_keeps_operating_incidents_separate_from_work() {
        let mut event = OwnerEvent {
            id: "id".into(),
            kind: EventKind::Ready,
            subject: "pr".into(),
            body: json!({}),
            thread: None,
            outcome: None,
            acted_at: None,
            created_at: "today".into(),
            closed_at: None,
        };
        for kind in [
            EventKind::Ready,
            EventKind::Approved,
            EventKind::Feedback,
            EventKind::Red,
            EventKind::Conflict,
            EventKind::Ended,
            EventKind::Pane,
            EventKind::Thread,
            EventKind::Ticket,
            EventKind::Report,
        ] {
            event.kind = kind;
            assert!(!operational(&event));
        }
        event.subject = format!("{}test", crate::storage::db::ROUTINE_SUBJECT);
        assert!(operational(&event));
        for kind in [EventKind::Budget, EventKind::Spend] {
            event.kind = kind;
            assert!(operational(&event));
        }
        assert!(incident("review-failed:1") && incident("autofix-stopped:x"));
        assert!(!incident("ordinary"));
    }

    #[test]
    fn watch_activation_requires_a_matching_live_source_and_can_be_stopped() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("db");
        let db = open_storage(&path).unwrap();
        db.bind_conversation("m", Some("t"), "ticket:T", "Z", 0)
            .unwrap();
        let start = |action: &str| {
            change(
                &db,
                Change::Start {
                    conversation: "m".into(),
                    thread: "t".into(),
                    deadline: Some(100),
                    source: Some("ticket".into()),
                    action: Some(action.into()),
                },
                2,
            )
        };
        assert!(start("Review").is_err());
        assert!(db.desktop_watches().unwrap().is_empty());
        rusqlite::Connection::open(path).unwrap().execute("INSERT INTO threads (id,project,slug,dir,task,state,created_by,created_at,updated_at) VALUES ('t','api','z','/tmp','read','working','owner','2026','2026')",[]).unwrap();
        assert!(start(" ").is_err());
        assert!(start(&"界".repeat(101)).is_err());
        start(&"界".repeat(100)).unwrap();
        assert_eq!(db.desktop_watches().unwrap()[0].success, 2);
        change(
            &db,
            Change::Stop {
                conversation: "m".into(),
            },
            3,
        )
        .unwrap();
        assert!(db.desktop_watches().unwrap().is_empty());
    }
}
