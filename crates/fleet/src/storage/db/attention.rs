use super::*;

#[derive(Serialize, Debug)]
pub struct DesktopWatch {
    pub conversation: String,
    pub thread: String,
    pub label: String,
    pub deadline: Option<i64>,
    pub source: Option<String>,
    pub action: Option<String>,
    pub checked: i64,
    pub success: i64,
    pub state: String,
    pub alert: Option<String>,
}

impl Storage {
    pub fn desktop_quiet(&self) -> Result<bool, StorageError> {
        self.with("read desktop policy", |c| {
            Ok(
                c.query_row("SELECT quiet FROM desktop_policy WHERE id=1", [], |r| {
                    r.get(0)
                })?,
            )
        })
    }

    pub fn set_desktop_quiet(&self, quiet: bool) -> Result<(), StorageError> {
        self.with("set desktop policy", |c| {
            c.execute("UPDATE desktop_policy SET quiet=? WHERE id=1", [quiet])?;
            Ok(())
        })
    }

    pub(crate) fn desktop_watches(&self) -> Result<Vec<DesktopWatch>, StorageError> {
        self.with("list desktop watches", |c| {
            query_all(
                c,
                "SELECT w.*,a.outcome FROM desktop_watches w
            LEFT JOIN desktop_alerts a USING(conversation,deadline)
            WHERE state!='stopped' ORDER BY w.deadline IS NULL,w.deadline,w.conversation",
                [],
                |r| {
                    Ok(DesktopWatch {
                        conversation: r.get("conversation")?,
                        thread: r.get("thread")?,
                        label: r.get("label")?,
                        deadline: r.get("deadline")?,
                        source: r.get("source")?,
                        action: r.get("action")?,
                        checked: r.get("checked")?,
                        success: r.get("success")?,
                        state: r.get("state")?,
                        alert: r.get("outcome")?,
                    })
                },
            )
        })
    }

    pub(crate) fn activate_watch(&self, w: &DesktopWatch) -> Result<(), StorageError> {
        self.with("activate watch", |c| {
            c.execute(
                "INSERT OR REPLACE INTO desktop_watches VALUES(?,?,?,?,?,?,?,?,'active')",
                params![
                    w.conversation,
                    w.thread,
                    w.label,
                    w.deadline,
                    w.source,
                    w.action,
                    w.checked,
                    w.success
                ],
            )?;
            Ok(())
        })
    }

    pub(crate) fn update_watch(&self, id: &str, state: &str, at: i64) -> Result<(), StorageError> {
        self.with("check watch",|c|{
            c.execute("UPDATE desktop_watches SET state=?1, checked=?2,
                success=CASE WHEN ?1 IN ('missing','failed','stopped') THEN success ELSE ?2 END WHERE conversation=?3",
                params![state,at,id])?;
            Ok(())
        })
    }

    pub(crate) fn reserve_alert(&self, id: &str, deadline: i64) -> Result<bool, StorageError> {
        self.with("claim deadline", |c| {
            Ok(c.execute(
                "INSERT OR IGNORE INTO desktop_alerts VALUES (?,?,'unknown')",
                params![id, deadline],
            )? == 1)
        })
    }

    pub(crate) fn settle_alert(
        &self,
        id: &str,
        deadline: i64,
        delivered: bool,
    ) -> Result<(), StorageError> {
        self.with("settle deadline", |c| {
            c.execute(
                if delivered {
                    "UPDATE desktop_alerts SET outcome='sent' WHERE conversation=? AND deadline=?"
                } else {
                    "DELETE FROM desktop_alerts WHERE conversation=? AND deadline=?"
                },
                params![id, deadline],
            )?;
            Ok(())
        })
    }
}
