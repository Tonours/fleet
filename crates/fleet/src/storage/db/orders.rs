//! Orders (migration 100): one request, one change. `factory_orders` holds the
//! current state, `factory_facts` every step that led to it. Neither has a
//! foreign key to a thread, so an order outlives the thread that worked on it.
use super::*;
use serde_json::{Map, json};

string_enum!(OrderPhase {
    Admitted => "admitted",
    Planning => "planning",
    Building => "building",
    Checking => "checking",
    Reviewing => "reviewing",
    Ready => "ready",
    Delivered => "delivered",
    Abandoned => "abandoned",
});

impl OrderPhase {
    fn closes(self) -> bool {
        matches!(self, Self::Delivered | Self::Abandoned)
    }
}

pub(crate) enum OrderWindow<'a> {
    Before(&'a studies::StudyBoundary, &'a Learning),
    After(&'a Learning),
}

/// What an order start adds to its thread's row, in the same transaction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewOrder {
    pub id: String,
    /// The digest of the request: an open order answers the same one.
    pub request: String,
    pub tier: String,
    /// The recipe's text as installed at the start, which judges the order to its end.
    pub recipe: String,
    pub recipe_digest: String,
    /// What the owner expects of the change, each sentence by its name. Kept in the
    /// first fact, so it outlives the thread.
    pub expectations: Map<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Order {
    pub id: String,
    pub project: String,
    pub slug: String,
    pub repo: String,
    pub thread: String,
    pub tier: String,
    pub recipe: String,
    pub recipe_digest: String,
    pub phase: OrderPhase,
    /// Rises by one at each step; a step names the one it read.
    pub seq: i64,
    pub created_at: String,
    pub closed_at: Option<String>,
    /// The branch its thread works on now, kept after the thread's row goes.
    pub branch: Option<String>,
    /// Every branch it works or worked on.
    pub branches: Vec<String>,
    /// The PR as last read, in the daemon's own JSON.
    pub seen: Option<String>,
}

