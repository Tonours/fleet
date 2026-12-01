CREATE TABLE ci_incidents (
    id INTEGER PRIMARY KEY,
    thread TEXT NOT NULL REFERENCES threads(id) ON DELETE CASCADE,
    pr TEXT NOT NULL, failed_head TEXT NOT NULL, failed_at TEXT NOT NULL,
    wake INTEGER UNIQUE REFERENCES wakes(id) ON DELETE SET NULL
);
CREATE INDEX ci_incidents_thread ON ci_incidents(thread, id);
CREATE TABLE ci_reads (
    thread TEXT PRIMARY KEY REFERENCES threads(id) ON DELETE CASCADE,
    pr TEXT NOT NULL, head TEXT NOT NULL, checks TEXT NOT NULL, read_at TEXT NOT NULL,
    unobserved INTEGER NOT NULL DEFAULT 0,
    incident INTEGER REFERENCES ci_incidents(id) ON DELETE SET NULL
);
CREATE TABLE ci_steps (
    id INTEGER PRIMARY KEY,
    incident INTEGER NOT NULL REFERENCES ci_incidents(id) ON DELETE CASCADE,
    kind TEXT NOT NULL CHECK(kind IN ('failure','delivered','commit','running','passed','failed')),
    head TEXT NOT NULL, at TEXT NOT NULL
);
CREATE INDEX ci_steps_incident ON ci_steps(incident, id);
CREATE INDEX ci_steps_window ON ci_steps(at, incident);
CREATE UNIQUE INDEX ci_steps_delivery ON ci_steps(incident) WHERE kind='delivered';
CREATE TABLE thread_pr_targets (
    thread TEXT PRIMARY KEY REFERENCES threads(id) ON DELETE CASCADE,
    url TEXT NOT NULL COLLATE NOCASE
);
