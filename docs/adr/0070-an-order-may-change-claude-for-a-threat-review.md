---
status: accepted
date: 2026-12-30
tags: [factory, review, etabli]
affected_components: [crates/fleet/src/daemon/orders]
---

# An order may change .claude for a Threat review

Etabli's recipe names files and folders that ask for more than its `standard` tier. An order that touched one could not end ([ADR 0055](0055-an-order-carries-one-change-to-its-merge-on-recorded-evidence.md)), and `.claude` was among them. An owner asked for a change to a skill of their project, and wrote in the request that the order could make it. The agent built it whole before it learned that nobody could allow it.

**The recipe opens a name, and Fleet asks for the review.** An open name is listed under `threat-review` beside `high-risk`. An order may change it, and each version then owes a Threat review that its agent cannot set aside. An earlier Fleet does not read the new list: it goes on refusing the name.

**The first name of a path decides.** `.claude/skills/x/scripts/run.sh` holds three names of the recipe. `.claude` comes first, so the file is open. `scripts/.claude/run.sh` is not. What a project reserves itself holds at any depth, in an open folder too: a project may only strengthen its line ([ADR 0056](0056-a-project-may-only-strengthen-its-line.md)).

**A change to `.claude` does not reach its reviewer.** Etabli's reviewer runs without the settings, the hooks and the skills of the checkout it reads, and Claude's with tools that only read. The instructions that other reviewers load, such as `AGENTS.md`, stay reserved.

**For the other names, the agent asks in time.** No answer of the owner lifts them. The agent is told so when it starts, and again when its plan names one. It then asks for the order to be abandoned, before it builds.

## Considered options

- **Open the folder with no review.** Rejected: it holds hooks and permissions, which act on the machine of everyone who works on the repository.
- **Take the name off the list.** Rejected: `skills` and `scripts` would still close most of the folder, and no review would be owed.
- **A leave that the owner gives to one order.** Rejected for this folder: the owner wants it open, not one more question. It can still come for the other names.
- **A field in the line of a project.** Rejected: each new project would meet the same refusal.

## Consequences

- A change to `.claude` costs one more review for each version.
- An open order keeps the recipe it started with. One that this refusal holds has to be abandoned, then asked for again.
