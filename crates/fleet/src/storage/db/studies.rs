//! What a reader of the last orders' traces found (migration 103), and what the
//! owner made of it.
use super::*;
use serde_json::json;

string_enum!(StudyStatus {
    Running => "running",
    Complete => "complete",
    Failed => "failed",
});

string_enum!(ImprovementState {
    Open => "open",
    Started => "started",
    Dismissed => "dismissed",
});

#[derive(Debug, Clone, PartialEq)]
pub struct Study {
    pub seq: i64,
    /// The orders it read, by id.
    pub orders: Vec<String>,
    pub status: StudyStatus,
    pub body: Value,
    pub started_at: String,
    pub ended_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Improvement {
    pub id: String,
    /// The study that named it.
    pub study: i64,
    pub body: Value,
    pub state: ImprovementState,
    /// The order or the thread that carries it.
    pub work: Option<String>,
}

fn study_row(row: &Row<'_>) -> rusqlite::Result<Study> {
    Ok(Study {
        seq: row.get("seq")?,
        orders: serde_json::from_str(&row.get::<_, String>("orders")?).unwrap_or_default(),
        status: row.get("status")?,
        body: json_column(row, "body")?,
        started_at: row.get("started_at")?,
        ended_at: row.get("ended_at")?,
    })
}

fn improvement_row(row: &Row<'_>) -> rusqlite::Result<Improvement> {
    Ok(Improvement {
        id: row.get("id")?,
        study: row.get("study")?,
        body: json_column(row, "body")?,
        state: row.get("state")?,
        work: row.get("work")?,
    })
}

impl Storage {
    /// The closed orders that no complete study read, the last one first.
    pub fn unstudied_orders(&self, limit: usize) -> Result<Vec<String>, StorageError> {
        self.with("read unstudied orders", |conn| {
            query_all(
                conn,
                "SELECT id FROM factory_orders o WHERE closed_at IS NOT NULL AND NOT EXISTS (
                    SELECT 1 FROM factory_studies s, json_each(s.orders) read
                    WHERE s.status = 'complete' AND read.value = o.id)
                    ORDER BY closed_at DESC, rowid DESC LIMIT ?",
                [i64::try_from(limit).unwrap_or(i64::MAX)],
                |row| row.get(0),
            )
        })
    }

    pub fn trace_counts(&self, order: &str) -> Result<Value, StorageError> {
        self.with("read trace counts", |conn| {
            Ok(query_one(
                conn,
                "SELECT c.value AS counts FROM factory_studies s, json_each(s.body,'$.coverage') c
                 WHERE s.status='complete' AND c.key=? ORDER BY s.seq DESC LIMIT 1",
                [order],
                |row| json_column(row, "counts"),
            )?
            .unwrap_or(Value::Null))
        })
    }

    pub fn last_study(&self) -> Result<Option<Study>, StorageError> {
        self.with("read last study", |conn| {
            query_one(
                conn,
                "SELECT * FROM factory_studies ORDER BY seq DESC LIMIT 1",
                [],
                study_row,
            )
        })
    }

    pub fn study(&self, seq: i64) -> Result<Option<Study>, StorageError> {
        self.with("read study", |conn| {
            query_one(
                conn,
                "SELECT * FROM factory_studies WHERE seq = ?",
                [seq],
                study_row,
            )
        })
    }

    /// Records a study before it runs. `None` while another one runs.
    pub fn begin_study(&self, orders: &[String]) -> Result<Option<i64>, StorageError> {
        self.with("begin study", |conn| {
            let added = execute(
                conn,
                "INSERT INTO factory_studies (orders, status, started_at) VALUES (?, 'running', ?)
                    ON CONFLICT DO NOTHING",
                params![js_stringify(&json!(orders)), now()],
            )?;
            Ok((added == 1).then(|| conn.last_insert_rowid()))
        })
    }

