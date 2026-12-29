---
status: accepted
date: 2026-12-29
tags: [factory, authority, desktop]
affected_components: [crates/fleet/src/daemon/orders/lessons.rs, crates/fleet/src/daemon/orders/workflow.rs, app/desktop/src/FactoryLine.tsx]
---

# A line learns only by its owner

Each order leaves a record: the checks that failed on versions handed over, what the reviewers found, the tests taken away, the wakes that brought nothing. The same trouble comes back from one order to the next, and nobody rereads ten journals to see it. The owner wants the factory to learn from its own orders. It must not learn to pass its reviews more easily.

**Fleet counts, no model does.** It reads the last ten closed orders of a project and names what came back in two of them, three for a file that reviews keep naming. The same record always gives the same proposals, at no cost in tokens.

**A proposal is one addition to the line of the project.** A step, a line of guidance, a Threat review of every version, or fewer wakes before the owner is told. [ADR 0056](0056-a-project-may-only-strengthen-its-line.md) has no field that takes something away, so no lesson can.

**Fleet never applies one.** The window shows it with the orders it comes from. The owner adds it, through the same comparison and the same save as any other change, or sets it aside. What is set aside stays so until the owner takes it out of the file.

**An addition is followed by its effect.** For each trouble the line now answers, the window gives in how many orders it came before and after, ten at most on each side, from the line each order had pinned. These are counts, not a rate: ten orders prove little.

**The text of a review stays data.** Only two things of a record reach a proposal: the name of a required check, which the owner chose, and the path of a file, held to a narrow pattern. The sentence around them is Fleet's.

## Considered options

- **A model that reads the journals and writes the guidance.** It finds more, costs tokens for each order and puts text that came from a repository into the instructions of the next agents.
- **Applying a proposal that comes back often enough.** The line would grow with nobody to answer for it, and each step costs the agent something at every version.
- **Notes in a memory the agent reads.** Fleet Memory already does this for facts. A demand on every order belongs in the line, where the owner sees it.

## Consequences

- Good: a fault paid for twice becomes a demand on the next order, in one click.
- Bad: Fleet sees only the troubles it has a rule for. A new kind needs a new rule.
- Bad: before and after are not a trial. Other things change between two orders.
- Review with ADR 0055. A proposal that owners always set aside should lose its rule.
