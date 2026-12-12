//! Desktop plans belong to a Linear issue, never to a particular session.
//! Mutations are composed by the owner RPC inside an immediate snapshot.
use super::*;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Idea {
    pub title: String,
    pub team: String,
    pub problem: String,
    pub criteria: String,
    pub scope: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Mission {
    pub id: String,
    pub identifier: Option<String>,
    pub managed: bool,
    pub paused: bool,
    pub abandoned: bool,
    pub revision: i64,
    pub creation: Option<Idea>,
    pub delivery: String,
    pub operation: Option<String>,
    pub observed: Option<String>,
    pub status: Option<String>,
    pub observed_title: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Proposal {
    pub result: String,
    pub scope: String,
    pub risks: String,
    pub checks: String,
    pub unknowns: String,
    pub detail: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MissionPlan {
    pub issue: String,
    pub revision: i64,
    pub operation: String,
    pub context: String,
    pub ticket_revision: i64,
    pub start: i64,
    pub branch: String,
    pub repo: String,
    pub destination: Option<String>,
    pub feedback: Option<String>,
    pub content: Option<Proposal>,
    pub fingerprint: Option<String>,
    pub state: String,
    pub approved: Option<String>,
    pub author: Option<String>,
}

impl MissionPlan {
    pub fn marker(&self) -> String {
        format!(
            "Fleet-plan {} {} {} {}",
            self.issue,
            self.revision,
            self.context,
            self.fingerprint.as_deref().unwrap_or("-")
        )
    }
}

pub struct MissionReceipt {
    pub digest: String,
    pub issue: String,
    pub outcome: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct MissionBinding {
    pub issue: String,
    pub thread: String,
    pub grant: String,
    pub role: String,
}

fn binding(r: &Row<'_>) -> rusqlite::Result<MissionBinding> {
    Ok(MissionBinding {
        issue: r.get("issue")?,
        thread: r.get("thread")?,
        grant: r.get("grant_id")?,
        role: r.get("role")?,
    })
}

impl Storage {
    pub(crate) fn mission(&self, id: &str) -> Result<Option<Mission>, StorageError> {
        self.with("read mission", |c| {
            query_one(
                c,
                "SELECT data FROM desktop_missions WHERE issue=?",
                [id],
                |r| json_column(r, "data"),
            )
        })
    }

    pub(crate) fn missions(&self) -> Result<Vec<Mission>, StorageError> {
        self.with("list missions", |c| {
            query_all(
                c,
                "SELECT data FROM desktop_missions ORDER BY changed DESC,rowid DESC LIMIT 100",
                [],
                |r| json_column(r, "data"),
            )
        })
    }

    pub(crate) fn save_mission(&self, m: &Mission, at: &str) -> Result<(), StorageError> {
        self.with("save mission", |c| {
            c.execute(
                "INSERT INTO desktop_missions VALUES(?,?,?,?) ON CONFLICT(issue) DO UPDATE SET
                data=excluded.data,identifier=excluded.identifier,changed=excluded.changed",
                params![m.id, m.identifier, json_text(m)?, at],
            )?;
            Ok(())
        })
    }

    /// Background observations do not reorder the owner's mission list.
    pub(crate) fn refresh_mission(&self, m: &Mission) -> Result<(), StorageError> {
        self.with("refresh mission", |c| {
            c.execute(
                "UPDATE desktop_missions SET data=?,identifier=? WHERE issue=?",
                params![json_text(m)?, m.identifier, m.id],
            )?;
            Ok(())
        })
    }

    pub(crate) fn mission_receipt(&self, op: &str) -> Result<Option<MissionReceipt>, StorageError> {
        self.with("read mission receipt", |c| {
            query_one(
                c,
                "SELECT * FROM mission_operations WHERE operation=?",
                [op],
                |r| {
                    Ok(MissionReceipt {
                        digest: r.get("digest")?,
                        issue: r.get("issue")?,
                        outcome: r.get("outcome")?,
                    })
                },
            )
        })
    }

    pub(crate) fn reserve_mission(
        &self,
        op: &str,
        digest: &str,
        id: &str,
        action: &str,
        outcome: &str,
        at: &str,
    ) -> Result<(), StorageError> {
        self.with("reserve mission action", |c| {
            c.execute(
                "INSERT INTO mission_operations VALUES(?,?,?,?,?,?)",
                params![op, digest, id, action, outcome, at],
            )?;
            Ok(())
        })
    }

    pub(crate) fn finish_mission_op(&self, op: &str, outcome: &str) -> Result<(), StorageError> {
        self.with("finish mission action", |c| {
            c.execute(
                "UPDATE mission_operations SET outcome=? WHERE operation=?",
                params![outcome, op],
            )?;
            Ok(())
        })
    }

    pub(crate) fn mission_plan(&self, id: &str) -> Result<Option<MissionPlan>, StorageError> {
        self.with("active mission plan", |c| {
            query_one(
                c,
                "SELECT data FROM mission_plans WHERE issue=? ORDER BY revision DESC LIMIT 1",
                [id],
                |r| json_column(r, "data"),
            )
        })
    }

    pub(crate) fn approved_branch(
        &self,
        issue: &str,
        repo: Option<&str>,
        branch: Option<&str>,
    ) -> Result<bool, StorageError> {
        self.with("approved mission branch", |c| {
            Ok(c.query_row(
                "SELECT EXISTS(SELECT 1 FROM mission_plans WHERE issue=? AND
                json_extract(data,'$.approved') IS NOT NULL AND json_extract(data,'$.repo')=?
                AND json_extract(data,'$.branch')=?)",
                params![issue, repo, branch],
                |r| r.get(0),
            )?)
        })
    }

    pub(crate) fn last_proposal(
        &self,
        issue: &str,
        context: &str,
    ) -> Result<Option<Proposal>, StorageError> {
        self.with("last complete proposal", |c| {
            let previous: Option<MissionPlan> = query_one(
                c,
                "SELECT data FROM mission_plans WHERE issue=? AND json_extract(data,'$.context')=?
                 AND json_extract(data,'$.content') IS NOT NULL ORDER BY revision DESC LIMIT 1",
                params![issue, context],
                |r| json_column(r, "data"),
            )?;
            Ok(previous.and_then(|p| p.content))
        })
    }

    pub(crate) fn mission_history(
        &self,
        id: &str,
        before: i64,
    ) -> Result<Vec<MissionPlan>, StorageError> {
        self.with("read mission history",|c|query_all(c,"SELECT data FROM mission_plans WHERE issue=? AND revision<? ORDER BY revision DESC LIMIT 10",params![id,before],|r|json_column(r,"data")))
    }

    pub(crate) fn save_mission_plan(&self, p: &MissionPlan) -> Result<(), StorageError> {
        self.with("save mission plan",|c|{
            c.execute("INSERT INTO mission_plans VALUES (?,?,?) ON CONFLICT(issue,revision) DO UPDATE SET data=excluded.data",params![p.issue,p.revision,json_text(p)?])?;
            Ok(())
        })
    }

    pub(crate) fn mission_binding(
        &self,
        thread: &str,
    ) -> Result<Option<MissionBinding>, StorageError> {
        self.with("read mission binding", |c| {
            query_one(
                c,
                "SELECT * FROM mission_threads WHERE thread=?",
                [thread],
                binding,
            )
        })
    }

    pub(crate) fn mission_threads(&self, id: &str) -> Result<Vec<MissionBinding>, StorageError> {
        self.with("read mission threads", |c| {
            query_all(
                c,
                "SELECT * FROM mission_threads WHERE issue=? ORDER BY rowid DESC",
                [id],
                binding,
            )
        })
    }

    pub(crate) fn mission_prs(&self, id: &str) -> Result<Vec<Value>, StorageError> {
        self.with("read mission PRs",|c|query_all(c,"SELECT thread,url,number,state FROM mission_prs WHERE issue=? ORDER BY rowid DESC LIMIT 100",[id],|r|
            Ok(serde_json::json!({"thread":r.get::<_,String>(0)?,"url":r.get::<_,String>(1)?,"number":r.get::<_,i64>(2)?,"state":r.get::<_,String>(3)?}))))
    }

    pub(crate) fn authorize_mission_start(
        &self,
        id: &str,
        chain: &str,
        digest: &str,
        at: &str,
    ) -> Result<bool, StorageError> {
        self.with("authorize mission start",|c|{
        if !exists(c,"SELECT 1 FROM questions WHERE id=? AND chain=? AND digest=? AND session_id IS NULL AND from_agent IS NOT NULL",params![id,chain,digest])? {return Ok(false)}
        write_answer(c,id,&QuestionAnswer{key:Some("go".into()),text:None,at:at.into()},Some("owner"))
        })
    }
}

impl Storage {
    pub(crate) fn interrupt_planning(&self) -> Result<(), StorageError> {
        self.snapshot(true,||{
            self.with("recover interrupted mission plans",|c|{
                c.execute("UPDATE mission_plans SET data=json_set(data,'$.state','interrupted') WHERE json_extract(data,'$.state')='preparing'",[])?;
                c.execute("UPDATE mission_operations SET outcome='interrupted' WHERE outcome='preparing'",[])?;
                Ok(())
            })
        })
    }

    pub(crate) fn release_mission_start(
        &self,
        t: &TicketRecord,
        at: &str,
    ) -> Result<bool, StorageError> {
        self.set_ticket_if(
            &t.id,
            TicketState::Starting,
            t.revision,
            &TicketPatch {
                state: Some(TicketState::Queued),
                starting_at: Some(None),
                specialist: Some(None),
                tick: Some(None),
                note: Some(Some("waiting for mission approval or resume".into())),
                ..Default::default()
            },
            at,
        )
    }
}

impl Storage {
    pub(crate) fn managed_identifier(&self, name: &str) -> Result<Option<String>, StorageError> {
        self.with("recognize managed ticket",|c|query_value(c,
            "SELECT m.issue FROM desktop_missions m LEFT JOIN tickets t ON m.issue=t.id WHERE coalesce(t.identifier,m.identifier)=? AND json_extract(m.data,'$.managed')=1 ORDER BY m.changed DESC,m.rowid DESC LIMIT 1",[name]))
    }

    /// Final prompt boundary after host and pane waits. The daemon checks
    /// the live project catalog separately at thread admission.
    pub(crate) fn mission_holds_thread(&self, thread: &str) -> Result<bool, StorageError> {
        let Some(link) = self.mission_binding(thread)? else {
            return Ok(false);
        };
        let Some(m) = self.mission(&link.issue)? else {
            return Ok(true);
        };
        let Some(t) = self.ticket(&m.id)? else {
            return Ok(true);
        };
        let Some(p) = self.mission_plan(&m.id)? else {
            return Ok(true);
        };
        let delegated = if let Some(key) = self.review_worker(thread)? {
            let Some(r) = self.current_review(&key)? else {
                return Ok(true);
            };
            if r.proposal.issue != m.id
                || !r.proposal.delegation.is_some_and(|pin| {
                    pin.grant == link.grant && pin.project == t.project && pin.branch == p.branch
                })
            {
                return Ok(true);
            }
            true
        } else {
            false
        };
        Ok(m.paused
            || m.abandoned
            || p.state != "approved"
            || p.marker() != link.grant
            || p.ticket_revision != t.revision
            || !(matches!(t.state, TicketState::Starting | TicketState::Started)
                || (delegated && t.state == TicketState::Done))
            || p.start != t.starts + i64::from(t.state == TicketState::Starting))
    }
}

impl Storage {
    pub(crate) fn mission_draining(&self, id: &str) -> Result<bool, StorageError> {
        let Some(link) = self.mission_binding(id)? else {
            return Ok(false);
        };
        Ok(self
            .ticket(&link.issue)?
            .is_none_or(|t| matches!(t.state, TicketState::Stopping | TicketState::Stopped))
            || self.mission(&link.issue)?.is_some_and(|m| m.abandoned)
            || self
                .mission_plan(&link.issue)?
                .is_none_or(|p| p.marker() != link.grant))
    }

    /// The caller holds the thread across pane cleanup. Never convert an
    /// active launch or a merely paused launch to a terminal state.
    pub(crate) fn cancel_mission_launch(&self, id: &str) -> Result<bool, StorageError> {
        self.snapshot(true,||{
            if !self.mission_draining(id)? {return Ok(false)}
            self.with("cancel undelivered mission launch",|conn|Ok(conn.execute(
                "UPDATE threads SET state='failed',session_id=NULL,error='mission stopped before handoff',updated_at=?
                WHERE id=? AND state='starting' AND NOT EXISTS (SELECT 1 FROM sessions WHERE thread=? AND ended_at IS NULL)",
                params![now(),id,id])?==1))
        })
    }
}
