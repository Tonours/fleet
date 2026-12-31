---
status: accepted
date: 2026-12-31
tags: [orders, threads, github]
affected_components: [crates/fleet/src/daemon/orders/overlap.rs, crates/fleet/src/daemon/orders/look.rs, crates/fleet/src/daemon/threads/wake.rs, app/desktop]
---

# An order names the work that crosses it

Several agents work in one repository at a time, and none knew of the others. Two orders could mend the same defect, and their owner found out at the merge.

**The daemon names the other live work that changes the files of an order.** These are the files that its branch changes and those that its plan names, so the first plan can already tell. The others are the live threads, with what they have not committed, and the open PRs.

**It is information.** No phase, evidence, review or hold reads it, and Fleet closes nothing for it. The agent is asked to read the other change, and to ask the owner when both solve the same problem.

**It wakes nobody.** The next wake names each new overlap once, whatever that wake is for. The order keeps which ones its agent was told of, by the id of the thread or the number of the PR.

**Only a name, a title and the shared files are shown.** An agent still reads no order but its own. Anybody can write the title of a PR, so a wake leaves it out.

**What was not read is said.** An empty list means that there is none.

## Considered options

- **Hold an order that crosses another.** Rejected: two changes of one file are most often fine, and Git says when they are not.
- **Wake the agent at once.** Rejected: each push of the others could cost a turn.
- **A loop that reads the worktrees.** Rejected: they are read when an answer or a wake needs them, or when the open PRs changed. These come with the look at the PR of an order that already happens each minute.
- **Count a folder that the plan names.** Rejected: `crates/` would cross half of the work in progress.

## Consequences

- One query of GitHub a minute for each repository with an open order grows by its last 50 open PRs, with 100 files each. Past that, the answer says what it leaves out. When this query fails it is asked again without them, so an order never loses the look at its own PR.
- The open PRs are kept in memory. They are unknown from a start of the daemon to its first look, and once the last list is five minutes old.
- A thread placed on another machine shows by its PR alone.
- A thread whose PR was merged or closed counts by what it has not committed: after a squash, the rest would differ from the base for ever.
