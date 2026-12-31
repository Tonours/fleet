-- What the machine that placed a thread here says of its project relay's `go`. NULL: the
-- project of this machine says it.
ALTER TABLE relays ADD COLUMN go TEXT CHECK (go IN ('auto','owner'));
