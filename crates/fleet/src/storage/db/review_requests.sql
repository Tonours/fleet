-- One owner confirmation concerns one PR revision and one audience.
-- A revoked delivery remains a historical fact. A missing reply, even
-- after revocation, never unlocks a second first post.
CREATE TABLE review_requests (
    id INTEGER PRIMARY KEY,
    repo TEXT NOT NULL, number INTEGER NOT NULL,
    operation TEXT NOT NULL UNIQUE,
    preview TEXT NOT NULL UNIQUE,
    proposal TEXT NOT NULL,
    state TEXT NOT NULL CHECK(state IN ('reserved','cancelled','unknown','refused','delivered')),
    confirmed INTEGER NOT NULL,
    dispatched INTEGER, channel TEXT, ts TEXT, reason TEXT, revoked INTEGER,
    CHECK (state <> 'delivered' OR (channel IS NOT NULL AND ts IS NOT NULL))
);
CREATE INDEX review_by_pull ON review_requests(repo,number,id);
CREATE UNIQUE INDEX one_review_request ON review_requests(repo,number)
    WHERE state IN ('reserved','unknown') OR (state='delivered' AND revoked IS NULL);
CREATE TABLE review_writes (
    operation TEXT PRIMARY KEY, digest TEXT NOT NULL,
    request TEXT NOT NULL REFERENCES review_requests(operation)
);
