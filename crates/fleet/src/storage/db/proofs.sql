-- Evidence survives thread pruning. The sequence orders checks even when
-- two testers use the same wall clock. Metadata reads never load images.
CREATE TABLE pr_proofs (
    id INTEGER PRIMARY KEY,
    issue TEXT NOT NULL, repo TEXT NOT NULL, number INTEGER NOT NULL,
    head TEXT NOT NULL, scenario TEXT NOT NULL, observation TEXT NOT NULL
);
CREATE INDEX proofs_by_revision ON pr_proofs(issue,repo,number,head,scenario,id);
CREATE INDEX proofs_by_pull ON pr_proofs(issue,repo,number,id);
CREATE INDEX proof_links ON mission_prs(number);
CREATE TABLE proof_files (
    proof INTEGER NOT NULL, side TEXT NOT NULL, digest TEXT NOT NULL,
    png BLOB NOT NULL, PRIMARY KEY(proof,side)
);
-- Owner operations contain either a local receipt or a durable intent.
-- A pending publication fences other keys until readback settles it.
CREATE TABLE proof_operations (
    actor TEXT NOT NULL, operation TEXT NOT NULL, digest TEXT NOT NULL,
    issue TEXT NOT NULL, repo TEXT NOT NULL, number INTEGER NOT NULL,
    head TEXT NOT NULL, action TEXT NOT NULL, recorded TEXT NOT NULL,
    subject TEXT, expected TEXT, outcome TEXT NOT NULL,
    PRIMARY KEY(actor,operation)
);
CREATE INDEX proof_actions ON proof_operations(issue,repo,number,action);
CREATE UNIQUE INDEX one_proof_share ON proof_operations(subject) WHERE action='share';
CREATE UNIQUE INDEX one_pending_publication ON proof_operations(repo,number)
    WHERE action='publish' AND outcome='unknown';
