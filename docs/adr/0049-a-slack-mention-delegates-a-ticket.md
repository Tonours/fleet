---
status: accepted
date: 2026-12-19
tags: [slack, linear, authority]
affected_components: [crates/fleet/src/daemon/slack/intent.rs, crates/fleet/src/daemon/slack/router.rs, crates/fleet/src/daemon/daemon.rs]
---

# A Slack mention delegates a ticket

The owner asked fleet in Slack threads to create a Linear ticket (`@fleet crée un ticket`), and the tool-less chief could only answer. An owner mention in a thread that asks for a ticket now starts a discussion, as an investigation does, whose task runs `linear-ticket-create`: it searches Linear first and reuses an open ticket that covers the request, else creates one ticket in a Backlog state, and implements nothing.

The owner's mention is the authority for that one Linear write. The thread's messages from colleagues reach the task between `<untrusted>` markers, the same accepted risk as a review or an investigation ([ADR 0019](0019-the-chief-and-coordinators-decide-for-the-owner.md)); the task asks for one Backlog ticket, which the intake does not take, written in the discussion's own words. That bound is in the prompt, not in the tools: the discussion has an investigation's tools, so a steered run carries the same residual risk as an investigation, and the owner reads its `Started` reply and its report.

Where the skill cannot be invoked by the model, the task names its `SKILL.md` and tells the discussion to read and follow it: the owner asked for it explicitly, which is the condition the skill's guard protects. When the Claude home has no `skills/linear-ticket-create/SKILL.md`, the request is refused (`Not started: …`) rather than left to a discussion that would improvise a ticket.

A mention that also asks for a fix is no ticket request: delegating a fix needs a reservation of the ticket shared with the intake and a lifecycle of its own, a separate decision.

## Considered options

- Let the chief create tickets: it would need Linear tools on every mention, including colleagues' text in channels it reads.
- Ask the owner to confirm before the write: a second round trip for a request the owner already typed.
- Create the ticket in `Todo`: the intake would pick it up and start work nobody asked for.
