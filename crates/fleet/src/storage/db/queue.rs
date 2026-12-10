//! The queued thread starts and deferred handovers.
use super::*;

const SLOT_HELD: &str = "(t.state IN ('starting', 'working', 'blocked') OR (t.state = 'sleeping' AND EXISTS (SELECT 1 FROM queue_caps c WHERE c.queue = q.queue AND c.hold = 1)))";

impl Storage {
    /// Records a queued start; the count of `queued` items ahead of it in its
    /// queue.
    pub fn queue_add(&self, item: &NewQueuedStart) -> Result<i64, StorageError> {
        self.with("queue thread start", |conn| {
            transaction(conn, true, || {
                let ahead = query_value(
                    conn,
                    "SELECT count(*) FROM queued_starts WHERE queue = ? AND state = 'queued'",
                    params![item.queue],
                )?
                .unwrap_or(0);
                let at = now();
                execute(
                    conn,
                    "INSERT INTO queued_starts (id, queue, project, slug, params, created_by, parent, state, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?, 'queued', ?, ?)",
                    params![
                        item.id,
                        item.queue,
                        item.project,
                        item.slug,
                        json_text(&item.params)?,
                        item.created_by,
                        item.parent,
                        at,
                        at,
                    ],
                )?;
                Ok(ahead)
            })
        })
    }

    pub fn queue_item(&self, id: &str) -> Result<Option<QueuedStart>, StorageError> {
        self.with("read queued start", |conn| {
            query_one(
                conn,
                "SELECT * FROM queued_starts WHERE id = ?",
                params![id],
                queued_start_row,
            )
        })
    }

    /// The listing, 200 rows at most: every `queued` item and the `started`
    /// items whose thread holds a slot, by queue and age, then the items that
    /// failed or were cancelled in the last 24 hours.
    pub fn queue_items(&self) -> Result<Vec<QueuedStart>, StorageError> {
        self.with("list queued starts", |conn| {
            query_all(
                conn,
                &format!("SELECT q.* FROM queued_starts q LEFT JOIN threads t ON t.id = q.thread WHERE q.state = 'queued' OR (q.state = 'started' AND {SLOT_HELD}) OR (q.state IN ('failed', 'cancelled') AND q.updated_at >= ?) ORDER BY q.state IN ('failed', 'cancelled'), q.queue, q.created_at, q.rowid LIMIT 200"),
                params![iso_string(now_ms() - 24 * 60 * 60 * 1000)],
                queued_start_row,
            )
        })
    }

    /// Every `queued` item, by queue name, oldest first in each queue.
    pub fn queue_waiting(&self) -> Result<Vec<QueuedStart>, StorageError> {
        self.with("read waiting queued starts", |conn| {
            query_all(
                conn,
                "SELECT * FROM queued_starts WHERE state = 'queued' ORDER BY queue, created_at, rowid",
                [],
                queued_start_row,
            )
        })
    }

    /// The oldest `queued` item of `queue`.
    pub fn queue_next(&self, queue: &str) -> Result<Option<QueuedStart>, StorageError> {
        self.with("read next queued start", |conn| {
            query_one(
                conn,
                "SELECT * FROM queued_starts WHERE state = 'queued' AND queue = ? ORDER BY created_at, rowid LIMIT 1",
                params![queue],
                queued_start_row,
            )
        })
    }

    /// The slots of `queue` in use: its `started` items whose thread is
    /// `starting`, `working` or `blocked`, or `sleeping` in a held queue.
    pub fn queue_busy(&self, queue: &str) -> Result<i64, StorageError> {
        self.with("count busy queue slots", |conn| {
            Ok(query_value(
                conn,
                &format!("SELECT count(*) FROM queued_starts q JOIN threads t ON t.id = q.thread WHERE q.queue = ? AND q.state = 'started' AND {SLOT_HELD}"),
                params![queue],
            )?
            .unwrap_or(0))
        })
    }

    /// Ends a `queued` item `failed` or `cancelled` with `error`; false when
    /// it is not `queued` (or unknown).
    pub fn queue_end(
        &self,
        id: &str,
        state: QueuedStartState,
        error: &str,
    ) -> Result<bool, StorageError> {
        self.with("end queued start", |conn| {
            if !matches!(state, QueuedStartState::Failed | QueuedStartState::Cancelled) {
                return Err(Failure::Message(format!(
                    "a queued start cannot end {state}"
                )));
            }
            Ok(execute(
                conn,
                "UPDATE queued_starts SET state = ?, error = ?, updated_at = ? WHERE id = ? AND state = 'queued'",
                params![state, error, now(), id],
            )? == 1)
        })
    }

