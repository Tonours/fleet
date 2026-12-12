---
status: accepted
date: 2026-12-12
---

# PR evidence belongs to the tested head

Fleet records each observation against a PR head and keeps its comparison commit and author through later pushes. Adding screenshots to that branch would invalidate the result, so the owner can separately publish a pair on a new evidence ref in the same repository. The daemon verifies the bytes at the pinned commit before linking them in the reviewed PR section, at the cost of permanent Git objects and possible CI runs.
