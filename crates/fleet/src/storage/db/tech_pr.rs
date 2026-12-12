//! Review observations and incremental Slack announcement discovery (migration 59).
use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OwnerReviewState {
    Pending,
    Approved,
    Feedback,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnerPrReview {
    pub head: String,
    pub state: OwnerReviewState,
    pub approvals: Vec<String>,
    /// Non-inline feedback stays outstanding until a push or later approval.
    pub feedback: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feedback_at: Option<i64>,
    pub observed_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TechPrScan {
    pub channel: String,
    pub oldest: String,
    pub latest: String,
    pub cursor: String,
    pub next_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TechPrMessage {
    pub channel: String,
    pub ts: String,
    pub prs: Vec<(String, i64)>,
}

impl Storage {
    pub fn tech_pr_scan(&self, channel: &str) -> Result<Option<TechPrScan>, StorageError> {
        self.with("read tech pr scan", |conn| {
            query_one(
                conn,
                "SELECT * FROM tech_pr_scans WHERE channel=?",
                [channel],
                |r| {
                    Ok(TechPrScan {
                        channel: r.get("channel")?,
                        oldest: r.get("oldest")?,
                        latest: r.get("latest")?,
                        cursor: r.get("cursor")?,
                        next_at: r.get("next_at")?,
                    })
                },
            )
        })
    }

    /// Commit discoveries and their cursor together: a crash can only replay a page.
    pub fn save_tech_pr_page(
        &self,
        scan: &TechPrScan,
        messages: &[TechPrMessage],
    ) -> Result<(), StorageError> {
        self.with("save tech pr page", |conn| transaction(conn, true, || {
            for message in messages {
                execute(conn, "INSERT OR IGNORE INTO tech_pr_messages(channel,ts,prs) VALUES (?,?,?)",
                    params![message.channel,message.ts,json_text(&message.prs)?])?;
            }
            execute(conn, "INSERT OR REPLACE INTO tech_pr_scans(channel,oldest,latest,cursor,next_at) VALUES (?,?,?,?,?)",
                params![scan.channel,scan.oldest,scan.latest,scan.cursor,scan.next_at])?;
            Ok(())
        }))
    }

    pub fn tech_pr_messages(&self, channel: &str) -> Result<Vec<TechPrMessage>, StorageError> {
        self.with("read tech pr messages", |conn| {
            query_all(
                conn,
                "SELECT * FROM tech_pr_messages WHERE channel=? ORDER BY ts",
                [channel],
                |r| {
                    Ok(TechPrMessage {
                        channel: r.get("channel")?,
                        ts: r.get("ts")?,
                        prs: json_column(r, "prs")?,
                    })
                },
            )
        })
    }

    /// Every PR linked from the channel's stored messages, as `(repo lowercased, number)`.
    pub fn tech_pr_links(&self, channel: &str) -> Result<HashSet<(String, i64)>, StorageError> {
        self.with("read tech pr links", |conn| {
            let rows: Vec<Vec<(String, i64)>> = query_all(
                conn,
                "SELECT prs FROM tech_pr_messages WHERE channel=?",
                [channel],
                |r| json_column(r, "prs"),
            )?;
            let posted = query_all(
                conn,
                "SELECT lower(repo),number FROM review_requests
                WHERE channel=? AND state='delivered' AND ts IS NOT NULL
                AND json_extract(proposal,'$.audience.kind')='channel'",
                [channel],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            Ok(rows.into_iter().flatten().chain(posted).collect())
        })
    }

    /// The newest stored message of the channel that links `repo#number`.
    /// The newest message of `channel` linking the PR, with how many PRs it links.
    pub fn tech_pr_message_for(
        &self,
        channel: &str,
        repo: &str,
        number: i64,
    ) -> Result<Option<(String, i64)>, StorageError> {
        self.with("read tech pr message", |conn| {
            query_one(
                conn,
                "SELECT m.ts, json_array_length(m.prs) FROM tech_pr_messages m WHERE m.channel=? AND EXISTS (SELECT 1 FROM json_each(m.prs) ref WHERE json_extract(ref.value,'$[0]')=? AND json_extract(ref.value,'$[1]')=?) ORDER BY CAST(m.ts AS REAL) DESC LIMIT 1",
                params![channel, repo.to_lowercase(), number],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
        })
    }

    pub fn prune_tech_pr_messages(&self, before_seconds: i64) -> Result<(), StorageError> {
        self.with("prune tech pr messages", |conn| {
            execute(conn,"DELETE FROM tech_pr_messages AS m WHERE CAST(ts AS REAL) < ? AND NOT EXISTS (
                SELECT 1 FROM json_each(m.prs) ref JOIN owner_prs p ON lower(p.repo)=json_extract(ref.value,'$[0]') AND p.number=json_extract(ref.value,'$[1]'))",[before_seconds])?;
            Ok(())
        })
    }
}
