-- A managed mission exists before Linear can observe the creation. These
-- references outlive their source rows, including pruned threads.
CREATE TABLE desktop_missions (
    issue TEXT PRIMARY KEY,
    identifier TEXT,
    data TEXT NOT NULL,
    changed TEXT NOT NULL
);
CREATE INDEX mission_identifier ON desktop_missions(identifier);
CREATE TABLE mission_plans (
    issue TEXT NOT NULL, revision INTEGER NOT NULL,
    data TEXT NOT NULL, PRIMARY KEY(issue, revision)
);
CREATE TABLE mission_operations (
    operation TEXT PRIMARY KEY, digest TEXT NOT NULL, issue TEXT NOT NULL,
    action TEXT NOT NULL, outcome TEXT NOT NULL, recorded TEXT NOT NULL
);
CREATE TABLE mission_threads (
    thread TEXT PRIMARY KEY, issue TEXT NOT NULL,
    grant_id TEXT NOT NULL, role TEXT NOT NULL
);
CREATE INDEX mission_children ON mission_threads(issue, grant_id);
CREATE TABLE mission_prs (
    issue TEXT NOT NULL, thread TEXT NOT NULL, url TEXT NOT NULL,
    number INTEGER NOT NULL, state TEXT NOT NULL,
    PRIMARY KEY(issue, thread, url)
);
CREATE TRIGGER mission_pr_observed AFTER UPDATE OF pr_number,pr_url,pr_state ON threads
WHEN NEW.pr_number IS NOT NULL AND NEW.pr_url IS NOT NULL AND NEW.pr_state IS NOT NULL
BEGIN
    INSERT INTO mission_prs(issue,thread,url,number,state)
    SELECT issue,NEW.id,NEW.pr_url,NEW.pr_number,NEW.pr_state FROM mission_threads WHERE thread=NEW.id
    ON CONFLICT(issue,thread,url) DO UPDATE SET state=excluded.state;
END;
CREATE TRIGGER mission_pr_linked AFTER INSERT ON mission_threads
BEGIN
    INSERT OR IGNORE INTO mission_prs(issue,thread,url,number,state)
    SELECT NEW.issue,id,pr_url,pr_number,pr_state FROM threads WHERE id=NEW.thread
    AND pr_number IS NOT NULL AND pr_url IS NOT NULL AND pr_state IS NOT NULL;
END;
