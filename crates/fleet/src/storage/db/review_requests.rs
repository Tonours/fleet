//! Outgoing requests on the owner's PRs. Incoming reviews have a
//! different lifecycle. The generation advances even on a failed post.
use super::*;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Audience {
    pub key: String,
    pub kind: String,
    pub id: String,
    pub name: String,
    pub private: bool,
    pub shared: bool,
    pub team: String,
    pub workspace: String,
    pub bot: String,
    pub sender: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct Delegation {
    pub viewer: String,
    pub project: String,
    pub grant: String,
    pub branch: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Invitation {
    pub issue: String,
    pub repository: String,
    pub pull: String,
    pub head: String,
    pub seen: String,
    pub evidence: String,
    pub visibility: String,
    pub audience: Audience,
    pub message: String,
    pub scope: String,
    pub scope_version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delegation: Option<Delegation>,
    pub generation: i64,
    pub passed: usize,
    pub failed: usize,
    pub blocked: usize,
    pub untested: usize,
    pub outstanding: usize,
    pub missing: usize,
}

#[derive(Serialize)]
pub(crate) struct ReviewRequest {
    pub id: i64,
    pub repo: String,
    pub number: i64,
    pub operation: String,
    pub proposal: Invitation,
    pub state: String,
    pub confirmed: i64,
    pub dispatched: Option<i64>,
    pub channel: Option<String>,
    pub ts: Option<String>,
    pub reason: Option<String>,
    pub revoked: Option<i64>,
}

impl ReviewRequest {
    pub fn pending(&self) -> bool {
        matches!(self.state.as_str(), "reserved" | "unknown")
            || (self.state == "delivered" && self.revoked.is_none())
    }
}

pub(super) fn request(row: &Row<'_>) -> rusqlite::Result<ReviewRequest> {
    Ok(ReviewRequest {
        id: row.get("id")?,
        repo: row.get("repo")?,
        number: row.get("number")?,
        operation: row.get("operation")?,
        proposal: json_column(row, "proposal")?,
        state: row.get("state")?,
        confirmed: row.get("confirmed")?,
        dispatched: row.get("dispatched")?,
        channel: row.get("channel")?,
        ts: row.get("ts")?,
        reason: row.get("reason")?,
        revoked: row.get("revoked")?,
    })
}

impl Storage {
    pub(crate) fn review_write(
        &self,
        key: &str,
    ) -> Result<Option<(String, ReviewRequest)>, StorageError> {
        self.with("read review receipt", |c| {
            query_one(
                c,
                "SELECT w.digest,r.* FROM review_writes w
                 JOIN review_requests r ON r.operation=w.request WHERE w.operation=?",
                [key],
                |row| Ok((row.get(0)?, request(row)?)),
            )
        })
    }

    pub(crate) fn outgoing_reviews(
        &self,
        repo: &str,
        number: i64,
        before: i64,
        limit: i64,
    ) -> Result<Vec<ReviewRequest>, StorageError> {
        self.with("read outgoing review requests", |c| {
            query_all(
                c,
                "SELECT * FROM review_requests
                 WHERE repo=? AND number=? AND id<? ORDER BY id DESC LIMIT ?",
                params![repo, number, before, limit],
                request,
            )
        })
    }

    // The caller holds an immediate snapshot for the receipt check and the grant.
    pub(crate) fn reserve_review(
        &self,
        k: &proofs::Pull,
        p: &Invitation,
        key: &str,
        preview: &str,
        digest: &str,
        now: i64,
    ) -> Result<bool, StorageError> {
        self.with("reserve first review", |c| {
            if c.execute(
                "INSERT INTO review_requests (repo,number,operation,preview,proposal,state,confirmed)
                 SELECT ?1,?2,?3,?4,?5,'reserved',?6 WHERE
                    (SELECT coalesce(max(id),0) FROM review_requests WHERE repo=?1 AND number=?2)=?7
                 ON CONFLICT DO NOTHING",
                params![k.repo, k.number, key, preview, json_text(p)?, now, p.generation])? == 0 {
                return Ok(false);
            }
            c.execute("INSERT INTO review_writes VALUES(?1,?2,?1)", params![key, digest])?;
            if p.delegation.is_some() {
                c.execute("INSERT INTO review_tracking(request,issue,head) VALUES(?,?,?)",
                    params![key, p.issue, p.head])?;
            }
            Ok(true)
        })
    }

    pub(crate) fn cancel_review(&self, key: &str, reason: &str) -> Result<(), StorageError> {
        self.with("retire unposted confirmation", |c| {
            c.execute(
                "UPDATE review_requests SET state='cancelled',reason=?
                 WHERE operation=? AND state='reserved'",
                [reason, key],
            )?;
            Ok(())
        })
    }

    pub(crate) fn revoke_review(
        &self,
        target: &str,
        key: &str,
        digest: &str,
        now: i64,
    ) -> Result<(), StorageError> {
        self.with("withdraw review delegation", |c| {
            c.execute(
                "UPDATE review_requests SET revoked=coalesce(revoked,?),
                       reason=CASE state WHEN 'reserved' THEN 'withdrawn' ELSE reason END,
                       state=CASE state WHEN 'reserved' THEN 'cancelled' ELSE state END
                 WHERE operation=?",
                params![now, target],
            )?;
            c.execute(
                "INSERT INTO review_writes VALUES(?,?,?)",
                params![key, digest, target],
            )?;
            Ok(())
        })
    }

    pub(crate) fn dispatch_review(
        &self,
        key: &str,
        channel: &str,
        now: i64,
    ) -> Result<bool, StorageError> {
        self.with("claim first review post", |c| {
            Ok(c.execute(
                "UPDATE review_requests SET state='unknown',channel=?,dispatched=?
                 WHERE operation=? AND state='reserved' AND revoked IS NULL",
                params![channel, now, key],
            )? == 1)
        })
    }

    pub(crate) fn finish_review(
        &self,
        key: &str,
        state: &str,
        ts: Option<&str>,
        reason: Option<&str>,
    ) -> Result<(), StorageError> {
        self.with("record review delivery evidence", |c| {
            c.execute(
                "UPDATE review_requests SET state=?,ts=?,reason=?
                 WHERE operation=? AND state='unknown'",
                params![state, ts, reason, key],
            )?;
            Ok(())
        })
    }
}