    /// Records a handover that waits for its thread; it expires
    /// [`DEFERRED_HANDOVER_TTL_MS`] after now. Refused while the thread has a
    /// waiting one.
    pub fn defer_handover(
        &self,
        item: &NewDeferredHandover,
    ) -> Result<DeferredHandover, StorageError> {
        self.with("defer handover", |conn| {
            transaction(conn, true, || {
                match query_value::<String>(
                    conn,
                    "SELECT state FROM threads WHERE id = ?",
                    params![item.thread],
                )?
                .as_deref()
                {
                    None => {
                        return Err(Failure::Message(format!("no thread {}", item.thread)));
                    }
                    Some("resolved") => {
                        return Err(Failure::Message(format!(
                            "thread {}: {THREAD_RESOLVED}",
                            item.thread
                        )));
                    }
                    Some(_) => {}
                }
                if let Some(waiting) = query_value::<String>(
                    conn,
                    "SELECT id FROM deferred_handovers WHERE thread = ? AND state = 'waiting'",
                    params![item.thread],
                )? {
                    return Err(Failure::Message(format!(
                        "thread {} already has a handover waiting ({waiting})",
                        item.thread
                    )));
                }
                let at = now_ms();
                execute(
                    conn,
                    "INSERT INTO deferred_handovers (id, thread, step, harness, profile, model, effort, author_kind, author_name, state, waits_on, created_at, expires_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, 'waiting', ?, ?, ?, ?)",
                    params![
                        item.id,
                        item.thread,
                        item.step,
                        item.harness.map(HarnessKind::as_str),
                        item.profile,
                        item.model,
                        item.effort,
                        item.author_kind,
                        item.author_name,
                        item.waits_on,
                        iso_string(at),
                        iso_string(at + DEFERRED_HANDOVER_TTL_MS),
                        iso_string(at),
                    ],
                )?;
                query_one(
                    conn,
                    "SELECT * FROM deferred_handovers WHERE id = ?",
                    params![item.id],
                    deferred_handover_row,
                )?
                .ok_or_else(|| Failure::Message("the handover is gone".into()))
            })
        })
    }

    pub fn deferred_handover(&self, id: &str) -> Result<Option<DeferredHandover>, StorageError> {
        self.with("read deferred handover", |conn| {
            query_one(
                conn,
                "SELECT * FROM deferred_handovers WHERE id = ?",
                params![id],
                deferred_handover_row,
            )
        })
    }

    /// The `waiting` handover of `thread`, if any.
    pub fn waiting_handover(&self, thread: &str) -> Result<Option<DeferredHandover>, StorageError> {
        self.with("read waiting handover", |conn| {
            query_one(
                conn,
                "SELECT * FROM deferred_handovers WHERE thread = ? AND state = 'waiting'",
                params![thread],
                deferred_handover_row,
            )
        })
    }

    /// Every `waiting` handover, oldest first.
    pub fn waiting_handovers(&self) -> Result<Vec<DeferredHandover>, StorageError> {
        self.with("list waiting handovers", |conn| {
            query_all(
                conn,
                "SELECT * FROM deferred_handovers WHERE state = 'waiting' ORDER BY created_at, rowid",
                [],
                deferred_handover_row,
            )
        })
    }

    /// The handovers that ended at or after `since_ms`, newest first.
    pub fn ended_handovers(&self, since_ms: i64) -> Result<Vec<DeferredHandover>, StorageError> {
        self.with("list ended handovers", |conn| {
            query_all(
                conn,
                "SELECT * FROM deferred_handovers WHERE state <> 'waiting' AND updated_at >= ? ORDER BY updated_at DESC, rowid DESC",
                params![iso_string(since_ms)],
                deferred_handover_row,
            )
        })
    }

