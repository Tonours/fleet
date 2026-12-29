CREATE TABLE factory_studies (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    orders TEXT NOT NULL CHECK (json_valid(orders)),
    status TEXT NOT NULL CHECK (status IN ('running','complete','failed')),
    body TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(body)),
    started_at TEXT NOT NULL,
    ended_at TEXT,
    CHECK ((ended_at IS NULL) = (status = 'running'))
);
CREATE UNIQUE INDEX factory_studies_running ON factory_studies(status) WHERE status = 'running';
CREATE TABLE factory_improvements (
    id TEXT PRIMARY KEY,
    study INTEGER NOT NULL REFERENCES factory_studies(seq),
    body TEXT NOT NULL CHECK (json_valid(body)),
    state TEXT NOT NULL DEFAULT 'open' CHECK (state IN ('open','started','dismissed')),
    work TEXT,
    decided_at TEXT,
    CHECK ((decided_at IS NULL) = (state = 'open')),
    CHECK ((work IS NOT NULL) = (state = 'started'))
);
