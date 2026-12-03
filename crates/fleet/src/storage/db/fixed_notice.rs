//! "C'est fixé" notices to a reviewer once the fix of their feedback is pushed and their
//! review threads are resolved (migration 74), and the reviewers' Slack ids.
use super::*;

/// One reviewer of one feedback event: told once, whatever the passes in between.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FixedNotice {
    pub repo: String,
    pub number: i64,
    /// The reviewer's GitHub login.
    pub reviewer: String,
    /// The feedback event: one notice per round of feedback.
    pub event: String,
    pub url: String,
    pub branch: String,
    pub thread: Option<String>,
    pub pushed_at: i64,
    /// `waiting`, `woken` (the thread was woken once on unresolved threads), `due`, `sent` or
    /// `skipped`.
    pub state: String,
    pub email: Option<String>,
    pub detail: Option<String>,
}

/// What fleet learned of a reviewer's Slack account.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ReviewerSlack {
    pub email: Option<String>,
    pub slack: Option<String>,
    /// Why no Slack user was found, when that is known for good.
    pub missing: Option<String>,
}

fn notice_row(row: &Row<'_>) -> rusqlite::Result<FixedNotice> {
    Ok(FixedNotice {
        repo: row.get("repo")?,
        number: row.get("number")?,
        reviewer: row.get("reviewer")?,
        event: row.get("event")?,
        url: row.get("url")?,
        branch: row.get("branch")?,
        thread: row.get("thread")?,
        pushed_at: row.get("pushed_at")?,
        state: row.get("state")?,
        email: row.get("email")?,
        detail: row.get("detail")?,
    })
}

impl Storage {
    /// Records new rounds; a round already known keeps its state.
    pub fn record_fixed_notices(
        &self,
        notices: &[FixedNotice],
        at: &str,
    ) -> Result<(), StorageError> {
        self.with("record fixed notices", |conn| {
            transaction(conn, true, || {
                for n in notices {
                    execute(conn, "INSERT OR IGNORE INTO fixed_notices(repo,number,reviewer,event,url,branch,thread,pushed_at,state,email,detail,updated_at) VALUES (?,?,?,?,?,?,?,?,?,?,?,?)",
                        params![n.repo, n.number, n.reviewer, n.event, n.url, n.branch, n.thread, n.pushed_at, n.state, n.email, n.detail, at])?;
                }
                Ok(())
            })
        })
    }

    /// The notices in `states`, oldest round first.
    pub fn fixed_notices(&self, states: &[&str]) -> Result<Vec<FixedNotice>, StorageError> {
        self.with("read fixed notices", |conn| {
            let states = json_text(states)?;
            query_all(
                conn,
                "SELECT * FROM fixed_notices WHERE state IN (SELECT value FROM json_each(?)) ORDER BY event, reviewer",
                [states],
                notice_row,
            )
        })
    }

    pub fn fixed_notice(
        &self,
        repo: &str,
        number: i64,
        reviewer: &str,
        event: &str,
    ) -> Result<Option<FixedNotice>, StorageError> {
        self.with("read fixed notice", |conn| {
            query_one(
                conn,
                "SELECT * FROM fixed_notices WHERE repo=? AND number=? AND reviewer=? AND event=?",
                params![repo, number, reviewer, event],
                notice_row,
            )
        })
    }

    /// Whether another reviewer of the same feedback round already got the #tech-pr reply.
    pub fn fixed_replied(
        &self,
        repo: &str,
        number: i64,
        event: &str,
    ) -> Result<bool, StorageError> {
        self.with("read fixed reply", |conn| {
            Ok(query_one(
                conn,
                "SELECT 1 FROM fixed_notices WHERE repo=? AND number=? AND event=? AND state='sent' AND detail='replied in tech-pr'",
                params![repo, number, event],
                |r| r.get::<_, i64>(0),
            )?
            .is_some())
        })
    }

    pub fn set_fixed_notice(
        &self,
        notice: &FixedNotice,
        state: &str,
        email: Option<&str>,
        detail: Option<&str>,
        at: &str,
    ) -> Result<(), StorageError> {
        self.with("set fixed notice", |conn| {
            execute(conn, "UPDATE fixed_notices SET state=?, email=coalesce(?, email), detail=?, updated_at=? WHERE repo=? AND number=? AND reviewer=? AND event=?",
                params![state, email, detail, at, notice.repo, notice.number, notice.reviewer, notice.event])?;
            Ok(())
        })
    }

    /// The reviewer's cached lookup; one that found nothing counts only when checked at
    /// `missing_since` or later.
    pub fn reviewer_slack(
        &self,
        login: &str,
        missing_since: &str,
    ) -> Result<Option<ReviewerSlack>, StorageError> {
        self.with("read reviewer slack", |conn| {
            query_one(
                conn,
                "SELECT * FROM reviewer_slack WHERE login=? AND (missing IS NULL OR checked_at>=?)",
                params![login.to_lowercase(), missing_since],
                |r| {
                    Ok(ReviewerSlack {
                        email: r.get("email")?,
                        slack: r.get("slack")?,
                        missing: r.get("missing")?,
                    })
                },
            )
        })
    }

    pub fn save_reviewer_slack(
        &self,
        login: &str,
        found: &ReviewerSlack,
        at: &str,
    ) -> Result<(), StorageError> {
        self.with("save reviewer slack", |conn| {
            execute(conn, "INSERT OR REPLACE INTO reviewer_slack(login,email,slack,missing,checked_at) VALUES (?,?,?,?,?)",
                params![login.to_lowercase(), found.email, found.slack, found.missing, at])?;
            Ok(())
        })
    }
}
