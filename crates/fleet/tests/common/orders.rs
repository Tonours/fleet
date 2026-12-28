//! An order written straight to the database, for a rig that starts none.

use rusqlite::Connection;
use std::path::Path;

/// An open order `id` of `thread`, on `branch` of the checkout `repo`.
pub fn carry(database: &Path, id: &str, thread: &str, repo: &str, branch: &str) {
    Connection::open(database)
        .expect("database")
        .execute(
            "INSERT INTO factory_orders (id, request, project, slug, repo, thread, tier, recipe, recipe_digest, phase, seq, created_at, branch, branches)
             VALUES (?1, ?1, 'p1', ?1, ?3, ?2, 'standard', '{}', 'd', 'building', 1, '2026-01-01T00:00:00.000Z', ?4, json_array(?4))",
            [id, thread, repo, branch],
        )
        .expect("order");
}

/// Moves order `id` to `phase`.
pub fn reach(database: &Path, id: &str, phase: &str) {
    Connection::open(database)
        .expect("database")
        .execute(
            "UPDATE factory_orders SET phase = ? WHERE id = ?",
            [phase, id],
        )
        .expect("phase");
}

/// Closes order `id` as given up.
pub fn close(database: &Path, id: &str) {
    Connection::open(database)
        .expect("database")
        .execute(
            "UPDATE factory_orders SET phase = 'abandoned', closed_at = '2026-01-02T00:00:00.000Z' WHERE id = ?",
            [id],
        )
        .expect("close");
}
