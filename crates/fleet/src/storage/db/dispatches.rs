//! Thread starts sent to another machine (migrations 105 and 107): `dispatches` on the
//! hub that sends them, `dispatch_receipts` on the machine that runs them.
use super::*;

string_enum!(
    /// `Sent`: the machine has not confirmed a thread. `Started`: it has one.
    /// `Failed`: no machine has it. `Closed`: the slug is free again, or a
    /// thread of the hub took over.
    DispatchState {
        Sent => "sent",
        Started => "started",
        Failed => "failed",
        Closed => "closed",
    }
);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewDispatch {
    pub id: String,
    pub project: String,
    pub slug: String,
    pub kind: ThreadKind,
    pub machine: String,
    pub ssh: String,
    pub fleet: String,
    /// `owner/name`, lowercased.
    pub repo: String,
    /// The branch the start names. Without one, the machine makes it.
    pub branch: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DispatchRecord {
    pub id: String,
    pub project: String,
    pub slug: String,
    pub kind: ThreadKind,
    pub machine: String,
    pub ssh: String,
    pub fleet: String,
    pub state: DispatchState,
    pub thread: Option<String>,
    pub thread_state: Option<ThreadState>,
    pub error: Option<String>,
    pub read_at: Option<String>,
    pub branch: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

/// What this machine knows of a dispatch it started.
#[derive(Debug, Clone, PartialEq)]
pub struct Receipt {
    pub thread: String,
    /// `None` once the thread is pruned.
    pub record: Option<ThreadRecord>,
}

impl Receipt {
    /// Whether the thread still keeps its slug from another one.
    pub fn held(&self) -> bool {
        self.record
            .as_ref()
            .is_some_and(|thread| thread.state != ThreadState::Resolved || thread.kept.is_some())
    }
}

fn dispatch_row(row: &Row<'_>) -> rusqlite::Result<DispatchRecord> {
    Ok(DispatchRecord {
        id: row.get("id")?,
        project: row.get("project")?,
        slug: row.get("slug")?,
        kind: row.get("kind")?,
        machine: row.get("machine")?,
        ssh: row.get("ssh")?,
        fleet: row.get("fleet")?,
        state: row.get("state")?,
        thread: row.get("thread")?,
        thread_state: row.get("thread_state")?,
        error: row.get("error")?,
        read_at: row.get("read_at")?,
        branch: row.get("branch")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    })
}

/// Writes the receipt of `dispatch` with its thread, in the caller's
/// transaction. A dispatch that has one, or was refused, starts nothing more.
pub(super) fn insert_receipt_on(
    conn: &Connection,
    dispatch: &str,
    thread: &str,
    at: &str,
) -> Res<()> {
    if execute(
        conn,
        "INSERT OR IGNORE INTO dispatch_receipts (dispatch, thread, created_at) VALUES (?, ?, ?)",
        params![dispatch, thread, at],
    )? != 1
    {
        return Err(Failure::Refused(format!(
            "dispatch {dispatch} is already settled"
        )));
    }
    Ok(())
}

fn receipt_on(conn: &Connection, dispatch: &str) -> Res<Option<Receipt>> {
    let Some(thread) = query_value::<String>(
        conn,
        "SELECT thread FROM dispatch_receipts WHERE dispatch = ? AND thread IS NOT NULL",
        params![dispatch],
    )?
    else {
        return Ok(None);
    };
    let record = query_one(
        conn,
        "SELECT * FROM threads WHERE id = ?",
        params![thread],
        thread_row,
    )?;
    Ok(Some(Receipt { thread, record }))
}

/// Gives the slug of an unconfirmed dispatch to `thread`, in the transaction
/// that records it: the hub starts here what no machine started. The caller
/// holds the proof, which only the other machine can give: it refused the
/// start, or settled the dispatch without a thread. The thread must be the one the dispatch asked for.
pub(super) fn take_over_on(conn: &Connection, dispatch: &str, thread: &NewThread) -> Res<()> {
    if execute(
        conn,
        "UPDATE dispatches SET state = 'closed', thread = ?, updated_at = ?
         WHERE id = ? AND state = 'sent' AND project = ? AND slug = ? AND kind = ?",
        params![
            thread.id,
            now(),
            dispatch,
            thread.project,
            thread.slug,
            thread.kind.unwrap_or(ThreadKind::Thread),
        ],
    )? != 1
    {
        return Err(Failure::Refused(format!(
            "dispatch {dispatch} no longer waits for {}/{}",
            thread.project, thread.slug
        )));
    }
    Ok(())
}

/// Refuses a thread whose slug a thread on another machine holds.
pub(super) fn slug_free_on(conn: &Connection, project: &str, slug: &str) -> Res<()> {
    if exists(
        conn,
        "SELECT 1 FROM dispatches WHERE state IN ('sent','started') AND project = ? AND slug = ?",
        params![project, slug],
    )? {
        return Err(Failure::Refused(format!(
            "{project}/{slug} is already a thread on another machine"
        )));
    }
    Ok(())
}

/// The open dispatch whose thread has `branch`, as its id and `project/slug`. A
/// repository unknown on either side counts as the same one.
fn branch_on(conn: &Connection, repo: Option<&str>, branch: &str) -> Res<Option<(String, String)>> {
    query_one(
        conn,
        "SELECT id, project || '/' || slug AS holder FROM dispatches
         WHERE state IN ('sent','started') AND branch = ?1 AND (?2 IS NULL OR repo IS NULL OR repo = ?2)
         ORDER BY created_at, rowid LIMIT 1",
        params![branch, repo],
        |row| Ok((row.get("id")?, row.get("holder")?)),
    )
}

/// Refuses a slug that a thread of this machine holds. An ordinary start asks
/// before it records; one between two machines asks again in its transaction.
pub(super) fn no_thread_on(conn: &Connection, project: &str, slug: &str) -> Res<()> {
    if exists(
        conn,
        "SELECT 1 FROM threads WHERE (state <> 'resolved' OR kept IS NOT NULL) AND project = ? AND slug = ?",
        params![project, slug],
    )? {
        return Err(Failure::Refused(format!(
            "{project}/{slug} is already taken"
        )));
    }
    Ok(())
}

/// A new start of this slug replaces the ones that failed, which the owner has
/// then no need to see.
pub(super) fn replace_failed_on(conn: &Connection, project: &str, slug: &str) -> Res<()> {
    execute(
        conn,
        "UPDATE dispatches SET state = 'closed', updated_at = ?
         WHERE state = 'failed' AND project = ? AND slug = ?",
        params![now(), project, slug],
    )?;
    Ok(())
}

impl Storage {
    /// Records a start before it is sent. A thread or a dispatch that holds
    /// the slug refuses it, and so does a dispatch that holds the branch. The
    /// caller asks about the branches of this machine.
    pub fn record_dispatch(&self, new: &NewDispatch) -> Result<(), StorageError> {
        self.with("record dispatch", |conn| {
            transaction(conn, true, || {
                no_thread_on(conn, &new.project, &new.slug)?;
                slug_free_on(conn, &new.project, &new.slug)?;
                if let Some(branch) = &new.branch
                    && let Some((_, holder)) = branch_on(conn, Some(&new.repo), branch)?
                {
                    return Err(Failure::Refused(format!(
                        "branch {branch} is held by thread {holder} on another machine"
                    )));
                }
                replace_failed_on(conn, &new.project, &new.slug)?;
                let at = now();
                execute(
                    conn,
                    "INSERT INTO dispatches (id, project, slug, kind, machine, ssh, fleet, repo, branch, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                    params![new.id, new.project, new.slug, new.kind, new.machine, new.ssh, new.fleet, new.repo, new.branch, at, at],
                )?;
                Ok(())
            })
        })
    }

    /// The machine confirmed or read again the thread of an open dispatch.
    /// `false` when it is settled, or has another thread.
    pub fn dispatch_started(
        &self,
        id: &str,
        thread: &str,
        state: ThreadState,
        error: Option<&str>,
    ) -> Result<bool, StorageError> {
        self.with("record dispatched thread", |conn| {
            let at = now();
            Ok(execute(
                conn,
                "UPDATE dispatches SET state = 'started', thread = ?1, thread_state = ?2, error = ?3, read_at = ?4, updated_at = ?4
                 WHERE id = ?5 AND (state = 'sent' OR (state = 'started' AND thread = ?1))",
                params![thread, state, error, at, id],
            )? == 1)
        })
    }

    /// The branch that the thread of an open dispatch works on now. The one it
    /// leaves is kept apart.
    pub fn follow_dispatch_branch(&self, id: &str, branch: &str) -> Result<(), StorageError> {
        self.with("record dispatched branch", |conn| {
            transaction(conn, true, || {
                execute(
                    conn,
                    "INSERT OR IGNORE INTO dispatch_past_branches (branch, dispatch)
                     SELECT branch, id FROM dispatches WHERE id = ?2 AND state = 'started' AND branch <> ?1",
                    params![branch, id],
                )?;
                execute(
                    conn,
                    "UPDATE dispatches SET branch = ?1 WHERE id = ?2 AND state = 'started' AND branch IS NOT ?1",
                    params![branch, id],
                )?;
                Ok(())
            })
        })
    }

    /// The open dispatch whose thread holds `branch` of `repo` (`owner/name`,
    /// lowercased), as its id and `project/slug`. Without a repo, of any one.
    pub fn dispatch_on_branch(
        &self,
        repo: Option<&str>,
        branch: &str,
    ) -> Result<Option<(String, String)>, StorageError> {
        self.with("read dispatched branch", |conn| {
            branch_on(conn, repo, branch)
        })
    }

    /// Whether another machine has had a thread on `branch`, over or not: its
    /// commits may be on origin and not here.
    pub fn branch_was_sent(&self, repo: Option<&str>, branch: &str) -> Result<bool, StorageError> {
        self.with("read sent branch", |conn| {
            exists(
                conn,
                "SELECT 1 FROM dispatches WHERE read_at IS NOT NULL
                 AND (branch = ?1 OR id IN (SELECT dispatch FROM dispatch_past_branches WHERE branch = ?1))
                 AND (?2 IS NULL OR repo IS NULL OR repo = ?2)",
                params![branch, repo],
            )
        })
    }

    /// No machine has the thread of a dispatch, and none can start it any more:
    /// the caller has the same proof as for a thread that takes it over.
    pub fn fail_dispatch(&self, id: &str, error: &str) -> Result<bool, StorageError> {
        self.with("fail dispatch", |conn| {
            Ok(execute(
                conn,
                "UPDATE dispatches SET state = 'failed', error = ?, updated_at = ? WHERE id = ? AND state = 'sent'",
                params![error, now(), id],
            )? == 1)
        })
    }

    /// The thread of a dispatch no longer keeps its slug.
    pub fn close_dispatch(&self, id: &str) -> Result<bool, StorageError> {
        self.with("close dispatch", |conn| {
            Ok(execute(
                conn,
                "UPDATE dispatches SET state = 'closed', updated_at = ? WHERE id = ? AND state = 'started'",
                params![now(), id],
            )? == 1)
        })
    }

    /// A dispatch of this machine, over or not.
    pub fn dispatch(&self, id: &str) -> Result<Option<DispatchRecord>, StorageError> {
        self.with("read dispatch", |conn| {
            query_one(
                conn,
                "SELECT * FROM dispatches WHERE id = ?",
                [id],
                dispatch_row,
            )
        })
    }

    /// The dispatches that hold a slug, oldest first.
    pub fn open_dispatches(&self) -> Result<Vec<DispatchRecord>, StorageError> {
        self.with("read open dispatches", |conn| {
            query_all(
                conn,
                "SELECT * FROM dispatches WHERE state IN ('sent','started') ORDER BY created_at, rowid",
                [],
                dispatch_row,
            )
        })
    }

    /// The SSH alias and the Fleet of each machine that has had a thread of
    /// this one.
    pub fn dispatch_places(&self) -> Result<Vec<(String, String)>, StorageError> {
        self.with("read dispatch places", |conn| {
            query_all(
                conn,
                "SELECT DISTINCT ssh, fleet FROM dispatches WHERE read_at IS NOT NULL",
                [],
                |row| Ok((row.get("ssh")?, row.get("fleet")?)),
            )
        })
    }

    /// Whether a project has a live thread, here or on another machine.
    pub fn has_live_work(&self, project: &str) -> Result<bool, StorageError> {
        let elsewhere = self.open_dispatches()?;
        Ok(elsewhere.iter().any(|dispatch| dispatch.project == project)
            || self.live_threads(Some(project), 1)?.total > 0)
    }

    /// The open dispatch that holds this slug for a thread on another machine.
    pub fn dispatch_on(&self, project: &str, slug: &str) -> Result<Option<String>, StorageError> {
        self.with("read dispatched slug", |conn| {
            query_value(
                conn,
                "SELECT id FROM dispatches WHERE state IN ('sent','started') AND project = ? AND slug = ?",
                params![project, slug],
            )
        })
    }

    /// The dispatches that `reference` names, as `thread_by_ref` does for the
    /// threads of this machine: by the id of a thread that ran elsewhere, over
    /// or not, else by the slug of an open one.
    pub fn dispatches_by_ref(&self, reference: &str) -> Result<Vec<DispatchRecord>, StorageError> {
        let (project, slug) = match reference.split_once('/') {
            Some((project, slug)) => (Some(project), slug),
            None => (None, reference),
        };
        self.with("read dispatches by reference", |conn| {
            let exact = query_all(
                conn,
                "SELECT * FROM dispatches WHERE thread = ? AND read_at IS NOT NULL ORDER BY created_at, rowid",
                params![reference],
                dispatch_row,
            )?;
            if !exact.is_empty() {
                return Ok(exact);
            }
            query_all(
                conn,
                "SELECT * FROM dispatches WHERE state IN ('sent','started') AND slug = ?1 AND (?2 IS NULL OR project = ?2)
                 ORDER BY created_at, rowid",
                params![slug, project],
                dispatch_row,
            )
        })
    }

    /// The dispatches that failed at or after `since` and were not started
    /// again, oldest first.
    pub fn failed_dispatches(&self, since: &str) -> Result<Vec<DispatchRecord>, StorageError> {
        self.with("read failed dispatches", |conn| {
            query_all(
                conn,
                "SELECT * FROM dispatches WHERE state = 'failed' AND updated_at >= ?
                 ORDER BY created_at, rowid",
                params![since],
                dispatch_row,
            )
        })
    }

    /// Whether another machine placed `thread` here.
    pub fn was_placed(&self, thread: &str) -> Result<bool, StorageError> {
        Ok(self.placed_by(thread)?.is_some())
    }

    /// The dispatch of another machine that started `thread` here.
    pub fn placed_by(&self, thread: &str) -> Result<Option<String>, StorageError> {
        self.with("read thread receipt", |conn| {
            query_value(
                conn,
                "SELECT dispatch FROM dispatch_receipts WHERE thread = ? LIMIT 1",
                [thread],
            )
        })
    }

    /// The thread that a dispatch started here.
    pub fn dispatch_receipt(&self, dispatch: &str) -> Result<Option<Receipt>, StorageError> {
        self.with("read dispatch receipt", |conn| receipt_on(conn, dispatch))
    }

    /// The unknown effects, then the proposals, that threads placed here leave
    /// to the owner, each with its dispatch. A thread that has ended counts.
    pub fn placed_proposals(&self) -> Result<Vec<(String, ProposalRecord)>, StorageError> {
        self.with("read proposals of placed threads", |conn| {
            query_all(
                conn,
                "SELECT p.*, r.dispatch FROM proposals p JOIN dispatch_receipts r ON r.thread = p.agent
                 WHERE p.status IN ('pending', 'unknown') AND p.decider_at IS NOT NULL
                 GROUP BY p.id ORDER BY p.status = 'pending', p.expires_at, p.created_at, p.rowid",
                [],
                |row| Ok((row.get("dispatch")?, proposal_row(row)?)),
            )
        })
    }

    /// The thread that each dispatch in `ids` started here. One without a
    /// thread is refused for good in the same transaction, even while its start
    /// is on its way: the machine that sent it may then start it elsewhere.
    pub fn settle_dispatches(
        &self,
        ids: &[String],
    ) -> Result<BTreeMap<String, Receipt>, StorageError> {
        self.with("settle dispatches", |conn| {
            transaction(conn, true, || {
                let at = now();
                let mut found = BTreeMap::new();
                for id in ids {
                    execute(
                        conn,
                        "INSERT OR IGNORE INTO dispatch_receipts (dispatch, created_at) VALUES (?, ?)",
                        params![id, at],
                    )?;
                    if let Some(receipt) = receipt_on(conn, id)? {
                        found.insert(id.clone(), receipt);
                    }
                }
                Ok(found)
            })
        })
    }
}
