ALTER TABLE factory_orders ADD COLUMN branch TEXT;
UPDATE factory_orders SET branch = (SELECT branch FROM threads WHERE threads.id = factory_orders.thread);
CREATE TRIGGER factory_orders_branch AFTER UPDATE OF branch ON threads WHEN NEW.branch IS NOT NULL BEGIN
    UPDATE factory_orders SET branch = NEW.branch WHERE thread = NEW.id AND closed_at IS NULL;
END;
