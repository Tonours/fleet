CREATE TABLE factory_learning (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    order_id TEXT REFERENCES factory_orders(id),
    improvement TEXT REFERENCES factory_improvements(id),
    kind TEXT NOT NULL,
    body TEXT NOT NULL CHECK (length(CAST(body AS BLOB)) <= 65536 AND json_valid(body) AND json_type(body) = 'object'),
    recorded_at TEXT NOT NULL,
    CHECK ((order_id IS NOT NULL AND improvement IS NULL AND kind = 'outcome')
        OR (order_id IS NULL AND improvement IS NOT NULL AND kind IN ('launch','dismiss','receipt','activate','verdict','report')))
);
CREATE INDEX factory_learning_order ON factory_learning(order_id, seq DESC) WHERE order_id IS NOT NULL;
CREATE INDEX factory_learning_improvement ON factory_learning(improvement, seq DESC) WHERE improvement IS NOT NULL;
CREATE INDEX factory_improvement_work ON factory_improvements(work) WHERE work IS NOT NULL;
CREATE TRIGGER factory_learning_kept BEFORE DELETE ON factory_learning BEGIN
    SELECT RAISE(ABORT, 'a learning event is never deleted');
END;
CREATE TRIGGER factory_learning_fixed BEFORE UPDATE ON factory_learning BEGIN
    SELECT RAISE(ABORT, 'a learning event is never changed');
END;
