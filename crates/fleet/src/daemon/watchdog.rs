use super::asks::{record, text, thread_activity};
use super::exchange::ExchangePanes;
use super::routing::source_id;
use super::socket::{CallError, CallResult};
use super::threads::Threads;
use crate::config::superagent::WatchdogConfig;
use crate::harness::transcripts::Homes;
use crate::peer::caller::Caller;
use crate::storage::db::{NewQuestion, QuestionFrom, Storage, ThreadState};
use crate::time::{iso_string, now_ms};
use crate::watchdog::{ObservationEvidence, Verdict, fingerprint, judgment, stability_key};
use serde_json::{Value, json};
use std::rc::Rc;

pub fn owner_only(caller: &Caller) -> CallResult<()> {
    if matches!(caller, Caller::Owner) {
        Ok(())
    } else {
        Err(CallError::refused(
            "watchdog methods require the OS owner process; fleet sessions and unknown callers are refused",
        ))
    }
}

pub async fn snapshot(
    storage: &Storage,
    panes: &dyn ExchangePanes,
    homes: &Homes,
    id: &str,
) -> CallResult<Value> {
    if storage.paused()? {
        return Ok(json!({"paused":true}));
    }
    let thread = storage
        .thread(id)?
        .ok_or_else(|| CallError::range("unknown watchdog thread"))?;
    let (pane, screen) = match &thread.session_id {
        Some(id)
            if storage
                .session(id)?
                .is_some_and(|session| session.ended_at.is_none()) =>
        {
            let pane = match panes.state(id.clone()).await? {
                super::panes::PaneStatus::Gone => "gone",
                super::panes::PaneStatus::Agent(state) => state.as_str(),
            };
            let screen = if pane == "gone" {
                String::new()
            } else {
                super::slack::redact::redact(&panes.read(id.clone(), "visible", 40, true).await?)
                    .chars()
                    .take(4000)
                    .collect()
            };
            (pane, screen)
        }
        _ => ("gone", String::new()),
    };
    let activity = thread_activity(storage, homes, id, &json!(pane), now_ms()).await?;
    let current = storage
        .thread(id)?
        .ok_or_else(|| CallError::range("watchdog thread disappeared"))?;
    if storage.paused()?
        || current.session_id != thread.session_id
        || current.updated_at != thread.updated_at
        || current.state != thread.state
    {
        return Err(CallError::other(
            "watchdog snapshot changed while reading; sample again",
        ));
    }
    let mut result = json!({"id":thread.id,"session":thread.session_id,"state":thread.state,
        "updatedAt":thread.updated_at,"task":thread.task.chars().take(1500).collect::<String>(),"pane":pane,"screen":screen,"activity":activity});
    result["fingerprint"] = json!(fingerprint(&result));
    Ok(result)
}

pub async fn report(
    storage: &Storage,
    panes: &dyn ExchangePanes,
    homes: &Homes,
    threads: &Rc<Threads>,
    config: &WatchdogConfig,
    caller: &Caller,
    params: Option<&Value>,
) -> CallResult<Value> {
    report_for_daemon(storage, panes, homes, threads, config, caller, params, false).await
}

