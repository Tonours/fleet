-- An order can outlive its agent. Keep the count if the thread is pruned
-- before the closing fact can record it. NULL means no observation.
ALTER TABLE factory_orders ADD COLUMN pruned_owner_questions INTEGER CHECK (pruned_owner_questions >= 0);
-- Preserve the loss of the thread even when its question count was unknown.
-- Earlier schemas kept no thread generation. A replacement could reuse
-- every field of the old admission, so no existing order has a proven
-- thread binding. Keep its recorded facts without attaching live work.
ALTER TABLE factory_orders ADD COLUMN thread_pruned INTEGER NOT NULL DEFAULT 0 CHECK (thread_pruned IN (0,1));
UPDATE factory_orders SET thread_pruned = 1;
-- Capture the checkout at admission. Resolving a symlink again when the
-- owner decides a verdict could silently move old evidence to a new repo.
-- Leave earlier orders NULL: their paths cannot prove a historical match.
ALTER TABLE factory_orders ADD COLUMN checkout TEXT;

-- A retained session can outlive its thread. Capture the admission while
-- it is known, even if the clock went backwards before the pane started.
CREATE INDEX factory_orders_thread ON factory_orders(thread);
DROP TRIGGER factory_orders_branch;
CREATE TRIGGER factory_orders_branch AFTER UPDATE OF branch ON threads WHEN NEW.branch IS NOT NULL BEGIN
    UPDATE factory_orders SET branch = NEW.branch, branches = (
        SELECT json_group_array(value) FROM (
            SELECT value FROM json_each(factory_orders.branches) UNION SELECT NEW.branch
        )
    ) WHERE thread = NEW.id AND closed_at IS NULL AND thread_pruned = 0
        AND created_at = NEW.created_at AND project = NEW.project AND slug = NEW.slug AND repo = NEW.repo;
END;

ALTER TABLE sessions ADD COLUMN factory_order TEXT;
CREATE TRIGGER factory_session AFTER INSERT ON sessions WHEN NEW.thread IS NOT NULL BEGIN
    UPDATE sessions SET factory_order = (
        SELECT o.id FROM factory_orders o JOIN threads t ON t.id = o.thread
            AND t.created_at = o.created_at AND t.project = o.project
            AND t.slug = o.slug AND t.repo = o.repo
        WHERE o.thread = NEW.thread AND o.thread_pruned = 0
            AND (o.closed_at IS NULL OR NEW.started_at <= o.closed_at)
        ORDER BY o.rowid DESC LIMIT 1
    ) WHERE id = NEW.id;
END;

-- Existing questions also lack a proven admission. New questions record
-- their order when asked.
ALTER TABLE questions ADD COLUMN factory_order TEXT;

CREATE TABLE factory_learning (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    order_id TEXT REFERENCES factory_orders(id),
    improvement TEXT REFERENCES factory_improvements(id),
    kind TEXT NOT NULL,
    body TEXT NOT NULL CHECK (length(CAST(body AS BLOB)) <= 65536 AND json_valid(body) AND json_type(body) = 'object'),
    recorded_at TEXT NOT NULL,
    CHECK ((order_id IS NOT NULL AND improvement IS NULL AND kind = 'outcome')
        OR (order_id IS NULL AND improvement IS NOT NULL AND kind IN ('launch','confirm','dismiss','receipt','activate','verdict','report')))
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

-- Earlier open proposals named a project without its checkout or route.
-- Leave these unbound until the owner confirms the current target with
-- launchLegacy. An evidence order may belong to a different project.
-- For started work, schemas 104 through 108 kept the work id and decision time.
-- Recover orders by their persistent primary key, even when the clock moves
-- back. A reusable thread id proves no admission, even inside the original
-- study-to-decision window, so keep those decisions without a launch binding.
-- Historical ids that appear in both tables are also ambiguous.
-- The original path is only a hint for an explicit owner confirmation.
-- Even an older checkout could have replaced the original before upgrade.
WITH recovered AS (
    SELECT i.id, i.decided_at, json_object(
        'kind', 'order', 'id', w.id, 'project', w.project, 'createdAt', w.created_at,
        'legacyRepo', w.repo
    ) AS event
    FROM factory_improvements i
    JOIN factory_studies s ON i.study = s.seq
    JOIN factory_orders w ON i.work = w.id
    WHERE i.state = 'started' AND s.status = 'complete'
        AND w.project = json_extract(i.body, '$.target')
        AND w.slug = json_extract(i.body, '$.slug')
        AND w.repo LIKE '/%'
        AND NOT EXISTS (SELECT 1 FROM threads t WHERE t.id = w.id)
)
INSERT INTO factory_learning(improvement, kind, body, recorded_at)
SELECT id, 'launch', event, decided_at FROM recovered
WHERE length(CAST(event AS BLOB)) <= 65536 ORDER BY decided_at, id;
