//! Reviews and tickets.
use super::*;

impl Storage {
    /// `recordReview`: true when the review was new.
    pub fn record_review(&self, review: &NewReview) -> Result<bool, StorageError> {
        self.with("record review", |conn| {
            Ok(execute(
                conn,
                "INSERT OR IGNORE INTO reviews (id, repo, number, head, url, title, author, state, note, seen_at, ended_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                params![
                    review.id,
                    review.repo,
                    review.number,
                    review.head,
                    review.url,
                    review.title,
                    review.author,
                    review.state,
                    review.note,
                    review.seen_at,
                    review.ended_at,
                ],
            )? == 1)
        })
    }

    pub fn reviews_in(
        &self,
        states: &[ReviewState],
        limit: i64,
    ) -> Result<Vec<ReviewRecord>, StorageError> {
        self.reviews_in_orgs(states, limit, &[])
    }

    pub(crate) fn reviews_in_orgs(
        &self,
        states: &[ReviewState],
        limit: i64,
        orgs: &[String],
    ) -> Result<Vec<ReviewRecord>, StorageError> {
        self.with("read reviews", |conn| {
            let owners = serde_json::json!(orgs).to_string();
            let filter = if orgs.is_empty() {
                ""
            } else {
                "AND substr(repo,1,instr(repo,'/')-1) COLLATE NOCASE IN (SELECT value FROM json_each(?))"
            };
            let marks = vec!["?"; states.len()].join(", ");
            let sql = format!(
                "{REVIEW_SELECT} WHERE state IN ({marks}) {filter} ORDER BY seen_at DESC, rowid DESC LIMIT ?"
            );
            let mut values: Vec<&dyn ToSql> =
                states.iter().map(|state| state as &dyn ToSql).collect();
            if !orgs.is_empty() {
                values.push(&owners);
            }
            values.push(&limit);
            query_all(conn, &sql, values.as_slice(), review_row)
        })
    }

    pub fn set_review(&self, id: &str, patch: &ReviewPatch) -> Result<(), StorageError> {
        self.with("set review", |conn| {
            let mut columns: Vec<&str> = Vec::new();
            let mut values: Vec<&dyn ToSql> = Vec::new();
            if let Some(state) = &patch.state {
                columns.push("state = ?");
                values.push(state);
            }
            if let Some(note) = &patch.note {
                columns.push("note = ?");
                values.push(note);
            }
            if let Some(attempts) = &patch.attempts {
                columns.push("attempts = ?");
                values.push(attempts);
            }
            if let Some(session_id) = &patch.session_id {
                columns.push("session_id = ?");
                values.push(session_id);
            }
            if let Some(report) = &patch.report {
                columns.push("report = ?");
                values.push(report);
            }
            if let Some(verdict) = &patch.verdict {
                columns.push("verdict = ?");
                values.push(verdict);
            }
            if let Some(started_at) = &patch.started_at {
                columns.push("started_at = ?");
                values.push(started_at);
            }
            if let Some(ended_at) = &patch.ended_at {
                columns.push("ended_at = ?");
                values.push(ended_at);
            }
            if columns.is_empty() {
                return Ok(());
            }
            values.push(&id);
            execute(
                conn,
                &format!("UPDATE reviews SET {} WHERE id = ?", columns.join(", ")),
                values.as_slice(),
            )?;
            Ok(())
        })
    }

    /// `recordTicket`: true when the ticket was new.
    pub fn record_ticket(&self, ticket: &NewTicket) -> Result<bool, StorageError> {
        self.with("record ticket", |conn| {
            Ok(execute(
                conn,
                "INSERT OR IGNORE INTO tickets (id, identifier, team, team_id, project, title, url, state, seen_updated_at, note, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                params![
                    ticket.id,
                    ticket.identifier,
                    ticket.team,
                    ticket.team_id,
                    ticket.project,
                    ticket.title,
                    ticket.url,
                    ticket.state,
                    ticket.seen_updated_at,
                    ticket.note,
                    ticket.created_at,
                    ticket.created_at,
                ],
            )? == 1)
        })
    }

    pub fn ticket(&self, id: &str) -> Result<Option<TicketRecord>, StorageError> {
        self.with("read ticket", |conn| {
            query_one(
                conn,
                "SELECT * FROM tickets WHERE id = ?",
                params![id],
                ticket_row,
            )
        })
    }

    pub fn ticket_by_identifier(
        &self,
        identifier: &str,
    ) -> Result<Option<TicketRecord>, StorageError> {
        self.with("read ticket by identifier", |conn| {
            query_one(
                conn,
                "SELECT * FROM tickets WHERE identifier = ? ORDER BY updated_at DESC, rowid DESC LIMIT 1",
                params![identifier],
                ticket_row,
            )
        })
    }

    pub fn thread_ticket(&self, thread: &str) -> Result<Option<TicketRecord>, StorageError> {
        self.with("read the ticket of a thread", |conn| {
            query_one(
                conn,
                "SELECT * FROM tickets WHERE thread = ? ORDER BY updated_at DESC, rowid DESC LIMIT 1",
                params![thread],
                ticket_row,
            )
        })
    }

    /// Open tickets first, followed by recently closed tickets. Count the exact
    /// same rows as the page, including when more than a page is still open.
    pub(crate) fn board_tickets(
        &self,
        open: &[TicketState],
        closed: &[TicketState],
        since: &str,
        limit: i64,
    ) -> Result<Page<TicketRecord>, StorageError> {
        self.with("read board tickets", |conn| {
            let rows = query_all(
                conn,
                "WITH visible AS (
                    SELECT rowid AS position, 0 AS closed, created_at AS ordered_at FROM tickets
                        WHERE state IN (SELECT value FROM json_each(?1))
                    UNION ALL
                    SELECT rowid, 1, updated_at FROM tickets
                        WHERE state IN (SELECT value FROM json_each(?2)) AND updated_at >= ?3
                 ), page AS (
                    SELECT *, count(*) OVER () AS total FROM visible
                    ORDER BY closed, ordered_at, position LIMIT ?4
                 )
                 SELECT t.*, page.total FROM page JOIN tickets t ON t.rowid = page.position
                 ORDER BY page.closed, page.ordered_at, page.position",
                params![json_text(open)?, json_text(closed)?, since, limit],
                |row| Ok((ticket_row(row)?, row.get("total")?)),
            )?;
            let total = rows.first().map_or(0, |(_, total)| *total);
            Ok(Page {
                total,
                items: rows.into_iter().map(|(ticket, _)| ticket).collect(),
            })
        })
    }

    /// The tickets in any of `states`, oldest first.
    pub fn tickets_since(
        &self,
        states: &[TicketState],
        since: &str,
    ) -> Result<Vec<TicketRecord>, StorageError> {
        self.with("read recent tickets", |conn| {
            let marks = vec!["?"; states.len()].join(", ");
            let sql = format!(
                "SELECT * FROM tickets WHERE state IN ({marks}) AND updated_at >= ? ORDER BY updated_at, rowid"
            );
            let mut values: Vec<&dyn ToSql> =
                states.iter().map(|state| state as &dyn ToSql).collect();
            values.push(&since);
            query_all(conn, &sql, values.as_slice(), ticket_row)
        })
    }

    pub fn tickets_in(
        &self,
        states: &[TicketState],
        limit: i64,
    ) -> Result<Vec<TicketRecord>, StorageError> {
        self.with("read tickets", |conn| {
            let marks = vec!["?"; states.len()].join(", ");
            let sql = format!(
                "SELECT * FROM tickets WHERE state IN ({marks}) ORDER BY created_at, rowid LIMIT ?"
            );
            let mut values: Vec<&dyn ToSql> =
                states.iter().map(|state| state as &dyn ToSql).collect();
            values.push(&limit);
            query_all(conn, &sql, values.as_slice(), ticket_row)
        })
    }

    pub fn set_ticket(&self, id: &str, patch: &TicketPatch, at: &str) -> Result<(), StorageError> {
        self.with("set ticket", |conn| {
            update_ticket(conn, id, None, patch, at)?;
            Ok(())
        })
    }

    /// `set_ticket` only while the ticket is in `state` at `revision`: true
    /// when a row changed.
    pub fn set_ticket_if(
        &self,
        id: &str,
        state: TicketState,
        revision: i64,
        patch: &TicketPatch,
        at: &str,
    ) -> Result<bool, StorageError> {
        self.with("set ticket", |conn| {
            Ok(update_ticket(conn, id, Some((state, revision)), patch, at)? == 1)
        })
    }

    pub fn review_launches_since(&self, at: &str) -> Result<i64, StorageError> {
        self.with("count review launches", |conn| {
            let count: Option<i64> = query_value(
                conn,
                "SELECT coalesce(sum(attempts + (state IN ('running', 'reviewed'))), 0) AS count FROM reviews WHERE started_at >= ?",
                params![at],
            )?;
            Ok(count.unwrap_or(0))
        })
    }
}
