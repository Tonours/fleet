CREATE TABLE factory_orders (
    id TEXT PRIMARY KEY,
    request TEXT NOT NULL,
    project TEXT NOT NULL,
    slug TEXT NOT NULL,
    repo TEXT NOT NULL,
    thread TEXT NOT NULL,
    tier TEXT NOT NULL,
    recipe TEXT NOT NULL CHECK (json_valid(recipe)),
    recipe_digest TEXT NOT NULL,
    phase TEXT NOT NULL CHECK (phase IN ('admitted','planning','building','checking','reviewing','ready','delivered','abandoned')),
    seq INTEGER NOT NULL CHECK (seq > 0),
    created_at TEXT NOT NULL,
    closed_at TEXT,
    CHECK ((closed_at IS NOT NULL) = (phase IN ('delivered','abandoned')))
);
CREATE UNIQUE INDEX factory_orders_request ON factory_orders(request) WHERE closed_at IS NULL;
CREATE TABLE factory_facts (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    order_id TEXT NOT NULL REFERENCES factory_orders(id),
    source_key TEXT NOT NULL UNIQUE,
    kind TEXT NOT NULL,
    producer TEXT NOT NULL,
    body TEXT NOT NULL CHECK (json_valid(body)),
    observed_at TEXT NOT NULL
);
CREATE INDEX factory_facts_order ON factory_facts(order_id, seq);
CREATE TRIGGER factory_facts_kept BEFORE DELETE ON factory_facts BEGIN
    SELECT RAISE(ABORT, 'a factory fact is never deleted');
END;
CREATE TRIGGER factory_facts_fixed BEFORE UPDATE ON factory_facts BEGIN
    SELECT RAISE(ABORT, 'a factory fact is never changed');
END;
