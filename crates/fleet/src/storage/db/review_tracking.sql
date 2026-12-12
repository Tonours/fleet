-- Only a newly confirmed, pinned request creates a watch. Never infer
-- permission from the historical Slack receipts in v87.
CREATE TABLE review_tracking (
    request TEXT PRIMARY KEY REFERENCES review_requests(operation),
    issue TEXT NOT NULL, head TEXT NOT NULL,
    phase TEXT NOT NULL DEFAULT 'waiting', detail TEXT,
    attempted INTEGER, observed INTEGER, due INTEGER NOT NULL DEFAULT 0,
    stopped TEXT, worker TEXT UNIQUE
);
CREATE INDEX review_tracking_due ON review_tracking(due);
CREATE TABLE review_batches (
    id INTEGER PRIMARY KEY,
    request TEXT NOT NULL REFERENCES review_tracking(request),
    thread TEXT NOT NULL, ask TEXT NOT NULL UNIQUE,
    baseline TEXT NOT NULL, sources TEXT NOT NULL,
    watermark INTEGER NOT NULL, started INTEGER NOT NULL,
    report TEXT, finished TEXT
);
CREATE UNIQUE INDEX one_review_batch ON review_batches(request) WHERE finished IS NULL;
CREATE TABLE review_choices (
    question TEXT PRIMARY KEY, batch INTEGER NOT NULL REFERENCES review_batches(id),
    answered INTEGER NOT NULL DEFAULT 0
);
CREATE TRIGGER review_question AFTER INSERT ON questions WHEN NEW.from_thread IS NOT NULL
    AND NEW.chain NOT LIKE 'breaker:%' AND NEW.chain NOT LIKE 'relay:%'
BEGIN
    INSERT INTO review_choices(question,batch)
    SELECT NEW.id,b.id FROM review_batches b WHERE b.thread=NEW.from_thread
      AND b.finished IS NULL AND b.report IS NULL;
END;
-- Desktop, grouped, CLI and Herdr resolutions all update questions.
CREATE TRIGGER review_choice AFTER UPDATE OF status ON questions WHEN NEW.from_thread IS NOT NULL
BEGIN
    DELETE FROM review_choices WHERE question=NEW.id AND NEW.status='withdrawn';
    -- Asking the same question again can reopen its existing id.
    INSERT INTO review_choices(question,batch)
    SELECT NEW.id,b.id FROM review_batches b WHERE b.thread=NEW.from_thread
      AND OLD.status='withdrawn' AND NEW.status='open'
      AND NEW.chain NOT LIKE 'breaker:%' AND NEW.chain NOT LIKE 'relay:%'
      AND b.finished IS NULL AND b.report IS NULL;
    UPDATE review_choices SET answered=(NEW.status='answered' AND NEW.answered_by IS 'owner')
    WHERE question=NEW.id;
    UPDATE review_batches SET watermark=coalesce((SELECT max(id) FROM pr_proofs),0)
    WHERE finished IS NULL AND NEW.status='answered' AND id IN (
       SELECT batch FROM review_choices WHERE question=NEW.id
       UNION SELECT b.id FROM review_batches b JOIN review_tracking w ON b.request=w.request
       JOIN mission_threads m ON m.issue=w.issue WHERE m.thread=NEW.from_thread
    );
END;
-- A source version owns one reply across head changes, restarts and
-- worker replacement. The reminder belongs to a set of source versions.
CREATE TABLE review_actions (
    id INTEGER PRIMARY KEY, request TEXT NOT NULL REFERENCES review_tracking(request),
    operation TEXT NOT NULL UNIQUE, kind TEXT NOT NULL, head TEXT NOT NULL,
    at INTEGER NOT NULL, outcome TEXT NOT NULL, reference TEXT
);
CREATE INDEX review_actions_history ON review_actions(request,id);
CREATE TRIGGER review_withdrawn AFTER UPDATE OF revoked ON review_requests WHEN NEW.revoked IS NOT NULL
BEGIN
    UPDATE review_tracking SET stopped='withdrawn' WHERE request=NEW.operation AND stopped IS NULL;
    UPDATE review_batches SET finished='withdrawn' WHERE request=NEW.operation AND finished IS NULL;
END;
