//! An order written straight to the database, for a rig that starts none.

use rusqlite::Connection;
use std::path::Path;

/// An open order `id` of `thread`, on `branch` of the checkout `repo`.
pub fn carry(database: &Path, id: &str, thread: &str, repo: &str, branch: &str) {
    let conn = Connection::open(database).expect("database");
    conn.execute(
        "UPDATE threads SET repo = ?2 WHERE id = ?1 AND repo IS NULL",
        [thread, repo],
    )
    .expect("checkout");
    conn
        .execute(
            "INSERT INTO factory_orders (id, request, project, slug, repo, thread, tier, recipe, recipe_digest, phase, seq, created_at, branch, branches)
             SELECT ?1, ?1, coalesce(t.project, 'p1'), coalesce(t.slug, ?1), ?3, ?2, 'standard',
                '{}', 'd', 'building', 1, coalesce(t.created_at, '2026-01-01T00:00:00.000Z'), ?4, json_array(?4)
             FROM (SELECT 1) LEFT JOIN threads t ON t.id = ?2",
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

/// Notes a whole review of order `id` on `axis`, with the grade of each finding and of
/// each open question.
pub fn reviewed(database: &Path, id: &str, axis: &str, findings: &[&str], questions: &[&str]) {
    let graded = |grades: &[&str]| {
        let found = |grade| serde_json::json!({ "severity": grade, "text": "Look here." });
        grades.iter().map(found).collect::<Vec<_>>()
    };
    let body = serde_json::json!({
        "axis": axis, "status": "complete", "findings": graded(findings), "questions": graded(questions),
    });
    Connection::open(database)
        .expect("database")
        .execute(
            "INSERT INTO factory_facts (order_id, source_key, kind, producer, body, observed_at)
             VALUES (?1, hex(randomblob(8)), 'review_end', 'daemon', ?2, '2026-01-01T00:00:00.000Z')",
            [id, &body.to_string()],
        )
        .expect("review");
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
