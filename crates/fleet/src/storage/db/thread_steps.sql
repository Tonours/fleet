CREATE TABLE thread_steps (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    thread TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('stage', 'wait')),
    value TEXT NOT NULL,
    at TEXT NOT NULL
);
CREATE INDEX thread_steps_thread ON thread_steps (thread, seq);
CREATE TRIGGER thread_steps_thread_insert AFTER INSERT ON threads
BEGIN
    INSERT INTO thread_steps (thread, kind, value, at)
    SELECT NEW.id, 'stage',
        CASE
            WHEN NEW.state = 'resolved' AND NEW.kept IS NOT NULL THEN 'failed'
            WHEN NEW.state = 'resolved' THEN 'done'
            WHEN NEW.state = 'failed' THEN 'failed'
            WHEN NEW.pr_number IS NULL OR NEW.pr_url IS NULL OR NEW.pr_state IS NULL THEN 'progress'
            WHEN NEW.pr_state IN ('MERGED', 'CLOSED') THEN 'progress'
            WHEN NEW.pr_waiting IN ('checks running', 'checks failed') THEN 'checks'
            WHEN NEW.pr_waiting = 'draft' THEN 'progress'
            WHEN NEW.pr_waiting IN ('awaiting review', 'changes requested', 'approved, waiting for a merge') THEN 'review'
            WHEN NEW.pr_ready IS NOT NULL THEN 'review'
            ELSE 'progress'
        END,
        strftime('%Y-%m-%dT%H:%M:%fZ', 'now');
END;
CREATE TRIGGER thread_steps_thread_update AFTER UPDATE OF state, kept, pr_number, pr_url, pr_state, pr_waiting, pr_ready ON threads
BEGIN
    INSERT INTO thread_steps (thread, kind, value, at)
    SELECT NEW.id, 'stage', s.stage, strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
    FROM (
        SELECT CASE
            WHEN NEW.state = 'resolved' AND NEW.kept IS NOT NULL THEN 'failed'
            WHEN NEW.state = 'resolved' THEN 'done'
            WHEN NEW.state = 'failed' THEN 'failed'
            WHEN NEW.pr_number IS NULL OR NEW.pr_url IS NULL OR NEW.pr_state IS NULL THEN 'progress'
            WHEN NEW.pr_state IN ('MERGED', 'CLOSED') THEN 'progress'
            WHEN NEW.pr_waiting IN ('checks running', 'checks failed') THEN 'checks'
            WHEN NEW.pr_waiting = 'draft' THEN 'progress'
            WHEN NEW.pr_waiting IN ('awaiting review', 'changes requested', 'approved, waiting for a merge') THEN 'review'
            WHEN NEW.pr_ready IS NOT NULL THEN 'review'
            ELSE 'progress'
        END AS stage
    ) AS s
    WHERE EXISTS (SELECT 1 FROM thread_steps WHERE thread = NEW.id)
        AND s.stage IS NOT (SELECT value FROM thread_steps WHERE thread = NEW.id AND kind = 'stage' ORDER BY seq DESC LIMIT 1);
END;
CREATE TRIGGER thread_steps_thread_delete AFTER DELETE ON threads
BEGIN
    DELETE FROM thread_steps WHERE thread = OLD.id;
END;
CREATE TRIGGER thread_steps_question_insert AFTER INSERT ON questions
BEGIN
    INSERT INTO thread_steps (thread, kind, value, at)
    SELECT w.thread, 'wait', w.want, strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
    FROM (
        SELECT NEW.from_thread AS thread,
            CASE WHEN EXISTS (SELECT 1 FROM questions WHERE from_thread = NEW.from_thread AND status = 'open' AND escalated_at IS NOT NULL) THEN 'open' ELSE 'closed' END AS want
    ) AS w
    WHERE w.thread IS NOT NULL
        AND EXISTS (SELECT 1 FROM thread_steps WHERE thread = w.thread)
        AND w.want IS NOT coalesce((SELECT value FROM thread_steps WHERE thread = w.thread AND kind = 'wait' ORDER BY seq DESC LIMIT 1), 'closed');
END;
CREATE TRIGGER thread_steps_question_update AFTER UPDATE OF status, escalated_at, from_thread ON questions
BEGIN
    INSERT INTO thread_steps (thread, kind, value, at)
    SELECT w.thread, 'wait', w.want, strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
    FROM (
        SELECT NEW.from_thread AS thread,
            CASE WHEN EXISTS (SELECT 1 FROM questions WHERE from_thread = NEW.from_thread AND status = 'open' AND escalated_at IS NOT NULL) THEN 'open' ELSE 'closed' END AS want
    ) AS w
    WHERE w.thread IS NOT NULL
        AND EXISTS (SELECT 1 FROM thread_steps WHERE thread = w.thread)
        AND w.want IS NOT coalesce((SELECT value FROM thread_steps WHERE thread = w.thread AND kind = 'wait' ORDER BY seq DESC LIMIT 1), 'closed');
    INSERT INTO thread_steps (thread, kind, value, at)
    SELECT w.thread, 'wait', w.want, strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
    FROM (
        SELECT OLD.from_thread AS thread,
            CASE WHEN EXISTS (SELECT 1 FROM questions WHERE from_thread = OLD.from_thread AND status = 'open' AND escalated_at IS NOT NULL) THEN 'open' ELSE 'closed' END AS want
    ) AS w
    WHERE w.thread IS NOT NULL
        AND EXISTS (SELECT 1 FROM thread_steps WHERE thread = w.thread)
        AND w.want IS NOT coalesce((SELECT value FROM thread_steps WHERE thread = w.thread AND kind = 'wait' ORDER BY seq DESC LIMIT 1), 'closed');
END;
CREATE TRIGGER thread_steps_question_delete AFTER DELETE ON questions
BEGIN
    INSERT INTO thread_steps (thread, kind, value, at)
    SELECT w.thread, 'wait', w.want, strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
    FROM (
        SELECT OLD.from_thread AS thread,
            CASE WHEN EXISTS (SELECT 1 FROM questions WHERE from_thread = OLD.from_thread AND status = 'open' AND escalated_at IS NOT NULL) THEN 'open' ELSE 'closed' END AS want
    ) AS w
    WHERE w.thread IS NOT NULL
        AND EXISTS (SELECT 1 FROM thread_steps WHERE thread = w.thread)
        AND w.want IS NOT coalesce((SELECT value FROM thread_steps WHERE thread = w.thread AND kind = 'wait' ORDER BY seq DESC LIMIT 1), 'closed');
END;