impl Order {
    /// Whether the order is ready with this very commit of this PR.
    pub fn ships(&self, number: i64, head: &str) -> bool {
        let seen: Option<Value> = self
            .seen
            .as_deref()
            .and_then(|seen| serde_json::from_str(seen).ok());
        self.phase == OrderPhase::Ready
            && seen.is_some_and(|seen| seen["number"] == number && seen["head"] == head)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct OrderFact {
    pub kind: String,
    pub producer: String,
    pub body: Value,
    pub observed_at: String,
}

fn order_row(row: &Row<'_>) -> rusqlite::Result<Order> {
    Ok(Order {
        id: row.get("id")?,
        project: row.get("project")?,
        slug: row.get("slug")?,
        repo: row.get("repo")?,
        thread: row.get("thread")?,
        tier: row.get("tier")?,
        recipe: row.get("recipe")?,
        recipe_digest: row.get("recipe_digest")?,
        phase: row.get("phase")?,
        seq: row.get("seq")?,
        created_at: row.get("created_at")?,
        closed_at: row.get("closed_at")?,
        branch: row.get("branch")?,
        branches: serde_json::from_str(&row.get::<_, String>("branches")?).unwrap_or_default(),
        seen: row.get("seen")?,
    })
}

fn add_fact(
    conn: &Connection,
    order: &str,
    seq: i64,
    kind: &str,
    producer: &str,
    body: &Value,
    at: &str,
) -> Res<()> {
    execute(
        conn,
        "INSERT INTO factory_facts (order_id, source_key, kind, producer, body, observed_at) VALUES (?, ?, ?, ?, ?, ?)",
        params![
            order,
            format!("{order}:{seq}"),
            kind,
            producer,
            js_stringify(body),
            at
        ],
    )?;
    Ok(())
}

/// Admits `order` with its thread's row and moves it to planning. The caller's
/// transaction holds both, so no crash leaves an order without its thread.
pub(super) fn admit_order_on(
    conn: &Connection,
    order: &NewOrder,
    thread: &NewThread,
    at: &str,
    provenance: Option<&Value>,
    checkout: Option<&str>,
) -> Res<()> {
    execute(
        conn,
        "INSERT INTO factory_orders (id, request, project, slug, repo, thread, tier, recipe, recipe_digest, phase, seq, created_at, checkout) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 2, ?, ?)",
        params![
            order.id,
            order.request,
            thread.project,
            thread.slug,
            thread.repo,
            thread.id,
            order.tier,
            order.recipe,
            order.recipe_digest,
            OrderPhase::Planning,
            at,
            checkout
        ],
    )?;
    // An order asks for its plan: a crash after this row must not lose that.
    execute(
        conn,
        "UPDATE threads SET plan = 1 WHERE id = ?",
        [&thread.id],
    )?;
    let mut admitted =
        json!({"phase": OrderPhase::Admitted, "tier": order.tier, "recipe": order.recipe_digest});
    for (name, text) in &order.expectations {
        admitted[name] = text.clone();
    }
    add_fact(conn, &order.id, 1, "phase", "owner", &admitted, at)?;
    let mut planning = json!({"phase": OrderPhase::Planning, "thread": thread.id});
    if let Some(snapshot) = provenance {
        planning["provenance"] = snapshot.clone();
        planning["provenance"]["requested"] = json!({
            "model": thread.model, "effort": thread.effort,
            "harness": thread.harness, "profile": thread.profile,
        });
    }
    add_fact(conn, &order.id, 2, "phase", "daemon", &planning, at)
}

// Closure writes the final non-cost fact in the same transaction. An
// accounting update never moves the order. Rows without facts come last,
// in admission order, and still have a stable pagination key.
const CLOSURES: &str = "SELECT o.id, o.rowid AS admitted,
        COALESCE((SELECT MAX(seq) FROM factory_facts
                  WHERE order_id = o.id AND kind <> 'cost'), 0) AS ended
    FROM factory_orders o WHERE o.closed_at IS NOT NULL";

/// A session tied to another admission rules out that question, even
/// when its thread or project alone would still match.
const COMPATIBLE_QUESTION: &str = "q.from_thread = o.thread AND (q.factory_order = o.id OR (
    q.factory_order IS NULL AND (q.project IS NULL OR q.project = o.project)
    AND NOT EXISTS (SELECT 1 FROM sessions s WHERE s.id = q.session_id AND s.thread = o.thread
        AND s.factory_order IS NOT NULL AND s.factory_order <> o.id)))";
const ADMITTED_THREAD: &str = "t.id = o.thread AND t.created_at = o.created_at
    AND t.project = o.project AND t.slug = o.slug AND t.repo = o.repo";

/// At pruning, a bound question can still add to the saved total when
/// answered. At closure the fact is final, so even a bound open question
/// makes the count unknown.
fn owner_questions(pruning: bool) -> String {
    let open = if pruning {
        "q.factory_order IS NULL AND q.status = 'open'"
    } else {
        "q.status = 'open'"
    };
    format!(
        "CASE WHEN EXISTS (SELECT 1 FROM questions q WHERE {COMPATIBLE_QUESTION}
            AND ((q.factory_order IS NULL AND q.answered_by = 'owner') OR ({open})))
         THEN NULL WHEN o.thread_pruned = 1 THEN o.pruned_owner_questions
         ELSE (SELECT (SELECT count(*) FROM questions q WHERE q.from_thread = t.id
                        AND q.factory_order = o.id AND q.answered_by = 'owner')
               FROM threads t WHERE {ADMITTED_THREAD}) END"
    )
}

