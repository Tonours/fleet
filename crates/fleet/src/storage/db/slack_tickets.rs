//! Ticket requests made from Slack (migration 95): the thread of the mention, told once of
//! the discussion's ticket. A keyless `@fleet fix` adds the ticket Fleet creates and takes
//! (migration 98).
use super::*;

/// One `@fleet ticket` discussion waiting to post its ticket in the mention's thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlackTicket {
    /// The fleet thread of the discussion.
    pub thread: String,
    pub channel: String,
    /// The Slack thread root of the mention.
    pub root_ts: String,
    pub created_at: String,
    /// `pending`, `done` (posted) or `unavailable` (nothing to post).
    pub state: String,
    /// When the first send began: a row attempted with no send line left is not sent again.
    pub attempted_at: Option<String>,
    pub fix: Option<TicketFix>,
}

/// The fix a keyless `@fleet fix` owes: each field is written once, in this order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TicketFix {
    pub since: String,
    pub direct: bool,
    /// The id Fleet chose for the issue, stored before it asks Linear to create it.
    pub issue: Option<String>,
    /// `pending` (asked), `created` (Linear said so), `found` (seen after a lost answer)
    /// or `absent`.
    pub create: Option<String>,
    pub missed_at: Option<String>,
    pub key: Option<String>,
    pub url: Option<String>,
    /// The team id, title and description Linear returned on create: the reference the
    /// take compares the issue with.
    pub team: Option<String>,
    pub title: Option<String>,
    pub description: Option<String>,
    pub take_at: Option<String>,
    /// The owner's private reply; the row is settled from here on.
    pub reply: Option<String>,
    pub settled_at: Option<String>,
}

/// What Linear returned for the issue Fleet created.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FixCreated {
    pub key: String,
    pub url: String,
    pub team: String,
    pub title: String,
    pub description: String,
}

impl SlackTicket {
    /// Whether the row may still post or expire later: a plain row for a day after its
    /// start, a fix row for a day after its reply and always while its outcome is open.
    pub fn open_since(&self, before: &str) -> bool {
        match &self.fix {
            None => self.created_at.as_str() >= before,
            Some(fix) => fix.settled_at.as_deref().is_none_or(|at| at >= before),
        }
    }
}

fn ticket_row(row: &Row<'_>) -> rusqlite::Result<SlackTicket> {
    let since: Option<String> = row.get("fix_since")?;
    let fix = match since {
        Some(since) => Some(TicketFix {
            since,
            direct: row.get::<_, Option<bool>>("fix_direct")?.unwrap_or(false),
            issue: row.get("fix_issue")?,
            create: row.get("fix_create")?,
            missed_at: row.get("fix_missed_at")?,
            key: row.get("fix_key")?,
            url: row.get("fix_url")?,
            team: row.get("fix_team")?,
            title: row.get("fix_title")?,
            description: row.get("fix_description")?,
            take_at: row.get("fix_take_at")?,
            reply: row.get("fix_reply")?,
            settled_at: row.get("fix_settled_at")?,
        }),
        None => None,
    };
    Ok(SlackTicket {
        thread: row.get("thread")?,
        channel: row.get("channel")?,
        root_ts: row.get("root_ts")?,
        created_at: row.get("created_at")?,
        state: row.get("state")?,
        attempted_at: row.get("attempted_at")?,
        fix,
    })
}

/// Records a ticket request with its thread, in the thread's admission transaction.
pub(super) fn insert_slack_ticket_on(
    conn: &Connection,
    thread: &str,
    ticket: &SlackTicketStart,
    created_at: &str,
) -> Res<()> {
    let fix = ticket.fix.as_ref();
    execute(
        conn,
        "INSERT INTO slack_tickets (thread, channel, root_ts, created_at, fix_since, fix_direct) VALUES (?, ?, ?, ?, ?, ?)",
        params![
            thread,
            ticket.channel,
            ticket.root_ts,
            created_at,
            fix.map(|fix| fix.since.as_str()),
            fix.map(|fix| fix.direct)
        ],
    )?;
    Ok(())
}

/// The rows a sweep settles as expired: plain rows a day after their start, fix rows a day
/// after their reply; [`SlackTicket::open_since`] is the same rule.
const EXPIRED: &str =
    "state = 'pending' AND ((fix_since IS NULL AND created_at < ?1) OR fix_settled_at < ?1)";

