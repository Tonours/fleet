-- A session can rotate without changing the thread. Keep each result's first
-- observation, so reading the same check again never makes it look recent.
CREATE TABLE work_results (
    thread TEXT NOT NULL REFERENCES threads(id) ON DELETE CASCADE,
    source TEXT NOT NULL CHECK(source IN ('ci','check')),
    reference TEXT NOT NULL,
    revision TEXT NOT NULL,
    label TEXT NOT NULL,
    completed INTEGER,
    observed INTEGER NOT NULL,
    CHECK(completed IS NULL OR (completed > 0 AND completed <= observed))
);
CREATE UNIQUE INDEX work_run ON work_results(thread,source,revision,reference,coalesce(completed,0));
CREATE INDEX work_latest ON work_results(thread,coalesce(completed,observed) DESC);

-- The active session explicitly replaces its current activity and dependencies.
-- No heartbeat, note or phase change can write a verification result.
CREATE TABLE work_activity (
    thread TEXT PRIMARY KEY REFERENCES threads(id) ON DELETE CASCADE,
    session TEXT,
    phase TEXT NOT NULL CHECK(phase IN ('code','tests','review','waiting')),
    next_step TEXT NOT NULL,
    correction TEXT,
    observed INTEGER NOT NULL
);
CREATE TABLE work_dependencies (
    thread TEXT NOT NULL REFERENCES work_activity(thread) ON DELETE CASCADE,
    kind TEXT NOT NULL CHECK(kind IN ('agent','owner','external')),
    target TEXT NOT NULL,
    reason TEXT NOT NULL,
    since INTEGER NOT NULL,
    PRIMARY KEY(thread,kind,target),
    CHECK(kind <> 'agent' OR target <> thread)
);