    /// Ends a running study with what it says, and keeps its improvements for the
    /// owner, in one transaction. Answers whether it still ran.
    pub fn end_study(
        &self,
        seq: i64,
        status: StudyStatus,
        body: &Value,
        improvements: &[Value],
    ) -> Result<bool, StorageError> {
        self.with("end study", |conn| {
            transaction(conn, true, || {
            let ended = execute(
                conn,
                "UPDATE factory_studies SET status = ?, body = ?, ended_at = ? WHERE seq = ? AND status = 'running'",
                params![status, js_stringify(body), now(), seq],
            )?;
            if ended == 0 {
                return Ok(false);
            }
            for (at, one) in improvements.iter().enumerate() {
                execute(
                    conn,
                    "INSERT INTO factory_improvements (id, study, body) VALUES (?, ?, ?)",
                    params![format!("i{seq}-{}", at + 1), seq, js_stringify(one)],
                )?;
            }
            Ok(true)
            })
        })
    }

    /// Apply the limit after matching the repositories that supplied
    /// evidence. A late verdict can bring an old proposal back into view.
    pub fn previous_improvements(
        &self,
        orders: &[String],
        limit: usize,
    ) -> Result<Vec<Improvement>, StorageError> {
        self.with("read related improvements", |conn| {
            query_all(
                conn,
                "WITH scope AS (
                    SELECT DISTINCT project, repo FROM factory_orders
                    WHERE id IN (SELECT value FROM json_each(?1)))
                 SELECT i.* FROM factory_improvements i JOIN factory_studies s ON i.study = s.seq
                 WHERE EXISTS (
                    SELECT 1 FROM json_each(i.body, '$.evidence') e
                    JOIN factory_orders o ON o.id = json_extract(e.value, '$.order')
                    JOIN scope ON scope.project = o.project AND scope.repo = o.repo)
                 ORDER BY COALESCE(
                    (SELECT recorded_at FROM factory_learning WHERE improvement = i.id ORDER BY seq DESC LIMIT 1),
                    i.decided_at, s.ended_at) DESC, i.study DESC, i.id LIMIT ?2",
                params![json_text(orders)?, i64::try_from(limit).unwrap_or(i64::MAX)],
                improvement_row,
            )
        })
    }

    pub fn improvement(&self, id: &str) -> Result<Option<Improvement>, StorageError> {
        self.with("read improvement", |conn| {
            query_one(
                conn,
                "SELECT * FROM factory_improvements WHERE id = ?",
                [id],
                improvement_row,
            )
        })
    }

    /// Every improvement that waits for the owner, then the last `decided` ones, and
    /// each older one whose thread goes on or whose PR is open.
    pub fn improvements(&self, decided: usize) -> Result<Vec<Improvement>, StorageError> {
        self.with("read improvements", |conn| {
            query_all(
                conn,
                "SELECT * FROM factory_improvements WHERE state = 'open' OR id IN (
                    SELECT id FROM factory_improvements WHERE state <> 'open' ORDER BY decided_at DESC, study DESC, id LIMIT ?)
                    OR (state = 'started'
                        AND EXISTS (SELECT 1 FROM factory_learning l WHERE l.improvement=factory_improvements.id AND l.kind='launch')
                        AND NOT EXISTS (SELECT 1 FROM factory_learning v WHERE v.improvement=factory_improvements.id AND v.kind='verdict'))
                    OR work IN (SELECT id FROM threads WHERE state NOT IN ('resolved', 'failed') OR pr_state = 'OPEN')
                    ORDER BY state <> 'open', decided_at DESC, study DESC, id",
                [i64::try_from(decided).unwrap_or(i64::MAX)],
                improvement_row,
            )
        })
    }

    /// Closes an open improvement: started on `work`, or set aside without one.
    pub fn decide_improvement(&self, id: &str, work: Option<&str>) -> Result<bool, StorageError> {
        let state = match work {
            Some(_) => ImprovementState::Started,
            None => ImprovementState::Dismissed,
        };
        self.with("decide improvement", |conn| {
            Ok(execute(
                conn,
                "UPDATE factory_improvements SET state = ?, work = ?, decided_at = ? WHERE id = ? AND state = 'open'",
                params![state, work, now(), id],
            )? == 1)
        })
    }
}