impl Storage {
    /// Records a ticket request; one row per discussion.
    pub fn insert_slack_ticket(
        &self,
        thread: &str,
        channel: &str,
        root_ts: &str,
        created_at: &str,
    ) -> Result<(), StorageError> {
        self.with("insert slack ticket", |conn| {
            execute(
                conn,
                "INSERT OR IGNORE INTO slack_tickets (thread, channel, root_ts, created_at) VALUES (?, ?, ?, ?)",
                params![thread, channel, root_ts, created_at],
            )?;
            Ok(())
        })
    }

    pub fn pending_slack_tickets(&self) -> Result<Vec<SlackTicket>, StorageError> {
        self.with("pending slack tickets", |conn| {
            query_all(
                conn,
                "SELECT * FROM slack_tickets WHERE state = 'pending' ORDER BY created_at, thread",
                [],
                ticket_row,
            )
        })
    }

    pub fn slack_ticket(&self, thread: &str) -> Result<Option<SlackTicket>, StorageError> {
        self.with("read slack ticket", |conn| {
            query_one(
                conn,
                "SELECT * FROM slack_tickets WHERE thread = ?",
                params![thread],
                ticket_row,
            )
        })
    }

    /// Settles a pending row as `done` or `unavailable` and drops the send line of its
    /// reply in the same transaction; false when it was settled already.
    pub fn settle_slack_ticket(
        &self,
        thread: &str,
        state: &str,
        at: &str,
    ) -> Result<bool, StorageError> {
        self.with("settle slack ticket", |conn| {
            transaction(conn, true, || {
                execute(
                    conn,
                    "DELETE FROM slack_sending WHERE kind = 'notice' AND generation = '' AND item IN (SELECT root_ts || '/ticket:' || thread FROM slack_tickets WHERE thread = ? AND state = 'pending')",
                    params![thread],
                )?;
                Ok(execute(
                    conn,
                    "UPDATE slack_tickets SET state = ?, settled_at = ? WHERE thread = ? AND state = 'pending'",
                    params![state, at, thread],
                )? == 1)
            })
        })
    }

    /// Forgets the first send of a row whose send verifiably did not happen.
    pub fn clear_slack_ticket_attempt(&self, thread: &str) -> Result<(), StorageError> {
        self.with("clear slack ticket attempt", |conn| {
            execute(
                conn,
                "UPDATE slack_tickets SET attempted_at = NULL WHERE thread = ? AND state = 'pending'",
                params![thread],
            )?;
            Ok(())
        })
    }

    /// Stores the key a plain ticket request reported, before its link is posted, so the
    /// thread stays held even when that post never lands or the row expired meanwhile.
    pub fn hold_slack_ticket_key(&self, thread: &str, key: &str) -> Result<(), StorageError> {
        self.with("hold slack ticket key", |conn| {
            execute(
                conn,
                "UPDATE slack_tickets SET fix_key = ? WHERE thread = ? AND fix_since IS NULL AND fix_key IS NULL",
                params![key, thread],
            )?;
            Ok(())
        })
    }

    /// Marks the first send of a pending row, before its `slack_sending` line exists.
    pub fn attempt_slack_ticket(&self, thread: &str, at: &str) -> Result<(), StorageError> {
        self.with("attempt slack ticket", |conn| {
            execute(
                conn,
                "UPDATE slack_tickets SET attempted_at = ? WHERE thread = ? AND state = 'pending' AND attempted_at IS NULL",
                params![at, thread],
            )?;
            Ok(())
        })
    }

    /// Settles the rows past `before` (see [`EXPIRED`]) as `unavailable` and drops the send
    /// line of their reply in the same transaction; returns how many.
    pub fn expire_slack_tickets(&self, before: &str, at: &str) -> Result<usize, StorageError> {
        self.with("expire slack tickets", |conn| {
            transaction(conn, true, || {
                execute(
                    conn,
                    &format!("DELETE FROM slack_sending WHERE kind = 'notice' AND generation = '' AND item IN (SELECT root_ts || '/ticket:' || thread FROM slack_tickets WHERE {EXPIRED})"),
                    params![before],
                )?;
                execute(
                    conn,
                    &format!("UPDATE slack_tickets SET state = 'unavailable', settled_at = ?2 WHERE {EXPIRED}"),
                    params![before, at],
                )
            })
        })
    }

    /// The pending ticket request of a Slack thread, if any.
    pub fn pending_slack_ticket_at(
        &self,
        channel: &str,
        root_ts: &str,
    ) -> Result<Option<SlackTicket>, StorageError> {
        self.with("read slack ticket at", |conn| {
            query_one(
                conn,
                "SELECT * FROM slack_tickets WHERE channel = ? AND root_ts = ? AND state = 'pending' ORDER BY created_at LIMIT 1",
                params![channel, root_ts],
                ticket_row,
            )
        })
    }

