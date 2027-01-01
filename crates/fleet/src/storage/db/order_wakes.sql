-- The wakes that an agent got and that a fact of its order names, kept once their thread
-- and their row are pruned. A wake with neither a row nor a line here was dropped.
CREATE TABLE order_wakes (
    key TEXT PRIMARY KEY,
    started_at TEXT NOT NULL
);
