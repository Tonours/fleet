-- Hub: one row per thread start sent to another machine of `[balancer]`.
CREATE TABLE dispatches (
    id TEXT PRIMARY KEY,
    project TEXT NOT NULL,
    slug TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('thread','discussion')),
    machine TEXT NOT NULL,
    -- Where it was sent, whatever `[balancer]` says since, and the identity of
    -- the database that answered there.
    ssh TEXT NOT NULL,
    fleet TEXT NOT NULL,
    state TEXT NOT NULL DEFAULT 'sent' CHECK (state IN ('sent','started','failed','closed')),
    thread TEXT,
    thread_state TEXT,
    error TEXT,
    read_at TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    CHECK (state <> 'started' OR thread IS NOT NULL)
);
CREATE UNIQUE INDEX dispatches_open_slug ON dispatches(project, slug) WHERE state IN ('sent','started');
-- Worker: the thread that each dispatch started here, or NULL for one that is
-- refused for good. It outlives the thread.
CREATE TABLE dispatch_receipts (
    dispatch TEXT PRIMARY KEY,
    thread TEXT,
    created_at TEXT NOT NULL
);