    /// Whether a ticket request of a Slack thread posted its link, or may have, or wrote a
    /// ticket whose link it could not post: a plain request keeps the key it reported in
    /// `fix_key` too.
    pub fn posted_slack_ticket_at(
        &self,
        channel: &str,
        root_ts: &str,
    ) -> Result<bool, StorageError> {
        self.with("read posted slack ticket", |conn| {
            exists(
                conn,
                "SELECT 1 FROM slack_tickets WHERE channel = ? AND root_ts = ? AND (state = 'done' OR fix_key IS NOT NULL)",
                params![channel, root_ts],
            )
        })
    }

    /// One fix transition: `set` applies only where `when` holds on a pending fix row with
    /// no reply yet; true when it changed the row.
    fn fix_step(
        &self,
        what: &str,
        thread: &str,
        set: &str,
        when: &str,
        values: &[&dyn rusqlite::ToSql],
    ) -> Result<bool, StorageError> {
        self.with(what, |conn| {
            let sql = format!(
                "UPDATE slack_tickets SET {set} WHERE thread = ? AND state = 'pending' AND fix_since IS NOT NULL AND fix_reply IS NULL AND {when}"
            );
            let mut all: Vec<&dyn rusqlite::ToSql> = values.to_vec();
            all.push(&thread);
            Ok(execute(conn, &sql, all.as_slice())? == 1)
        })
    }

    /// Turns a fix to take only: the take no longer grants the intake's go. A take that
    /// already began re-reads the thread before its grant, and a retried one reads this.
    pub fn fix_take_only(&self, thread: &str) -> Result<bool, StorageError> {
        self.fix_step(
            "fix take only",
            thread,
            "fix_direct = 0",
            "fix_direct = 1",
            &[],
        )
    }

    /// Stores the id Fleet gives the issue, before it asks Linear to create it.
    pub fn begin_fix_create(&self, thread: &str, issue: &str) -> Result<bool, StorageError> {
        self.fix_step(
            "begin fix create",
            thread,
            "fix_issue = ?, fix_create = 'pending'",
            "fix_create IS NULL",
            &[&issue],
        )
    }

    /// Records the issue Linear said it created, with the values it returned.
    pub fn fix_created(&self, thread: &str, created: &FixCreated) -> Result<bool, StorageError> {
        self.fix_step(
            "fix created",
            thread,
            "fix_create = 'created', fix_key = ?, fix_url = ?, fix_team = ?, fix_title = ?, fix_description = ?",
            "fix_create = 'pending'",
            &[
                &created.key,
                &created.url,
                &created.team,
                &created.title,
                &created.description,
            ],
        )
    }

    /// Records an issue found after Linear's answer was lost, with its reply.
    pub fn fix_found(
        &self,
        thread: &str,
        key: &str,
        url: &str,
        reply: &str,
        at: &str,
    ) -> Result<bool, StorageError> {
        self.fix_step(
            "fix found",
            thread,
            "fix_create = 'found', fix_key = ?, fix_url = ?, fix_reply = ?, fix_settled_at = ?",
            "fix_create = 'pending'",
            &[&key, &url, &reply, &at],
        )
    }

    /// Records that Linear did not create the issue, with its reply.
    pub fn fix_absent(&self, thread: &str, reply: &str, at: &str) -> Result<bool, StorageError> {
        self.fix_step(
            "fix absent",
            thread,
            "fix_create = 'absent', fix_reply = ?, fix_settled_at = ?",
            "fix_create = 'pending'",
            &[&reply, &at],
        )
    }

    /// Records the first time Linear did not find the issue Fleet asked for.
    pub fn fix_missed(&self, thread: &str, at: &str) -> Result<bool, StorageError> {
        self.fix_step(
            "fix missed",
            thread,
            "fix_missed_at = ?",
            "fix_create = 'pending' AND fix_missed_at IS NULL",
            &[&at],
        )
    }

    /// Marks the take as begun, before any Linear write: a restart then never takes again.
    pub fn begin_fix_take(&self, thread: &str, at: &str) -> Result<bool, StorageError> {
        self.fix_step(
            "begin fix take",
            thread,
            "fix_take_at = ?",
            "fix_create = 'created' AND fix_take_at IS NULL",
            &[&at],
        )
    }

    /// Stores the owner's reply for a fix with no create in flight; the row is settled
    /// from here on.
    pub fn fix_replied(&self, thread: &str, reply: &str, at: &str) -> Result<bool, StorageError> {
        self.fix_step(
            "fix replied",
            thread,
            "fix_reply = ?, fix_settled_at = ?",
            "(fix_create IS NULL OR fix_create = 'created')",
            &[&reply, &at],
        )
    }
}
