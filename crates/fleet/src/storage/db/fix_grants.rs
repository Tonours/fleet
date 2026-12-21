//! The owner's `@fleet fix` grants (migration 97): one per ticket, answering the
//! Linear intake's approval question once, while the ticket keeps the content,
//! team and project read when the owner sent the command.
use super::*;

/// One `@fleet fix` grant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FixGrant {
    /// Linear's issue id.
    pub ticket_id: String,
    pub identifier: String,
    pub project: String,
    /// The Linear team key.
    pub team: String,
    /// `fix_hash` of the ticket's snapshot when the owner sent the command.
    pub content: String,
    /// Whether the grant already reopened a settled ticket.
    pub reopened: bool,
    pub created_at: String,
    /// Names this write alone, so withdrawing it never takes an equal grant written later.
    pub grant_id: String,
}

fn grant_row(row: &Row<'_>) -> rusqlite::Result<FixGrant> {
    Ok(FixGrant {
        ticket_id: row.get("ticket_id")?,
        identifier: row.get("identifier")?,
        project: row.get("project")?,
        team: row.get("team")?,
        content: row.get("content")?,
        reopened: row.get::<_, i64>("reopened")? != 0,
        created_at: row.get("created_at")?,
        grant_id: row
            .get::<_, Option<String>>("grant_id")?
            .unwrap_or_default(),
    })
}

impl Storage {
    /// Records a grant; a newer one for the same ticket replaces it.
    pub fn grant_fix(&self, grant: &FixGrant) -> Result<(), StorageError> {
        self.with("grant fix", |conn| {
            execute(
                conn,
                "INSERT OR REPLACE INTO linear_fix_grants (ticket_id, identifier, project, team, content, reopened, created_at, grant_id) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
                params![
                    grant.ticket_id,
                    grant.identifier,
                    grant.project,
                    grant.team,
                    grant.content,
                    i64::from(grant.reopened),
                    grant.created_at,
                    grant.grant_id
                ],
            )?;
            Ok(())
        })
    }

    pub fn fix_grant(&self, ticket_id: &str) -> Result<Option<FixGrant>, StorageError> {
        self.with("read fix grant", |conn| {
            query_one(
                conn,
                "SELECT * FROM linear_fix_grants WHERE ticket_id = ?",
                params![ticket_id],
                grant_row,
            )
        })
    }

    pub fn drop_fix_grant(&self, ticket_id: &str) -> Result<(), StorageError> {
        self.with("drop fix grant", |conn| {
            execute(
                conn,
                "DELETE FROM linear_fix_grants WHERE ticket_id = ?",
                params![ticket_id],
            )?;
            Ok(())
        })
    }

    /// Drops `grant` only while it is still the ticket's grant, so a failed attempt
    /// never deletes a newer grant another fix wrote meanwhile.
    pub fn withdraw_fix_grant(&self, grant: &FixGrant) -> Result<(), StorageError> {
        self.with("withdraw fix grant", |conn| {
            execute(
                conn,
                "DELETE FROM linear_fix_grants WHERE ticket_id = ? AND grant_id = ?",
                params![grant.ticket_id, grant.grant_id],
            )?;
            Ok(())
        })
    }

    /// Marks that the grant reopened its ticket, so it never reopens it again.
    pub fn mark_fix_reopened(&self, ticket_id: &str) -> Result<(), StorageError> {
        self.with("mark fix reopened", |conn| {
            execute(
                conn,
                "UPDATE linear_fix_grants SET reopened = 1 WHERE ticket_id = ?",
                params![ticket_id],
            )?;
            Ok(())
        })
    }
}
