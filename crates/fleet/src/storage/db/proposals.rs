//! Proposals, effects and memory.
use super::*;

/// One proposal of the owner queue. `facts` is private text to digest, never to show.
pub(crate) struct OwnerRow {
    pub id: String,
    pub agent: String,
    pub project: Option<String>,
    pub unknown: bool,
    pub created_at: String,
    pub expires_at: String,
    pub facts: String,
}

impl Storage {
    /// `recordProposal`: the record and whether this call created it.
    pub fn record_proposal(
        &self,
        proposal: &NewProposal,
    ) -> Result<(ProposalRecord, bool), StorageError> {
        self.with("record proposal", |conn| {
            let changes = execute(
                conn,
                "INSERT OR IGNORE INTO proposals (id, agent, project, chain, digest, session_id, tool, args, summary, preconditions, status, created_at, expires_at, decided_at, decided_via) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                params![
                    proposal.id,
                    proposal.agent,
                    proposal.project,
                    proposal.chain,
                    proposal.digest,
                    proposal.session_id,
                    proposal.tool,
                    js_stringify(&proposal.args),
                    proposal.summary,
                    json_text(&proposal.preconditions)?,
                    proposal.status,
                    proposal.created_at,
                    proposal.expires_at,
                    proposal.decision.as_ref().map(|decision| decision.at.as_str()),
                    proposal.decision.as_ref().map(|decision| decision.via.as_str()),
                ],
            )?;
            let row = query_one(
                conn,
                "SELECT * FROM proposals WHERE agent = ? AND chain = ? AND digest = ?",
                params![proposal.agent, proposal.chain, proposal.digest],
                proposal_row,
            )?
            .ok_or_else(|| Failure::Storage(StorageError::new("storage: proposal row vanished")))?;
            Ok((row, changes == 1))
        })
    }

    pub fn proposal(&self, id: &str) -> Result<Option<ProposalRecord>, StorageError> {
        self.with("read proposal", |conn| {
            query_one(
                conn,
                "SELECT * FROM proposals WHERE id = ?",
                params![id],
                proposal_row,
            )
        })
    }

    pub fn expire_proposals(&self, at: &str) -> Result<(), StorageError> {
        self.with("expire proposals", |conn| {
            execute(
                conn,
                "UPDATE proposals SET status = 'expired' WHERE status = 'pending' AND expires_at <= ?",
                params![at],
            )?;
            Ok(())
        })
    }

    /// Every unknown effect and live pending proposal the owner decides, in
    /// `owner_queue` order. Nothing is expired or cut here.
    pub(crate) fn owner_rows(&self, now: &str) -> Result<Vec<OwnerRow>, StorageError> {
        self.with("read the owner rows", |conn| {
            query_all(
                conn,
                "SELECT id,agent,project,status='unknown' AS unknown,created_at,expires_at,
                    json_array(digest,tool,summary,status,created_at,expires_at,decider_at,
                        decided_at,attempts,external_ref,failure) AS facts
                 FROM proposals WHERE decider_at IS NOT NULL
                    AND (status='unknown' OR (status='pending' AND expires_at>?))
                 ORDER BY status='pending',expires_at,created_at,rowid",
                [now],
                |row| {
                    Ok(OwnerRow {
                        id: row.get("id")?,
                        agent: row.get("agent")?,
                        project: row.get("project")?,
                        unknown: row.get("unknown")?,
                        created_at: row.get("created_at")?,
                        expires_at: row.get("expires_at")?,
                        facts: row.get("facts")?,
                    })
                },
            )
        })
    }

    /// `decideProposal`: `status` is `Approved` or `Rejected`.
    pub fn decide_proposal(
        &self,
        id: &str,
        status: ProposalStatus,
        decision: &ProposalDecision,
    ) -> Result<bool, StorageError> {
        self.with("decide proposal", |conn| {
            Ok(execute(
                conn,
                "UPDATE proposals SET status = ?, decided_at = ?, decided_via = ?, reject_reason = ?, note = ? WHERE id = ? AND status = 'pending'",
                params![status, decision.at, decision.via, decision.reason, decision.note, id],
            )? == 1)
        })
    }

    pub fn approve_memory(
        &self,
        id: &str,
        decision: &ProposalDecision,
        change: &MemoryChange,
    ) -> Result<bool, StorageError> {
        self.with("approve memory change", |conn| {
            transaction(conn, true, || {
                let changes = execute(
                    conn,
                    "UPDATE proposals SET status = 'done', decided_at = ?, decided_via = ? WHERE id = ? AND status = 'pending'",
                    params![decision.at, decision.via, id],
                )?;
                if changes != 1 {
                    return Ok(false);
                }
                execute(
                    conn,
                    "INSERT INTO memory (id, scope, owner, text, created_at) VALUES (?, ?, ?, ?, ?)",
                    params![id, change.scope, change.owner, change.text, decision.at],
                )?;
                Ok(true)
            })
        })
    }

    pub fn approve_applied(
        &self,
        id: &str,
        decision: &ProposalDecision,
        external_ref: &str,
    ) -> Result<bool, StorageError> {
        self.with("approve applied proposal", |conn| {
            Ok(execute(
                conn,
                "UPDATE proposals SET status = 'done', decided_at = ?, decided_via = ?, external_ref = ? WHERE id = ? AND status = 'pending'",
                params![decision.at, decision.via, external_ref, id],
            )? == 1)
        })
    }

    /// `settleProposal`: `status` is `Done` or `Failed`.
    pub fn settle_proposal(
        &self,
        id: &str,
        status: ProposalStatus,
        at: &str,
        via: &str,
    ) -> Result<bool, StorageError> {
        self.with("settle proposal", |conn| {
            Ok(execute(
                conn,
                "UPDATE proposals SET status = ?, settled_at = ?, settled_via = ? WHERE id = ? AND status = 'unknown'",
                params![status, at, via, id],
            )? == 1)
        })
    }

    pub fn executable_proposals(&self) -> Result<Vec<ProposalRecord>, StorageError> {
        self.with("read executable proposals", |conn| {
            query_all(
                conn,
                "SELECT * FROM proposals WHERE status IN ('approved', 'executing') ORDER BY created_at, rowid",
                [],
                proposal_row,
            )
        })
    }

    /// `beginEffect`: the attempt number, `None` when the proposal is not
    /// approved or executing.
    pub fn begin_effect(&self, id: &str) -> Result<Option<i64>, StorageError> {
        self.with("commit effect intent", |conn| {
            query_value(
                conn,
                "UPDATE proposals SET status = 'executing', attempts = attempts + 1 WHERE id = ? AND status IN ('approved', 'executing') RETURNING attempts",
                params![id],
            )
        })
    }

    pub fn end_effect(
        &self,
        id: &str,
        status: EffectEnd,
        fields: &EffectFields,
        at: &str,
    ) -> Result<bool, StorageError> {
        self.with("record effect outcome", |conn| {
            Ok(execute(
                conn,
                "UPDATE proposals SET status = ?, external_ref = ?, failure = ?, settled_at = ? WHERE id = ? AND status = 'executing'",
                params![
                    status,
                    fields.external_ref,
                    fields.failure,
                    if status == EffectEnd::Unknown { None } else { Some(at) },
                    id,
                ],
            )? == 1)
        })
    }

    pub fn decision_queue(
        &self,
        project: Option<&str>,
        limit: i64,
    ) -> Result<Vec<ProposalRecord>, StorageError> {
        self.with("read the decision queue", |conn| match project {
            None => query_all(
                conn,
                "SELECT * FROM proposals WHERE status IN ('pending', 'unknown') ORDER BY created_at DESC, rowid DESC LIMIT ?",
                params![limit],
                proposal_row,
            ),
            Some(project) => query_all(
                conn,
                "SELECT * FROM proposals WHERE status IN ('pending', 'unknown') AND project = ? ORDER BY created_at DESC, rowid DESC LIMIT ?",
                params![project, limit],
                proposal_row,
            ),
        })
    }

    pub fn proposals_from(
        &self,
        agent: &str,
        limit: i64,
    ) -> Result<Vec<ProposalRecord>, StorageError> {
        self.with("read proposals from agent", |conn| {
            query_all(
                conn,
                "SELECT * FROM proposals WHERE agent = ? ORDER BY created_at DESC, rowid DESC LIMIT ?",
                params![agent, limit],
                proposal_row,
            )
        })
    }

    pub fn recent_proposals_from(
        &self,
        agent: &str,
        since: &str,
        limit: i64,
    ) -> Result<Vec<ProposalRecord>, StorageError> {
        self.with("read recent proposals from agent", |conn| {
            query_all(
                conn,
                &format!(
                    "SELECT * FROM proposals WHERE agent = ?1 \
                     AND (status IN ('pending', 'approved', 'executing', 'unknown') \
                          OR COALESCE({OUTCOME_AT}, created_at) > ?2) \
                     ORDER BY CASE WHEN status IN ('pending', 'approved', 'executing', 'unknown') THEN 0 ELSE 1 END, \
                              CASE WHEN status IN ('pending', 'approved', 'executing', 'unknown') THEN created_at \
                                   ELSE COALESCE({OUTCOME_AT}, created_at) END DESC, \
                              rowid DESC \
                     LIMIT ?3"
                ),
                params![agent, since, limit],
                proposal_row,
            )
        })
    }

    pub fn memory(
        &self,
        scope: MemoryScope,
        owner: &str,
        limit: i64,
    ) -> Result<Vec<MemoryEntry>, StorageError> {
        self.with("read memory", |conn| {
            memory_entries(conn, scope, owner, limit)
        })
    }

    /// The newest `limit` memory entries of `owner` in `scope` and how many entries
    /// `owner` holds in all, read in one transaction so an approval between the two
    /// reads cannot skew the count.
    pub fn memory_window(
        &self,
        scope: MemoryScope,
        owner: &str,
        limit: i64,
    ) -> Result<(Vec<MemoryEntry>, i64), StorageError> {
        self.with("read memory window", |conn| {
            transaction(conn, false, || {
                let entries = memory_entries(conn, scope, owner, limit)?;
                let total = query_value::<i64>(
                    conn,
                    "SELECT COUNT(*) FROM memory WHERE scope = ? AND owner = ?",
                    params![scope, owner],
                )?
                .unwrap_or(0);
                Ok((entries, total))
            })
        })
    }
}
