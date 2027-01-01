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

pub(crate) struct StudyBoundary {
    pub trigger: i64,
    pub at: String,
    /// Inclusive limits immediately before the first new admission, or
    /// at the start of a study containing only corrections.
    pub through_order: Option<i64>,
    pub through_fact: Option<i64>,
}

pub struct StudySnapshot {
    count: i64,
    last_order: Option<String>,
    last_fact: i64,
}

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

/// Fleet keeps closed orders and never reopens them. This count advances
/// once per closure, even when two writes share a timestamp.
const CLOSED_ORDERS: &str = "SELECT count(*) FROM factory_orders WHERE closed_at IS NOT NULL";

impl Storage {
    /// Closed orders with new evidence, including corrections to a previous study.
    pub fn unstudied_orders(&self, limit: usize) -> Result<Vec<String>, StorageError> {
        self.with("read unstudied orders", |conn| {
            query_all(
                conn,
                "WITH consumed AS (
                    SELECT read.value AS id, MAX(COALESCE(mark.value, 0)) AS revision
                    FROM factory_studies s JOIN json_each(s.orders) read
                    LEFT JOIN json_each(s.body, '$.outcomeRevisions') mark ON mark.key = read.value
                    WHERE s.status = 'complete' GROUP BY read.value
                 ), latest AS (
                    SELECT order_id, MAX(seq) AS revision, recorded_at FROM factory_learning
                    WHERE kind = 'outcome' GROUP BY order_id
                 )
                 SELECT o.id FROM factory_orders o
                 LEFT JOIN consumed c ON c.id = o.id
                 LEFT JOIN latest l ON l.order_id = o.id
                 WHERE o.closed_at IS NOT NULL AND (c.id IS NULL OR l.revision > c.revision)
                 ORDER BY COALESCE(l.recorded_at, o.closed_at) DESC, o.rowid DESC LIMIT ?",
                [i64::try_from(limit).unwrap_or(i64::MAX)],
                |row| row.get(0),
            )
        })
    }

    /// Corrections can reorder the next batch without a single order closing.
    /// Only failures recorded by older daemons need the timestamp comparison.
    pub(crate) fn order_closed_since(&self, study: &Study) -> Result<bool, StorageError> {
        self.with("check for a new closure since the study", |conn| {
            if let Some(before) = study.body["closedOrders"].as_i64() {
                let count: i64 = conn
                    .prepare_cached(CLOSED_ORDERS)?
                    .query_row([], |row| row.get(0))?;
                return Ok(count > before);
            }
            exists(
                conn,
                "SELECT 1 FROM factory_orders WHERE closed_at > ?",
                [study.started_at.as_str()],
            )
        })
    }

    pub fn trace_counts(&self, order: &str) -> Result<Value, StorageError> {
        self.with("read trace counts", |conn| {
            Ok(query_one(
                conn,
                "SELECT c.value AS counts FROM factory_studies s, json_each(s.body,'$.coverage') c
                 WHERE s.status='complete' AND c.key=?
                 ORDER BY (COALESCE(json_extract(c.value,'$.countersComplete'), json_extract(c.value,'$.complete'), 0) = 1
                    AND COALESCE(json_extract(c.value,'$.traces'), 0) > 0) DESC, s.seq DESC LIMIT 1",
                [order],
                |row| json_column(row, "counts"),
            )?
            .unwrap_or(Value::Null))
        })
    }

    /// A late correction brings an order back into the batch without
    /// moving its reference period back to the original incident.
    pub(crate) fn study_boundary(&self, seq: i64) -> Result<Option<StudyBoundary>, StorageError> {
        self.with("read reference period", |conn| {
            query_one(
                conn,
                "SELECT json_array_length(s.orders), COALESCE(o.created_at, s.started_at),
                        COALESCE(o.rowid - 1, (SELECT rowid FROM factory_orders
                            WHERE id = json_extract(s.body, '$.reference.order'))),
                        CASE WHEN o.id IS NULL THEN json_extract(s.body, '$.reference.fact')
                             ELSE (SELECT MIN(seq) - 1 FROM factory_facts
                                   WHERE order_id = o.id AND kind <> 'cost'
                                     AND (json_extract(s.body, '$.reference.fact') IS NULL
                                          OR seq <= json_extract(s.body, '$.reference.fact'))) END
                 FROM factory_studies s LEFT JOIN factory_orders o ON o.id IN (
                        SELECT value FROM json_each(s.orders)
                        EXCEPT
                        SELECT batch.value FROM factory_studies prior JOIN json_each(prior.orders) batch
                        WHERE prior.seq < s.seq AND prior.status='complete'
                 )
                 WHERE s.seq=? ORDER BY o.rowid LIMIT 1",
                [seq],
                |row| Ok(StudyBoundary {
                    trigger: row.get(0)?,
                    at: row.get(1)?,
                    through_order: row.get(2)?,
                    through_fact: row.get(3)?,
                }),
            )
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

    /// Capture the boundary before selecting the reader's orders.
    pub fn study_snapshot(&self) -> Result<StudySnapshot, StorageError> {
        self.with("capture the study boundary", |conn| {
            Ok(conn.query_row(
                &format!(
                    "SELECT ({CLOSED_ORDERS}),
                    (SELECT id FROM factory_orders ORDER BY rowid DESC LIMIT 1),
                    (SELECT COALESCE(MAX(seq), 0) FROM factory_facts)"
                ),
                [],
                |row| {
                    Ok(StudySnapshot {
                        count: row.get(0)?,
                        last_order: row.get(1)?,
                        last_fact: row.get(2)?,
                    })
                },
            )?)
        })
    }

    /// A closure after the snapshot can earn a retry if its reader fails.
    pub fn begin_study(
        &self,
        orders: &[String],
        snapshot: StudySnapshot,
    ) -> Result<Option<i64>, StorageError> {
        self.with("begin study", |conn| {
            let added = execute(
                conn,
                "INSERT INTO factory_studies (orders, status, body, started_at)
                 VALUES (?, 'running', json_object('closedOrders', ?,
                     'reference', json_object('order', ?, 'fact', ?)), ?)
                 ON CONFLICT DO NOTHING",
                params![
                    js_stringify(&json!(orders)),
                    snapshot.count,
                    snapshot.last_order,
                    snapshot.last_fact,
                    now()
                ],
            )?;
            Ok((added == 1).then(|| conn.last_insert_rowid()))
        })
    }

    /// An interrupted reader may have finished before Fleet stopped.
    /// Require a closure after recovery before paying for another attempt.
    pub(crate) fn recover_study(&self, seq: i64, reason: &str) -> Result<(), StorageError> {
        self.with("recover interrupted study", |conn| {
            execute(
                conn,
                &format!(
                    "UPDATE factory_studies SET status = 'failed', ended_at = ?,
                     body = json_object('reason', ?, 'closedOrders', ({CLOSED_ORDERS}))
                     WHERE seq = ? AND status = 'running'"
                ),
                params![now(), reason, seq],
            )?;
            Ok(())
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
                    "UPDATE factory_studies SET status = ?1, body = CASE WHEN ?1 = 'failed'
                         THEN json_set(?2, '$.closedOrders', json_extract(body, '$.closedOrders'))
                         ELSE json_set(?2, '$.reference', json_extract(body, '$.reference'))
                         END, ended_at = ?3
                     WHERE seq = ?4 AND status = 'running'",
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

    /// Keep all pending suggestions. Recent project and shared decisions
    /// have separate limits so neither can crowd the other out.
    pub fn previous_improvements(
        &self,
        orders: &[String],
        shared: &[String],
        limit: usize,
    ) -> Result<Vec<Improvement>, StorageError> {
        self.with("read related improvements", |conn| {
            query_all(
                conn,
                "WITH scope AS (
                    SELECT DISTINCT project, checkout FROM factory_orders
                    WHERE checkout IS NOT NULL AND id IN (SELECT value FROM json_each(?1))
                 ), history AS (
                    SELECT i.*, EXISTS (
                        SELECT 1 FROM json_each(i.body, '$.evidence') e
                        JOIN factory_orders o ON o.id = json_extract(e.value, '$.order')
                        JOIN scope ON scope.project = o.project AND scope.checkout = o.checkout
                    ) AS local, COALESCE(l.recorded_at, i.decided_at, s.ended_at) AS recent,
                    l.seq AS revision
                    FROM factory_improvements i JOIN factory_studies s ON i.study = s.seq
                    LEFT JOIN factory_learning l ON l.seq = (
                        SELECT seq FROM factory_learning WHERE improvement=i.id ORDER BY seq DESC LIMIT 1
                    )
                 ), ranked AS (
                    SELECT *, ROW_NUMBER() OVER (
                        PARTITION BY local, state='open' ORDER BY revision DESC, recent DESC, study DESC, id
                    ) AS position FROM history
                    WHERE local OR json_extract(body, '$.binding') IN (SELECT value FROM json_each(?2))
                 )
                 SELECT * FROM ranked WHERE state = 'open' OR position <= ?3
                 ORDER BY state <> 'open', local DESC, position",
                params![json_text(orders)?, json_text(shared)?, i64::try_from(limit).unwrap_or(i64::MAX)],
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

    /// Keep pending work and unjudged changes visible. Recent verdicts
    /// have their own allowance so a burst of launches cannot displace them.
    pub fn improvements(&self, decided: usize) -> Result<Vec<Improvement>, StorageError> {
        self.with("read improvements", |conn| {
            query_all(
                conn,
                "WITH pending AS (
                    SELECT i.id FROM factory_improvements i
                    JOIN factory_learning l ON l.improvement=i.id AND l.kind='launch'
                    LEFT JOIN factory_orders o ON o.id=i.work AND json_extract(l.body,'$.kind')='order'
                    LEFT JOIN threads t ON t.id=i.work AND json_extract(l.body,'$.kind')='thread'
                        AND t.created_at=json_extract(l.body,'$.createdAt')
                        AND t.project=json_extract(l.body,'$.project')
                    LEFT JOIN factory_learning r ON r.improvement=i.id AND r.kind='receipt'
                    WHERE i.state='started'
                        AND NOT EXISTS (SELECT 1 FROM factory_learning v WHERE v.improvement=i.id AND v.kind='verdict')
                        AND (o.phase <> 'abandoned'
                            OR (r.body IS NULL AND t.state NOT IN ('resolved','failed'))
                            OR COALESCE(json_extract(r.body,'$.prState'),t.pr_state) IN ('OPEN','MERGED')
                            OR COALESCE(json_extract(r.body,'$.resolution'),t.resolution)='merged'
                            OR EXISTS (SELECT 1 FROM factory_learning a WHERE a.improvement=i.id AND a.kind='activate'))
                 ), history AS (
                    SELECT i.*, COALESCE(l.recorded_at, i.decided_at) AS recent, l.seq AS revision
                    FROM factory_improvements i LEFT JOIN factory_learning l ON l.seq = (
                        SELECT seq FROM factory_learning WHERE improvement=i.id ORDER BY seq DESC LIMIT 1
                    )
                 )
                 SELECT * FROM history WHERE state = 'open' OR id IN (
                    SELECT id FROM history WHERE state <> 'open' ORDER BY revision DESC, recent DESC, study DESC, id LIMIT ?1)
                    OR id IN (
                        SELECT improvement FROM factory_learning WHERE kind='verdict'
                        GROUP BY improvement ORDER BY MAX(seq) DESC LIMIT ?1)
                    OR id IN (SELECT id FROM pending)
                    OR (work IN (SELECT id FROM threads WHERE state NOT IN ('resolved', 'failed') OR pr_state = 'OPEN')
                        AND NOT EXISTS (SELECT 1 FROM factory_learning l WHERE l.improvement=history.id AND l.kind='launch'))
                    ORDER BY state <> 'open', revision DESC, recent DESC, study DESC, id",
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
