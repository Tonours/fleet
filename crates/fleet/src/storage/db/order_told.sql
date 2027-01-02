-- The other work that the agent of an order was told of: a thread, or the number of a PR.
CREATE TABLE factory_told (
    order_id TEXT NOT NULL REFERENCES factory_orders(id),
    work TEXT NOT NULL,
    PRIMARY KEY (order_id, work)
) WITHOUT ROWID;
