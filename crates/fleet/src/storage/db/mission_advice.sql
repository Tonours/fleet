CREATE TABLE desktop_advice (
    operation TEXT PRIMARY KEY REFERENCES desktop_turns(operation) ON DELETE CASCADE,
    mission TEXT NOT NULL,
    root TEXT NOT NULL,
    evidence TEXT NOT NULL,
    proposal TEXT,
    deliveries TEXT
);
