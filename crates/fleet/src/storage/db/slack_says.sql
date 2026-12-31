CREATE TABLE slack_says (
    dedup_key TEXT PRIMARY KEY,
    channel TEXT NOT NULL,
    thread_ts TEXT,
    text_hash TEXT NOT NULL,
    attempt TEXT NOT NULL,
    floor_ts TEXT,
    ts TEXT,
    permalink TEXT,
    state TEXT NOT NULL CHECK (state IN ('sending', 'sent')),
    started_at TEXT NOT NULL,
    posted_at TEXT
);
