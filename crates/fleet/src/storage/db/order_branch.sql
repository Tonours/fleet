ALTER TABLE factory_orders ADD COLUMN branch TEXT;
-- Every branch the order's thread worked on: a PR opened on an earlier one is still the order's.
ALTER TABLE factory_orders ADD COLUMN branches TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(branches));
UPDATE factory_orders SET branch = t.branch, branches = json_array(t.branch)
    FROM threads t WHERE t.id = factory_orders.thread AND t.branch IS NOT NULL;
CREATE TRIGGER factory_orders_branch AFTER UPDATE OF branch ON threads WHEN NEW.branch IS NOT NULL BEGIN
    UPDATE factory_orders SET branch = NEW.branch, branches = (
        SELECT json_group_array(value) FROM (
            SELECT value FROM json_each(factory_orders.branches) UNION SELECT NEW.branch
        )
    ) WHERE thread = NEW.id AND closed_at IS NULL;
END;