    /// Ends a `waiting` handover `applied`, `expired` or `cancelled`, keeping
    /// its last `waits_on` and, for a cancellation, the `error` that says
    /// why; false when it is not `waiting` (or unknown).
    pub fn end_deferred_handover(
        &self,
        id: &str,
        state: DeferredHandoverState,
        waits_on: &str,
        error: Option<&str>,
    ) -> Result<bool, StorageError> {
        self.with("end deferred handover", |conn| {
            if state == DeferredHandoverState::Waiting {
                return Err(Failure::Message(
                    "a deferred handover cannot end waiting".into(),
                ));
            }
            Ok(execute(
                conn,
                "UPDATE deferred_handovers SET state = ?, waits_on = ?, error = ?, updated_at = ? WHERE id = ? AND state = 'waiting'",
                params![state, waits_on, error, now(), id],
            )? == 1)
        })
    }

    /// Keeps a `waiting` handover waiting on `waits_on`; false when it is
    /// not `waiting` or already waits on it.
    pub fn set_deferred_waits_on(&self, id: &str, waits_on: &str) -> Result<bool, StorageError> {
        self.with("set deferred handover wait", |conn| {
            Ok(execute(
                conn,
                "UPDATE deferred_handovers SET waits_on = ?, updated_at = ? WHERE id = ? AND state = 'waiting' AND waits_on <> ?",
                params![waits_on, now(), id, waits_on],
            )? == 1)
        })
    }

    /// Applies a `waiting` handover: its row turns `applied` and the
    /// handover is recorded, in one transaction. None, with nothing written,
    /// when the row is no longer `waiting` or its bound has passed.
    pub fn apply_deferred_handover(
        &self,
        item: &str,
        thread: &str,
        next: &Handover,
    ) -> Result<Option<ThreadRecord>, StorageError> {
        self.with("apply deferred handover", |conn| {
            transaction(conn, false, || {
                let at = now();
                let applied = execute(
                    conn,
                    "UPDATE deferred_handovers SET state = 'applied', updated_at = ? WHERE id = ? AND thread = ? AND state = 'waiting' AND expires_at > ?",
                    params![at, item, thread, at],
                )? == 1;
                if !applied {
                    return Ok(None);
                }
                hand_over_in(conn, thread, next,None).map(Some)
            })
        })
    }

    /// The cap of `queue`: 1 until one is set.
    pub fn queue_cap(&self, queue: &str) -> Result<i64, StorageError> {
        self.with("read queue cap", |conn| {
            Ok(query_value(
                conn,
                "SELECT max FROM queue_caps WHERE queue = ?",
                params![queue],
            )?
            .unwrap_or(1))
        })
    }

    /// Sets the cap of `queue`; the schema refuses anything outside 1 to 8.
    pub fn set_queue_cap(&self, queue: &str, max: i64, set_by: &str) -> Result<(), StorageError> {
        self.with("set queue cap", |conn| {
            execute(
                conn,
                "INSERT INTO queue_caps (queue, max, set_by, updated_at) VALUES (?, ?, ?, ?) ON CONFLICT(queue) DO UPDATE SET max = excluded.max, set_by = excluded.set_by, updated_at = excluded.updated_at",
                params![queue, max, set_by, now()],
            )?;
            Ok(())
        })
    }

    pub fn queue_hold(&self, queue: &str) -> Result<bool, StorageError> {
        self.with("read queue hold", |conn| {
            Ok(query_value::<i64>(
                conn,
                "SELECT hold FROM queue_caps WHERE queue = ?",
                params![queue],
            )?
            .is_some_and(|hold| hold == 1))
        })
    }

    pub fn set_queue_hold(
        &self,
        queue: &str,
        hold: bool,
        set_by: &str,
    ) -> Result<(), StorageError> {
        self.with("set queue hold", |conn| {
            execute(
                conn,
                "INSERT INTO queue_caps (queue, max, hold, set_by, updated_at) VALUES (?, 1, ?, ?, ?) ON CONFLICT(queue) DO UPDATE SET hold = excluded.hold, set_by = excluded.set_by, updated_at = excluded.updated_at",
                params![queue, hold, set_by, now()],
            )?;
            Ok(())
        })
    }

    /// The `queued` item that will start `project/slug`, if any.
    pub fn queued_slug(&self, project: &str, slug: &str) -> Result<Option<String>, StorageError> {
        self.with("read queued slug", |conn| {
            query_value(
                conn,
                "SELECT id FROM queued_starts WHERE state = 'queued' AND project = ? AND slug = ? ORDER BY created_at, rowid LIMIT 1",
                params![project, slug],
            )
        })
    }
}
