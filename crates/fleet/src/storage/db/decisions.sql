-- Historical ids deliberately survive the ordinary thread and question pruners.
CREATE TABLE decision_groups (
    id TEXT PRIMARY KEY, actor TEXT NOT NULL, request TEXT NOT NULL, digest TEXT NOT NULL,
    root TEXT NOT NULL, replaces TEXT, definition TEXT NOT NULL,
    active INTEGER NOT NULL DEFAULT 1, UNIQUE(actor,request)
);
CREATE INDEX decision_lineage ON decision_groups(root,active);
CREATE TABLE decision_members (
    decision TEXT NOT NULL, question TEXT NOT NULL, thread TEXT NOT NULL,
    PRIMARY KEY(decision,question)
);
CREATE INDEX decision_membership ON decision_members(question);
CREATE INDEX decision_sources ON decision_members(thread);
CREATE TRIGGER decision_changed AFTER UPDATE OF status,opened,escalation,recommended,recommended_text,options,text,plan,chain,from_thread ON questions
WHEN OLD.status <> NEW.status OR OLD.opened <> NEW.opened OR OLD.escalation IS NOT NEW.escalation
  OR OLD.recommended IS NOT NEW.recommended OR OLD.recommended_text IS NOT NEW.recommended_text
  OR OLD.options <> NEW.options OR OLD.text <> NEW.text OR OLD.plan <> NEW.plan
  OR OLD.chain <> NEW.chain OR OLD.from_thread IS NOT NEW.from_thread
BEGIN
    UPDATE decision_groups SET active=0 WHERE id IN (SELECT decision FROM decision_members WHERE question=OLD.id);
END;
CREATE TRIGGER decision_removed AFTER DELETE ON questions BEGIN
    UPDATE decision_groups SET active=0 WHERE id IN (SELECT decision FROM decision_members WHERE question=OLD.id);
END;
CREATE TRIGGER decision_scope AFTER UPDATE OF state,parent ON threads
WHEN (OLD.state IN ('resolved','failed')) <> (NEW.state IN ('resolved','failed')) OR OLD.parent IS NOT NEW.parent
BEGIN
    UPDATE decision_groups SET active=0 WHERE active=1 AND
        (root=OLD.id OR id IN (SELECT decision FROM decision_members WHERE thread=OLD.id OR thread IN (SELECT id FROM threads WHERE parent=OLD.id)));
END;
CREATE TABLE decision_receipts (
    operation TEXT PRIMARY KEY, digest TEXT NOT NULL, decision TEXT NOT NULL,
    answers TEXT NOT NULL, committed TEXT NOT NULL
);
CREATE TABLE decision_deliveries (
    question TEXT PRIMARY KEY, representative TEXT NOT NULL, operation TEXT NOT NULL,
    thread TEXT NOT NULL, payload TEXT, delivered TEXT
);
CREATE INDEX decision_outbox ON decision_deliveries(operation);
CREATE INDEX decision_batch ON decision_deliveries(representative);
CREATE TRIGGER decision_delivered AFTER UPDATE OF delivered_at ON questions
WHEN NEW.delivered_at IS NOT NULL AND OLD.delivered_at IS NULL
 AND EXISTS(SELECT 1 FROM decision_deliveries WHERE question=NEW.id AND representative=NEW.id)
BEGIN
    UPDATE decision_deliveries SET delivered=NEW.delivered_at WHERE representative=NEW.id;
    UPDATE questions SET delivered_at=NEW.delivered_at WHERE delivered_at IS NULL
        AND id IN (SELECT question FROM decision_deliveries WHERE representative=NEW.id);
END;
