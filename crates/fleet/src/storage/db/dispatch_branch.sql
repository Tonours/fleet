-- The branch that the thread of a dispatch holds, in the GitHub repository `owner/name`: no
-- thread of this machine and no other dispatch may take it meanwhile.
ALTER TABLE dispatches ADD COLUMN repo TEXT;
ALTER TABLE dispatches ADD COLUMN branch TEXT;
CREATE INDEX dispatches_branch ON dispatches(branch) WHERE branch IS NOT NULL;
-- The branches that such a thread left for another one: it may have pushed them.
CREATE TABLE dispatch_past_branches (
    branch TEXT NOT NULL,
    dispatch TEXT NOT NULL,
    PRIMARY KEY (branch, dispatch)
);
