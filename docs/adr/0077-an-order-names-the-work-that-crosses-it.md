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

**It wakes nobody.** The next wake names each new overlap once, whatever that wake is for. A wake names ten at most and counts the others, which the next one names. They take the room that the wake leaves: they never cut its handoff note, nor keep it from its agent. The answer to a new plan counts as told, the same plan run again does not. The first PR of a thread that was named is the same work, and each other one is named too. Fleet keeps which ones the agent was told of, by the id of the thread or the number of the PR, beside the order and not among its facts: the agent reads these, and a new one voids a read of its PR that is under way.

**Only a name, a title and the shared files are shown.** An agent still reads no order but its own. Anybody can write the title of a PR, so a wake leaves it out.

**Only the same repository counts.** Two folders are of one repository when their origins have the same owner and name on `github.com` itself. An origin that Fleet cannot place there leaves the PRs unknown. The address is the one that git uses, after its rewrites, and it is read again each time: the look at the PR of an order and the overlaps speak of the same repository, and nothing of the last one stays once it changes.

**What was not read is said.** An empty list means that there is none. A folder that takes too long costs only what it holds. The rest is a count: a thread or a PR is named only beside a file that both change. A thread and its PR are one entry, which tells the files of the PR from those of the folder alone.

**An answer goes to who asked.** Reading the worktrees takes time, so Fleet checks again that the session and its order are still the same before it answers.

## Considered options

- **Hold an order that crosses another.** Rejected: two changes of one file are most often fine, and Git says when they are not.
- **Wake the agent at once.** Rejected: each push of the others could cost a turn.
- **A loop that reads the worktrees.** Rejected: they are read when an answer, a wake or the page of an order needs them, or when the open PRs changed. These come with the look at the PR of an order that already happens each minute.
- **Count a folder that the plan names.** Rejected: `crates/` would cross half of the work in progress.

## Consequences

- One query of GitHub a minute for each repository with an open order grows by its last 50 open PRs, with 100 files each. Past that, the answer says what it leaves out. When this query fails it is asked again without them, so an order never loses the look at its own PR.
- The open PRs are kept in memory. They are unknown from a start of the daemon to its first look, and once the last list is five minutes old.
- A thread placed on another machine shows by its PR alone.
- A thread whose PR was merged or closed counts by what it has not committed: after a squash, the rest would differ from the base for ever.
