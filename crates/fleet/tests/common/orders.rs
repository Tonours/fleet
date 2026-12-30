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

/// Notes a fact of order `id`.
pub fn note(database: &Path, id: &str, kind: &str) {
    Connection::open(database)
        .expect("database")
        .execute(
            "INSERT INTO factory_facts (order_id, source_key, kind, producer, body, observed_at)
             VALUES (?1, ?1 || ?2, ?2, 'daemon', '{}', '2026-01-01T00:00:00.000Z')",
            [id, kind],
        )
        .expect("fact");
}

/// Moves order `id` to `phase`, judged on commit `head` of PR `number`.
pub fn reach(database: &Path, id: &str, phase: &str, number: i64, head: &str) {
    let seen = serde_json::json!({ "number": number, "head": head }).to_string();
    Connection::open(database)
        .expect("database")
        .execute(
            "UPDATE factory_orders SET phase = ?, seen = ? WHERE id = ?",
            [phase, &seen, id],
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