#[allow(clippy::too_many_arguments)]
pub async fn report_for_daemon(
    storage: &Storage,
    panes: &dyn ExchangePanes,
    homes: &Homes,
    threads: &Rc<Threads>,
    config: &WatchdogConfig,
    caller: &Caller,
    params: Option<&Value>,
    has_interlocutor: bool,
) -> CallResult<Value> {
    owner_only(caller)?;
    if !config.enabled {
        return Err(CallError::refused("watchdog is disabled"));
    }
    let input = record(params)?;
    if input
        .keys()
        .any(|key| !["snapshot", "judgment", "observations"].contains(&key.as_str()))
    {
        return Err(CallError::range(
            "watchdog-report takes snapshot, judgment and observations",
        ));
    }
    let before = input
        .get("snapshot")
        .and_then(Value::as_object)
        .ok_or_else(|| CallError::range("watchdog snapshot must be an object"))?;
    let id = text(before, "id")?;
    let verdict = judgment(&input.get("judgment").unwrap_or(&Value::Null).to_string())
        .map_err(CallError::range)?;
    if !matches!(verdict.verdict, Verdict::Drift | Verdict::Stalled) {
        return Err(CallError::range(
            "only drift or stalled requires a watchdog report",
        ));
    }
    if storage.paused()? {
        return Ok(json!({"status":"paused"}));
    }
    let current = snapshot(storage, panes, homes, &id).await?;
    if current["paused"] == true {
        return Ok(json!({"status":"paused"}));
    }
    if stability_key(&current) != stability_key(&input["snapshot"])
        || current["session"] != input["snapshot"]["session"]
    {
        return Err(CallError::refused(
            "watchdog report is stale; sample the current session again",
        ));
    }
    let observations: ObservationEvidence =
        serde_json::from_value(input.get("observations").cloned().unwrap_or(Value::Null))
            .map_err(|_| CallError::range("watchdog report requires observation evidence"))?;
    observations
        .validate(&current, config, now_ms())
        .map_err(CallError::refused)?;
    let target = storage
        .thread(&id)?
        .ok_or_else(|| CallError::range("watchdog thread disappeared"))?;
    if !matches!(target.state, ThreadState::Working | ThreadState::Failed) {
        return Err(CallError::refused(
            "watchdog target is no longer working or failed",
        ));
    }
    if let Some(open) = storage.latest_question(&QuestionFrom::Thread(id.clone()), "watchdog")?
        && open.status == crate::storage::db::QuestionStatus::Open
    {
        return Ok(json!({"status":"already reported","question":open.id}));
    }
    let can_recover = config.recover
        && matches!(current["pane"].as_str(), Some("idle" | "done" | "gone"))
        && !storage.watchdog_held(&id)?
        && storage.open_thread_question(&id)?.is_none();
    let at = iso_string(now_ms());
    let key = source_id("watchdog", &id, &stability_key(&current));
    let claimed =
        storage.claim_watchdog_report(&key, &id, can_recover, config.max_recoveries, &at)?;
    if let Some(true) = claimed {
        let result=threads.handover_now(&Caller::Owner,Some(&json!({"id":id,"step":"Watchdog recovery: verify git status, the handoff note, existing jobs and external effect receipts before resuming the same task. Never repeat an external action without reconciliation."}))).await;
        if result.is_ok() {
            let _ = storage.record_autonomous(
                "thread",
                &id,
                &format!("watchdog-recovery:{key}"),
                Some(&id),
                Some(&target.project),
                Some(&target.slug),
                "Thread relancé automatiquement par le watchdog",
            );
            return Ok(json!({"status":"recovered","thread":id}));
        }
    }
    // With an interlocutor configured, leave `escalated_at = None` so the decider
    // (Chief of Staff) diagnoses and recovers first (ADR-0047). Without one, escalate immediately.
    let body = format!(
        "Watchdog: {} ({}) needs attention. {} Inspect its task and current session before deciding how to continue.",
        target.slug,
        target.id,
        super::slack::redact::redact(&verdict.reason)
    );
    let (question, _) = storage.record_question(&NewQuestion {
        id: format!("q{key}"),
        from: QuestionFrom::Thread(id.clone()),
        project: Some(target.project),
        chain: "watchdog".into(),
        digest: key,
        session_id: None,
        text: body.clone(),
        options: vec![],
        created_at: at.clone(),
    })?;
    if !has_interlocutor && question.escalated_at.is_none() {
        storage.escalate_question(&question.id, &body, None, &at)?;
    }
    let status = if claimed.is_none() {
        "already reported"
    } else if has_interlocutor {
        "queued"
    } else {
        "escalated"
    };
    Ok(json!({"status":status,"question":question.id}))
}
