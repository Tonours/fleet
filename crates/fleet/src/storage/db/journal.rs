//! The journal (migration 67): one append-only table of what the daemon did,
//! written in the transaction of the write it records.

use super::*;

/// The longest text one event keeps, in characters.
const JOURNAL_TEXT_CHARS: usize = 200;

/// One row of `journal`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JournalEvent {
    pub seq: i64,
    pub at: String,
    pub kind: String,
    pub thread: Option<String>,
    pub subject: String,
    pub text: String,
    /// The thread's slug and project, while the thread row exists.
    pub slug: Option<String>,
    pub project: Option<String>,
}

/// What `journal_after` keeps; every set field must match.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct JournalFilter {
    pub thread: Option<String>,
    /// The project of the event's thread.
    pub project: Option<String>,
    /// The oldest `at` kept, an ISO timestamp as `iso_string` writes it.
    pub since: Option<String>,
}

/// The `WHERE` both journal reads share: `?1` and `?2` bound the `seq`, then
/// the thread, project and since filters, each skipped when NULL.
const JOURNAL_WHERE: &str = "FROM journal j LEFT JOIN threads t ON t.id = j.thread
    WHERE j.seq > ?1 AND j.seq < ?2
    AND (?3 IS NULL OR j.thread = ?3)
    AND (?4 IS NULL OR t.project = ?4)
    AND (?5 IS NULL OR j.at >= ?5)";

/// An answer of `journal_after`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JournalPage {
    /// Ascending by `seq`, the newest at most `limit` above the cursor.
    pub events: Vec<JournalEvent>,
    /// The last `seq` returned, else the cursor sent.
    pub next: Option<i64>,
    /// The events above the cursor older than the first one returned.
    pub skipped: i64,
    /// The cursor was above the newest `seq` and was read as no cursor.
    pub reset: bool,
}

/// Appends one event inside the caller's transaction; it never opens one, so
/// the event commits or rolls back with the write it records.
pub(super) fn journal_in(
    conn: &Connection,
    kind: &str,
    thread: Option<&str>,
    subject: &str,
    text: &str,
) -> Res<()> {
    let text: String = text.chars().take(JOURNAL_TEXT_CHARS).collect();
    execute(
        conn,
        "INSERT INTO journal (at, kind, thread, subject, text) VALUES (?, ?, ?, ?, ?)",
        params![now(), kind, thread, subject, text],
    )?;
    Ok(())
}

/// A wake recorded: its key, its rule and cause.
pub(super) fn journal_wake(
    conn: &Connection,
    thread: &str,
    key: &str,
    rule: WakeRuleName,
    cause: Option<&str>,
) -> Res<()> {
    journal_in(conn, "wake", Some(thread), key, &wake_label(rule, cause))
}

/// A source event received.
pub(super) fn journal_source(conn: &Connection, event: &SourceEvent) -> Res<()> {
    journal_in(
        conn,
        "source",
        None,
        &format!("{}:{}", event.source, event.key),
        &format!("{} {} {}", event.source, event.key, event.mode),
    )
}

/// A step pushed to a CI incident, by the incident's PR and thread.
pub(super) fn journal_ci(conn: &Connection, incident: i64, kind: &str, head: &str) -> Res<()> {
    let row: Option<(String, String)> = conn
        .query_row(
            "SELECT thread, pr FROM ci_incidents WHERE id = ?",
            params![incident],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((thread, pr)) = row else {
        return Ok(());
    };
    let head: String = head.chars().take(7).collect();
    journal_in(conn, "ci", Some(&thread), &pr, &format!("{kind} {head}"))
}

/// A wake as words: the rule, then its cause (`review by alice`,
/// `checks failed: lint, test`).
pub fn wake_label(rule: WakeRuleName, cause: Option<&str>) -> String {
    let rule = match rule {
        WakeRuleName::ReviewCommented => "review",
        rule => rule.as_str(),
    };
    match cause {
        None => rule.to_string(),
        Some(cause) if cause.starts_with("by ") => format!("{rule} {cause}"),
        Some(cause) => format!("{rule}: {cause}"),
    }
}

impl Storage {
    /// The newest `limit` events with `seq` above `after` that pass `filter`,
    /// ascending, and how many older ones, above `after` or from the start,
    /// they leave out. A cursor
    /// above the newest `seq` ever given is read as no cursor and flagged
    /// `reset`; pruning every row keeps that `seq`, so it never resets.
    pub fn journal_after(
        &self,
        after: Option<i64>,
        limit: usize,
        filter: &JournalFilter,
    ) -> Result<JournalPage, StorageError> {
        self.with("read the journal", |conn| {
            transaction(conn, false, || {
                let newest: i64 = conn.query_row(
                    "SELECT COALESCE((SELECT seq FROM sqlite_sequence WHERE name = 'journal'), 0)",
                    [],
                    |row| row.get(0),
                )?;
                let reset = after.is_some_and(|after| after > newest);
                let after = after.filter(|_| !reset);
                let JournalFilter {
                    thread,
                    project,
                    since,
                } = filter;
                let mut events = query_all(
                    conn,
                    &format!(
                        "SELECT j.seq, j.at, j.kind, j.thread, j.subject, j.text, t.slug, t.project {JOURNAL_WHERE} ORDER BY j.seq DESC LIMIT ?6"
                    ),
                    params![
                        after.unwrap_or(0),
                        i64::MAX,
                        thread,
                        project,
                        since,
                        i64::try_from(limit).unwrap_or(i64::MAX)
                    ],
                    |row| {
                        Ok(JournalEvent {
                            seq: row.get(0)?,
                            at: row.get(1)?,
                            kind: row.get(2)?,
                            thread: row.get(3)?,
                            subject: row.get(4)?,
                            text: row.get(5)?,
                            slug: row.get(6)?,
                            project: row.get(7)?,
                        })
                    },
                )?;
                events.reverse();
                let skipped = match events.first() {
                    Some(first) => conn.query_row(
                        &format!("SELECT count(*) {JOURNAL_WHERE}"),
                        params![after.unwrap_or(0), first.seq, thread, project, since],
                        |row| row.get(0),
                    )?,
                    None => 0,
                };
                let next = events.last().map(|event| event.seq).or(after);
                Ok(JournalPage {
                    events,
                    next,
                    skipped,
                    reset,
                })
            })
        })
    }

    /// The identity of this database's journal, written by migration 67.
    pub fn journal_epoch(&self) -> Result<String, StorageError> {
        self.with("read the journal epoch", |conn| {
            Ok(conn.query_row("SELECT epoch FROM journal_meta", [], |row| row.get(0))?)
        })
    }
}