/// Record thread loss for every order. Open orders also keep their question
/// count so later reuse of the thread id cannot replace that observation.
pub(super) fn keep_owner_questions(conn: &Connection, gone: &str, value: &dyn ToSql) -> Res<()> {
    execute(
        conn,
        &format!(
            "UPDATE factory_orders AS o SET thread_pruned = 1,
                pruned_owner_questions = CASE WHEN o.closed_at IS NULL THEN {}
                    ELSE o.pruned_owner_questions END
             WHERE o.thread_pruned = 0 AND o.thread IN ({gone})
               AND EXISTS (SELECT 1 FROM threads t WHERE {ADMITTED_THREAD})",
            owner_questions(true)
        ),
        [value],
    )?;
    Ok(())
}

/// General pruning can leave an open question answerable. A delayed
/// owner answer either adds to the saved total or makes it unknown.
pub(super) fn keep_late_owner_answer(conn: &Connection, question: &str) -> Res<()> {
    execute(
        conn,
        &format!(
            "UPDATE factory_orders AS o SET pruned_owner_questions = CASE
                 WHEN o.id = (SELECT factory_order FROM questions WHERE id = ?1)
                 THEN o.pruned_owner_questions + 1 END
             WHERE o.closed_at IS NULL AND o.pruned_owner_questions IS NOT NULL
                 AND EXISTS (SELECT 1 FROM questions q WHERE q.id = ?1 AND {COMPATIBLE_QUESTION})"
        ),
        [question],
    )?;
    Ok(())
}

impl Storage {
    pub fn order(&self, id: &str) -> Result<Option<Order>, StorageError> {
        self.with("read order", |conn| {
            query_one(
                conn,
                "SELECT * FROM factory_orders WHERE id = ?",
                [id],
                order_row,
            )
        })
    }

    /// The open order of a request, by the request's digest.
    pub fn open_order_for(&self, request: &str) -> Result<Option<Order>, StorageError> {
        self.with("read order by request", |conn| {
            query_one(
                conn,
                "SELECT * FROM factory_orders WHERE request = ? AND closed_at IS NULL",
                [request],
                order_row,
            )
        })
    }

    /// The last order of a request that was not given up, open or delivered. A
    /// delivered one stays the answer when a later one was given up: its change is in.
    pub fn kept_order_for(&self, request: &str) -> Result<Option<Order>, StorageError> {
        self.with("read kept order by request", |conn| {
            query_one(
                conn,
                "SELECT * FROM factory_orders WHERE request = ? AND phase <> 'abandoned' ORDER BY closed_at IS NOT NULL, created_at DESC, rowid DESC LIMIT 1",
                [request],
                order_row,
            )
        })
    }

