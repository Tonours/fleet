use super::*;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutomationRun {
    pub automation: String,
    pub event: String,
    pub subject: String,
    pub outcome: String,
    pub detail: Option<String>,
    pub created_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub settled_at: Option<String>,
}

fn automation_run_row(row: &Row<'_>) -> rusqlite::Result<AutomationRun> {
    Ok(AutomationRun {
        automation: row.get("automation")?,
        event: row.get("event")?,
        subject: row.get("subject")?,
        outcome: row.get("outcome")?,
        detail: row.get("detail")?,
        created_at: row.get("created_at")?,
        action: row.get("action")?,
        settled_at: row.get("settled_at")?,
    })
}

pub enum AutomationResult<'a> {
    Completed,
    Refused(&'a str),
    Uncertain(&'a str),
    /// Nothing was done; the reservation and its claim go back to the event.
    Deferred(&'a str),
}

// An independent closure retires a hold. Only the PR dispatcher writes a start receipt.
fn reconcile(conn: &Connection, at: &str) -> Res<()> {
    execute(
        conn,
        "UPDATE automation_runs SET outcome = 'closed-unverified', detail = 'Event closed; action outcome unverified', settled_at = ? WHERE outcome = 'verify-needed' AND EXISTS (
             SELECT 1 FROM owner_events e WHERE e.id = automation_runs.event AND e.closed_at IS NOT NULL
         )",
        params![at],
    )?;
    Ok(())
}

pub(super) fn retry_hold_on(
    conn: &Connection,
    subject: &str,
    action: &str,
    own: Option<&str>,
) -> Res<Option<String>> {
    query_value(conn,
            "SELECT r.event FROM automation_runs r JOIN owner_events e ON e.id=r.event WHERE e.subject=?1
             AND r.action=?2 AND r.outcome IN ('reserved','verify-needed') AND r.event IS NOT ?3
             AND e.closed_at IS NULL LIMIT 1",params![subject,action,own])
}

impl Storage {
    fn automation_transaction<T>(
        &self,
        what: &str,
        body: impl FnOnce(&Connection) -> Res<T>,
    ) -> Result<T, StorageError> {
        self.with(what, |conn| transaction(conn, true, || body(conn)))
    }

    pub fn keep_automation_rules(&self, names: &[&str]) -> Result<(), StorageError> {
        self.with("keep automation rules", |conn| {
            execute(
                conn,
                "DELETE FROM automation_rules WHERE name NOT IN (SELECT value FROM json_each(?))",
                params![json_text(names)?],
            )
            .map(|_| ())
        })
    }

    pub fn automation_since(&self, name: &str, at: &str) -> Result<String, StorageError> {
        self.with("read automation rule", |conn| {
            execute(
                conn,
                "INSERT OR IGNORE INTO automation_rules (name, since) VALUES (?, ?)",
                params![name, at],
            )?;
            Ok(query_value(
                conn,
                "SELECT since FROM automation_rules WHERE name = ?",
                params![name],
            )?
            .unwrap_or_else(|| at.to_string()))
        })
    }

    pub fn shadow_automation(&self, run: &AutomationRun) -> Result<bool, StorageError> {
        self.with("shadow automation", |conn| {
            Ok(execute(
                conn,
                "INSERT INTO automation_runs (automation, event, subject, outcome, created_at, action) VALUES (?, ?, ?, 'shadowed', ?, ?) ON CONFLICT (automation,event) DO NOTHING",
                params![run.automation, run.event, run.subject, run.created_at, run.action],
            )? == 1)
        })
    }

    /// A normal PR poll also links an event to a branch owner. Only the dispatcher
    /// that validated or started its recipient can settle an interrupted start.
    pub fn confirm_pr_event_start(
        &self,
        event: &str,
        worker: &str,
        at: &str,
    ) -> Result<(), StorageError> {
        self.automation_transaction("confirm PR event start", |conn| {
            if execute(conn, "UPDATE owner_events SET thread=?2 WHERE id=?1 AND closed_at IS NULL
                AND kind IN ('red','feedback','conflict') AND (thread IS NULL OR thread=?2)",params![event,worker])? != 1 {
                return Err(Failure::Message("The PR event changed before its worker could be confirmed.".into()));
            }
            execute(conn,"UPDATE automation_runs SET outcome='acted',detail='Worker confirmed by PR dispatcher',settled_at=?2
                WHERE event=?1 AND action='start' AND outcome IN ('reserved','verify-needed')",params![event,at])?;
            execute(conn,BUMP_EVENT_POSTS,params![event])?;
            Ok(())
        })
    }

    /// A start deferred before admission gives back its reservation and the claim it
    /// set, so the rule tries again and the card shows its button.
    fn release_reserved(conn: &Connection, run: &AutomationRun) -> Res<()> {
        execute(
            conn,
            "DELETE FROM automation_runs WHERE automation=? AND event=? AND action=? AND outcome='reserved'",
            params![run.automation, run.event, run.action],
        )?;
        if execute(
            conn,
            "UPDATE owner_events SET acted_at=NULL WHERE id=? AND acted_at=? AND closed_at IS NULL AND id NOT IN (SELECT event FROM automation_runs WHERE outcome IN ('reserved','verify-needed'))",
            params![run.event, run.created_at],
        )? > 0
        {
            execute(conn, BUMP_EVENT_POSTS, params![run.event])?;
        }
        Ok(())
    }

    pub fn retry_hold(
        &self,
        subject: &str,
        action: &str,
        own: Option<&str>,
    ) -> Result<Option<String>, StorageError> {
        self.with("check retry hold", |conn| {
            retry_hold_on(conn, subject, action, own)
        })
    }

    pub fn reserve_automation(
        &self,
        run: &AutomationRun,
        stale: &str,
        since: &str,
        per_day: u32,
        per_subject: u32,
    ) -> Result<bool, StorageError> {
        self.automation_transaction("reserve automation", |conn| {
            if exists(conn, "SELECT 1 FROM fleet_state WHERE id = 1 AND paused = 1", [])? {
                return Ok(false);
            }
            let capped = exists(conn,
                "SELECT COUNT(*) FROM automation_runs
                 WHERE automation = ?1 AND (outcome IN ('reserved','verify-needed') OR (outcome NOT IN ('shadowed','acknowledged') AND created_at >= ?2))
                 HAVING COUNT(*) >= ?3 OR COUNT(*) FILTER (WHERE subject = ?4) >= ?5",
                params![run.automation, since, per_day, run.subject, per_subject])?;
            let already_handled = exists(conn,
                "SELECT 1 FROM automation_runs WHERE (event = ?1 AND (automation = ?2 OR outcome = 'acknowledged'))
                 OR (action=?3 AND action IN ('retry-thread','retry-ticket') AND outcome IN ('reserved','verify-needed')
                     AND event IN (SELECT h.id FROM owner_events h JOIN owner_events requested ON h.subject=requested.subject WHERE requested.id=?1 AND h.closed_at IS NULL))",
                params![run.event, run.automation,run.action])?;
            let tick_owned = run.action.as_deref() == Some("start") && specialist_pr::specialist_assignment(conn, &run.event)?.is_some();
            if capped || already_handled || tick_owned || !claim_owner_event(conn, &run.event, &run.created_at, stale)? {
                return Ok(false);
            }
            execute(
                conn,
                "INSERT INTO automation_runs (automation,event,subject,outcome,created_at,action) VALUES (?,?,?,'reserved',?,?)",
                params![run.automation, run.event, run.subject, run.created_at, run.action])?;
            Ok(true)
        })
    }

    pub fn finish_automation_run(
        &self,
        run: &AutomationRun,
        result: AutomationResult<'_>,
        at: &str,
    ) -> Result<(), StorageError> {
        self.automation_transaction("finish automation", |conn| {
            let (outcome, detail) = match result {
                AutomationResult::Deferred(_) => return Self::release_reserved(conn, run),
                AutomationResult::Completed if run.action.as_deref() == Some("start") => ("verify-needed", Some("PR dispatcher receipt pending")),
                AutomationResult::Completed => ("acted", None),
                AutomationResult::Refused(message) => ("failed", Some(message)),
                AutomationResult::Uncertain(message) => ("verify-needed", Some(message)),
            };
            if execute(conn, "UPDATE automation_runs SET outcome = ?, detail = ?, settled_at = ? WHERE automation = ? AND event = ? AND action = ? AND outcome = 'reserved'",
                params![outcome, detail, (outcome != "verify-needed").then_some(at), run.automation, run.event, run.action])? == 0 {
                return Ok(());
            }
            match outcome {
                "acted" => {
                    execute(conn, "UPDATE owner_events SET closed_at = ?, outcome = 'Relaunched' WHERE id = ? AND closed_at IS NULL", params![at, run.event])?;
                }
                "failed" => {
                    execute(conn, "UPDATE owner_events SET acted_at = NULL WHERE id = ? AND closed_at IS NULL", params![run.event])?;
                }
                _ => reconcile(conn, at)?,
            }
            execute(conn, BUMP_EVENT_POSTS, params![run.event])?;
            Ok(())
        })
    }

    /// Called once by daemon startup, before enabling any dispatch surface.
    pub fn recover_automation_runs(&self, at: &str) -> Result<(), StorageError> {
        self.automation_transaction("recover interrupted automations", |conn| {
            execute(conn, "UPDATE slack_posts SET rev = rev + 1 WHERE kind = 'event' AND closed_at IS NULL AND item IN (SELECT event FROM automation_runs WHERE outcome = 'reserved')", [])?;
            execute(conn, "UPDATE automation_runs SET outcome = 'verify-needed', detail = 'Daemon restarted during dispatch' WHERE outcome = 'reserved'", [])?;
            reconcile(conn, at)
        })
    }

    pub fn automation_needs_verification(&self, event: &str) -> Result<bool, StorageError> {
        self.with("read event automation hold", |conn| {
            exists(
                conn,
                "SELECT 1 FROM automation_runs WHERE event = ? AND outcome = 'verify-needed'",
                params![event],
            )
        })
    }

    pub fn reconcile_automation_runs(&self, at: &str) -> Result<(), StorageError> {
        self.automation_transaction("reconcile automations", |conn| reconcile(conn, at))
    }

    pub fn acknowledge_automation(
        &self,
        event: &str,
        at: &str,
    ) -> Result<Option<String>, StorageError> {
        self.automation_transaction("acknowledge automation", |conn| {
            reconcile(conn, at)?;
            if execute(conn, "UPDATE automation_runs SET outcome = 'acknowledged', detail = 'Owner acknowledged; outcome unverified', settled_at = ? WHERE event = ? AND outcome = 'verify-needed' AND EXISTS (SELECT 1 FROM owner_events WHERE id = automation_runs.event AND closed_at IS NULL)",
                params![at, event])? == 1 {
                execute(conn, "UPDATE owner_events SET acted_at = NULL WHERE id = ?", params![event])?;
                execute(conn, BUMP_EVENT_POSTS, params![event])?;
                return Ok(Some("acknowledged".into()));
            }
            query_value(conn, "SELECT outcome FROM automation_runs WHERE event = ? AND outcome <> 'shadowed' ORDER BY created_at DESC, rowid DESC LIMIT 1", params![event])
        })
    }

    pub fn automation_ran(&self, automation: &str, event: &str) -> Result<bool, StorageError> {
        self.with("read automation run", |conn| {
            exists(
                conn,
                "SELECT 1 FROM automation_runs WHERE automation = ? AND event = ?",
                params![automation, event],
            )
        })
    }

    pub fn automation_runs_since(&self, since: &str) -> Result<Vec<AutomationRun>, StorageError> {
        self.with("read automation runs", |conn| {
            query_all(
                conn,
                "SELECT * FROM automation_runs WHERE created_at >= ?1 OR settled_at >= ?1 OR outcome IN ('reserved','verify-needed') ORDER BY created_at DESC, rowid DESC",
                params![since],
                automation_run_row,
            )
        })
    }

    pub fn prune_automation_runs(&self, before: &str) -> Result<(), StorageError> {
        self.with("prune automation runs", |conn| {
            execute(
                conn,
                "DELETE FROM automation_runs WHERE created_at < ?1 AND COALESCE(settled_at,created_at) < ?1 AND outcome NOT IN ('reserved','verify-needed') AND event NOT IN (SELECT id FROM owner_events WHERE closed_at IS NULL)",
                params![before],
            )
            .map(|_| ())
        })
    }
}
