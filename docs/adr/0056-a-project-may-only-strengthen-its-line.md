---
status: accepted
date: 2026-12-29
tags: [factory, authority, etabli, desktop]
affected_components: [crates/fleet/src/daemon/orders/workflow.rs, crates/fleet/src/daemon/orders.rs, app/desktop/src/FactoryLine.tsx]
---

# A project may only strengthen its line

An order follows Etabli's recipe ([ADR 0055](0055-an-order-carries-one-change-to-its-merge-on-recorded-evidence.md)). Projects differ: one wants a changelog line in every change, another keeps its migrations out of orders. The owner wants to see that line and change it in the window, without a second copy of the recipe that drifts from Etabli's.

**A project adds, it never takes away.** Its file holds what it asks on top: steps the agent does and reports, names of files and folders no order may change, a Threat review of every change, a reviewer to ask first, fewer wakes before the owner is told, and guidance for the agent. It has no field to drop a piece of evidence, a floor, a review round or the owner's merge, so no value of it can.

**The file is the owner's.** It is `workflows/<project>.json` in Fleet's configuration, read when an order starts, with no restart. Only the owner's terminal or window writes it through Fleet. No agent has a command for it, not even as a proposal.

**A save replaces the whole file, over the revision that was read.** Another revision is refused, and the window shows the changes again against the line as it is now.

**An order keeps the line it started with.** What the project added is pinned in the order's recipe, and its digest covers it. A file that cannot be read starts no order: a missing demand must not pass for no demand.

## What it does not protect against

A step of the project's own is reported by the agent and shown as `declared`: Fleet does not check it. A demand that a machine can check belongs in the CI of the project. As in ADR 0055, an agent under the owner's account can reach the file.

## Considered options

- **A free graph of steps.** It would let a line drop a review or merge by itself, and one owner with one kind of change has no use for branches.
- **A copy of the recipe for each project.** Each would have to follow Etabli's changes by hand.
- **A section of the project's Markdown file.** That file needs a restart to be read, and its text goes to every agent of the project, not to orders alone.
- **A table in the database.** The rest of the configuration is files, which the owner can read, copy and mend without Fleet.

## Consequences

- Good: a lesson from an order becomes a line of the file, and shows in the next order's evidence.
- Bad: each step costs the agent a sentence at every version it hands over. Five is the most.
- Review with ADR 0055.