    /// The thread of the last order of a request, whatever became of it.
    pub fn order_thread_for(&self, request: &str) -> Result<Option<ThreadRecord>, StorageError> {
        self.with("read order thread by request", |conn| {
            query_one(
                conn,
                &format!(
                    "SELECT t.* FROM (SELECT * FROM factory_orders WHERE request = ?
                        ORDER BY created_at DESC, rowid DESC LIMIT 1) o
                     JOIN threads t ON {ADMITTED_THREAD} WHERE o.thread_pruned = 0"
                ),
                [request],
                thread_row,
            )
        })
    }

    /// How many orders of a request were given up.
    pub fn abandoned_orders_for(&self, request: &str) -> Result<usize, StorageError> {
        self.with("count abandoned orders by request", |conn| {
            let count: i64 = conn.query_row(
                "SELECT count(*) FROM factory_orders WHERE request = ? AND phase = 'abandoned'",
                [request],
                |row| row.get(0),
            )?;
            Ok(usize::try_from(count).unwrap_or_default())
        })
    }

    /// The name that the request of `order` asked for: its first order has it as it is.
    pub fn order_slug_asked(&self, order: &str) -> Result<Option<String>, StorageError> {
        self.with("read first order by request", |conn| {
            query_one(
                conn,
                "SELECT slug FROM factory_orders WHERE request = (SELECT request FROM factory_orders WHERE id = ?) ORDER BY created_at, rowid LIMIT 1",
                [order],
                |row| row.get(0),
            )
        })
    }

    /// The open orders that work or worked on `branch`, in any repository.
    pub fn open_orders_on(&self, branch: &str) -> Result<Vec<Order>, StorageError> {
        self.with("read orders by branch", |conn| {
            query_all(
                conn,
                "SELECT * FROM factory_orders WHERE closed_at IS NULL AND EXISTS (SELECT 1 FROM json_each(branches) WHERE value = ?) ORDER BY created_at, rowid",
                [branch],
                order_row,
            )
        })
    }

    /// Adds `branch` to those `order` works or worked on.
    pub fn add_order_branch(&self, order: &str, branch: &str) -> Result<(), StorageError> {
        self.with("add order branch", |conn| {
            execute(
                conn,
                "UPDATE factory_orders SET branches = json_insert(branches, '$[#]', ?2)
                 WHERE id = ?1 AND NOT EXISTS (SELECT 1 FROM json_each(branches) WHERE value = ?2)",
                params![order, branch],
            )?;
            Ok(())
        })
    }

    /// Session ownership is recorded at insertion. A retained pane of a
    /// previous thread with the same id belongs to its original admission.
    pub(crate) fn order_sessions(&self, order: &Order) -> Result<Vec<SessionRecord>, StorageError> {
        self.with("read order sessions", |conn| {
            query_all(
                conn,
                "SELECT * FROM sessions WHERE thread = ? AND factory_order = ?
                 ORDER BY started_at, rowid",
                params![order.thread, order.id],
                session_row,
            )
        })
    }

    /// The open order a thread works on.
    pub fn open_order_of(&self, thread: &str) -> Result<Option<Order>, StorageError> {
        self.with("read order by thread", |conn| {
            query_one(
                conn,
                &format!(
                    "SELECT o.* FROM factory_orders o WHERE o.thread = ? AND o.closed_at IS NULL
                       AND o.thread_pruned = 0 AND EXISTS (SELECT 1 FROM threads t WHERE {ADMITTED_THREAD})
                     ORDER BY o.rowid DESC LIMIT 1"
                ),
                [thread],
                order_row,
            )
        })
    }

    /// Every open order, oldest first.
    pub fn open_orders(&self) -> Result<Vec<Order>, StorageError> {
        self.with("read open orders", |conn| {
            query_all(
                conn,
                "SELECT * FROM factory_orders WHERE closed_at IS NULL ORDER BY created_at, rowid",
                [],
                order_row,
            )
        })
    }

    /// Scan nearest the boundary on each side, even after newer work
    /// elsewhere has filled the main window. Only identified checkouts from
    /// cited orders establish the scope. For migrated work, the owner can
    /// also explicitly bind the checkout for post-activation evidence.
    pub(crate) fn comparable_orders(
        &self,
        one: &Improvement,
        window: OrderWindow<'_>,
        limit: usize,
        cited: Option<&[String]>,
    ) -> Result<Vec<Order>, StorageError> {
        self.with("read comparison window", |conn| {
            let (record, through_order, through_fact) = match window {
                OrderWindow::Before(boundary, record) => (record, boundary.through_order, boundary.through_fact),
                OrderWindow::After(record) => (record, None, None),
            };
            let last = record.get("activate")["lastOrder"].as_str();
            let (when, sort, at) = match window {
                // Admission precedes the boundary and the order has already
                // closed. A late cost reading does not move its closure.
                // A timestamp tie needs fact sequences on both sides.
                OrderWindow::Before(boundary, _) => (
                    "(?6 IS NULL OR o.rowid <= (SELECT rowid FROM factory_orders WHERE id = ?6))
                     AND (?7 IS NULL OR o.rowid <= ?7)
                     AND COALESCE(
                       (SELECT MAX(seq) FROM factory_facts WHERE order_id = o.id AND kind <> 'cost') <= ?8,
                       o.closed_at < ?3)",
                    "(SELECT MAX(seq) FROM factory_facts WHERE order_id = o.id AND kind <> 'cost') DESC,
                     o.closed_at DESC, o.rowid DESC",
                    Some(boundary.at.as_str()),
                ),
                OrderWindow::After(_) if last.is_some() => (
                    "o.rowid > (SELECT rowid FROM factory_orders WHERE id = ?6)",
                    "o.rowid",
                    None,
                ),
                OrderWindow::After(_) => ("o.created_at > ?3", "o.created_at, o.rowid", record.at("activate")),
            };
            let limit = i64::try_from(limit).unwrap_or(i64::MAX);
            let launch = record.get("launch");
            let confirmed = record.get("confirm");
            let legacy = matches!(window, OrderWindow::After(_))
                && (launch["confirmedLegacy"] == true
                    || (confirmed["id"].as_str().is_some()
                        && confirmed["id"] == launch["id"]
                        && confirmed["binding"] == one.body["binding"]));
            let legacy_project = legacy.then(|| launch["project"].as_str()).flatten();
            let legacy_checkout = legacy.then(|| one.body["binding"].as_str()).flatten();
            query_all(
                conn,
                &format!(
                    "SELECT o.* FROM factory_orders o WHERE o.closed_at IS NOT NULL AND {when}
                     AND o.id IS NOT ?2
                     AND (?9 IS NULL OR o.id IN (SELECT value FROM json_each(?9)))
                     AND o.id NOT IN (SELECT value FROM json_each((SELECT orders FROM factory_studies WHERE seq = ?1)))
                     AND ((o.project, o.checkout) = (?10, ?11) OR (o.project, o.checkout) IN (
                        SELECT q.project, q.checkout FROM factory_orders q
                        JOIN json_each((SELECT body FROM factory_improvements WHERE id = ?4), '$.evidence') e
                        ON q.id = json_extract(e.value, '$.order')))
                     ORDER BY {sort} LIMIT ?5"
                ),
                params![one.study, one.work, at, one.id, limit, last, through_order, through_fact,
                    cited.map(json_text).transpose()?, legacy_project, legacy_checkout],
                order_row,
            )
        })
    }

    /// ADR 0066 counts planned orders in the first thirteen admissions.
    pub fn pilot_orders(&self) -> Result<Vec<Order>, StorageError> {
        self.with("read pilot orders", |conn| {
            query_all(
                conn,
                "SELECT * FROM factory_orders ORDER BY rowid LIMIT 13",
                [],
                order_row,
            )
        })
    }

    /// Pull request URLs recorded on orders whose last observed PR has `number`.
    pub fn order_pull_urls(&self, number: i64) -> Result<Vec<String>, StorageError> {
        self.with("read order pull urls", |conn| {
            query_all(
                conn,
                "SELECT json_extract(seen, '$.url') FROM factory_orders
                 WHERE seen IS NOT NULL
                   AND json_valid(seen)
                   AND json_extract(seen, '$.number') = ?1
                   AND json_type(seen, '$.url') = 'text'",
                [number],
                |row| row.get(0),
            )
        })
    }

    /// The orders that closed, the last one first, from the one after `before`.
    pub fn closed_orders(
        &self,
        before: Option<&str>,
        limit: usize,
    ) -> Result<Vec<Order>, StorageError> {
        self.with("read closed orders", |conn| {
            query_all(
                conn,
                &format!(
                    "WITH closed AS ({CLOSURES})
                     SELECT o.* FROM closed c JOIN factory_orders o ON o.rowid = c.admitted
                     WHERE ?1 IS NULL OR (c.ended, c.admitted) <
                         (SELECT ended, admitted FROM closed WHERE id = ?1)
                     ORDER BY c.ended DESC, c.admitted DESC LIMIT ?2"
                ),
                params![before, i64::try_from(limit).unwrap_or(i64::MAX)],
                order_row,
            )
        })
    }

    /// The last orders of a project that closed, the last one first.
    pub fn closed_orders_of(
        &self,
        project: &str,
        limit: usize,
    ) -> Result<Vec<Order>, StorageError> {
        Ok(self
            .closed_order_history(project, limit)?
            .into_iter()
            .take(limit)
            .map(|(_, order)| order)
            .collect())
    }

    /// Suggestions use recent closures. A rule belongs to the line pinned at
    /// admission, so take that window before limiting by closure sequence too.
    /// A long-running order or a clock change can put the two apart.
    pub(crate) fn closed_order_history(
        &self,
        project: &str,
        limit: usize,
    ) -> Result<Vec<(i64, Order)>, StorageError> {
        self.with("read closed orders of a project", |conn| {
            query_all(
                conn,
                &format!(
                    "WITH closed AS ({CLOSURES} AND o.project = ?1), finished AS (
                        SELECT admitted FROM closed ORDER BY ended DESC, admitted DESC LIMIT ?2
                     ), started AS (
                        SELECT admitted FROM closed ORDER BY admitted DESC LIMIT ?2
                     )
                     SELECT c.admitted, o.* FROM closed c JOIN factory_orders o ON o.rowid = c.admitted
                     WHERE c.admitted IN (SELECT admitted FROM finished UNION SELECT admitted FROM started)
                     ORDER BY c.ended DESC, c.admitted DESC"
                ),
                params![project, i64::try_from(limit).unwrap_or(i64::MAX)],
                |row| Ok((row.get(0)?, order_row(row)?)),
            )
        })
    }

    /// The last orders that closed and whose cost is not on record.
    pub fn uncounted_orders(&self) -> Result<Vec<Order>, StorageError> {
        self.with("read the uncounted orders", |conn| {
            query_all(
                conn,
                "SELECT * FROM factory_orders o WHERE closed_at IS NOT NULL
                    AND NOT EXISTS (SELECT 1 FROM factory_facts WHERE order_id = o.id AND kind = 'cost')
                    ORDER BY closed_at DESC, rowid DESC LIMIT 20",
                [],
                order_row,
            )
        })
    }

    /// Records, once, what a closed order cost. Nothing else follows its end.
    pub fn count_order(&self, order: &Order, cost: &Value) -> Result<(), StorageError> {
        self.with("record the cost of an order", |conn| {
            add_fact(
                conn,
                &order.id,
                order.seq + 1,
                "cost",
                "daemon",
                cost,
                &now(),
            )
        })
    }

    /// Changes with anything a window shows of the orders that this record holds.
    pub fn orders_mark(&self) -> Result<String, StorageError> {
        self.with("read the mark of the orders", |conn| {
            Ok(conn.query_row(
                "SELECT (SELECT COALESCE(MAX(seq), 0) FROM factory_facts)
                    || '-' || (SELECT COALESCE(MAX(seq), 0) FROM factory_learning)
                    || '-' || (SELECT COALESCE(SUM(CASE status WHEN 'running' THEN 1 ELSE 2 END), 0) FROM factory_studies)
                    || '-' || (SELECT COALESCE(SUM(CASE state WHEN 'open' THEN 1 WHEN 'started' THEN 2 ELSE 3 END), 0) FROM factory_improvements)
                    || '-' || COALESCE((SELECT group_concat(mark,'.') FROM (
                        SELECT json_array(t.id, t.created_at, t.state, t.pr_state,
                                          t.pr_number, t.pr_url, t.resolution) AS mark
                        FROM factory_improvements i JOIN threads t ON t.id=i.work
                        WHERE i.state='started' ORDER BY t.id)), '')
                    || '-' || COALESCE((SELECT group_concat(id || state, '.') FROM (
                        SELECT threads.id, threads.state FROM factory_orders JOIN threads ON threads.id = factory_orders.thread
                        WHERE factory_orders.closed_at IS NULL ORDER BY threads.id)), '')
                    || '-' || COALESCE((SELECT group_concat(id, '.') FROM (
                        SELECT questions.id FROM factory_orders JOIN questions ON questions.from_thread = factory_orders.thread
                        WHERE factory_orders.closed_at IS NULL AND questions.status = 'open' ORDER BY questions.id)), '')
                    || '-' || COALESCE((SELECT paused FROM fleet_state WHERE id = 1), 0)",
                [],
                |row| row.get(0),
            )?)
        })
    }

    pub fn order_facts(&self, id: &str) -> Result<Vec<OrderFact>, StorageError> {
        self.with("read order facts", |conn| {
            query_all(
                conn,
                "SELECT * FROM factory_facts WHERE order_id = ? ORDER BY seq",
                [id],
                |row| {
                    Ok(OrderFact {
                        kind: row.get("kind")?,
                        producer: row.get("producer")?,
                        body: json_column(row, "body")?,
                        observed_at: row.get("observed_at")?,
                    })
                },
            )
        })
    }

    /// The other work that the agent of an order was told of.
    pub fn order_told(&self, id: &str) -> Result<HashSet<String>, StorageError> {
        self.with("read what an order was told", |conn| {
            let sql = "SELECT work FROM factory_told WHERE order_id = ?";
            let told = query_all(conn, sql, [id], |row| row.get("work"))?;
            Ok(told.into_iter().collect())
        })
    }

    /// Adds to it. The order does not move.
    pub fn tell_order(&self, id: &str, works: &[String]) -> Result<(), StorageError> {
        self.with("record what an order was told", |conn| {
            transaction(conn, true, || {
                let sql = "INSERT OR IGNORE INTO factory_told (order_id, work) VALUES (?, ?)";
                for work in works {
                    execute(conn, sql, [id, work])?;
                }
                Ok(())
            })
        })
    }

    /// Moves `order` to `phase` and records why, in one transaction. Answers
    /// false, and writes nothing, when the order moved or closed since it was read.
    pub fn move_order(
        &self,
        order: &Order,
        phase: OrderPhase,
        producer: &str,
        reason: &str,
    ) -> Result<bool, StorageError> {
        self.step_order(order, phase, "phase", producer, &json!({"reason": reason}))
    }

    /// Records a fact of `order` and the phase it leads to, in one transaction,
    /// as [`Storage::move_order`] does. The fact names a phase that changes.
    pub fn step_order(
        &self,
        order: &Order,
        phase: OrderPhase,
        kind: &str,
        producer: &str,
        body: &Value,
    ) -> Result<bool, StorageError> {
        self.step(order, phase, order.seen.as_deref(), kind, producer, body)
    }

    /// Records what was read of `order`'s PR and the phase it leads to, as
    /// [`Storage::step_order`] does.
    pub fn observe_order(
        &self,
        order: &Order,
        phase: OrderPhase,
        seen: Option<&str>,
        body: &Value,
    ) -> Result<bool, StorageError> {
        self.step(order, phase, seen, "pull", "daemon", body)
    }

    fn step(
        &self,
        order: &Order,
        phase: OrderPhase,
        seen: Option<&str>,
        kind: &str,
        producer: &str,
        body: &Value,
    ) -> Result<bool, StorageError> {
        let mut body = body.clone();
        if phase != order.phase {
            body["phase"] = json!(phase);
            body["from"] = json!(order.phase);
        }
        self.with("move order", |conn| {
            transaction(conn, true, || {
                let at = now();
                let moved = execute(
                    conn,
                    "UPDATE factory_orders SET phase = ?, seen = ?, seq = seq + 1, closed_at = ? WHERE id = ? AND seq = ? AND branch IS ? AND closed_at IS NULL",
                    params![phase, seen, phase.closes().then_some(&at), order.id, order.seq, order.branch],
                )?;
                if moved != 1 {
                    return Ok(false);
                }
                if phase.closes() {
                    let questions: Option<i64> = conn.query_row(
                        &format!(
                            "SELECT {} FROM factory_orders o WHERE o.id = ?",
                            owner_questions(false)
                        ),
                        [&order.id],
                        |r| r.get(0),
                    )?;
                    body["ownerQuestions"] = json!(questions);
                }
                add_fact(conn, &order.id, order.seq + 1, kind, producer, &body, &at)?;
                Ok(true)
            })
        })
    }
}
