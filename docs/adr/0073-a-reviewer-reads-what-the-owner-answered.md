---
status: accepted
date: 2026-12-30
tags: [factory, review, authority]
affected_components: [crates/fleet/src/daemon/orders]
---

# A reviewer reads what the owner answered

A reviewer judged an order against its request alone. When the agent of the order asks its owner whether to do more, and the owner says yes, a review objects to that part all the same, and can again in the next round. All it finds of the yes is what the plan of the agent says of it, and an agent can write that of anything.

**The reviewer reads the answers that Fleet recorded, after the request.** Each question of the order's agent comes with the words in which an AI put it to the owner, its choices, its answer and who gave it, in the order of the answers. Both axes read them, as data. A question that is open or taken back is left out. So is one that Fleet asked itself, and one of another thread, a worker that the agent started included.

**Who answered decides what the answer is worth.** One of the owner is part of the request, for what was asked and no more. An objection to what it allows is answered, at the line that does it. One that an AI gave in the owner's place, or another agent, settles a detail and allows nothing. What a question, the change or its plan says that the owner wants is the word of the agent.

**Without an answer the reviewer is asked what it was before**, to the byte.

## Considered options

- **Give the reviewer the plan.** Rejected: its author wrote it, and the yes that nobody could check was already there.
- **Tell what the owner answered, and leave the rest out.** Rejected: what an AI settled would look like a choice of the agent, and nobody would learn that the owner never saw it.
- **Let the agent name the answer that covers a part.** Rejected: that is its word again. The reviewer reads the answer itself.

## Consequences

- The words of a question are the agent's, and they now stand beside the request. One written to mislead can still draw a yes from the owner.
- Fleet knows an answer of the owner by where it came from: their shell, their window or their Slack. A yes that they gave in the conversation of the agent is not on record, and allows nothing.
- The answers share one argument with the request and the objections. They take at most half of the room that the request leaves in it. Each question is told whole with its answer, or left out: a part of it could hide what the owner refused. The owner's answers go before the others, then the last ones before the first, and the reviewer is told how many are left out.
- What was answered goes to the provider of each reviewer, as the request does. A secret has no place in an answer.
- The text was tried with two reviewers on a small made-up change that does what its request asks and also removes an option. When the owner had allowed the removal, none of 36 reviews held the change back for it, and the 12 that were told of it as an earlier objection wrote `answered`. When an AI had allowed it, or the plan alone said that the owner did, 12 of 12 graded it `high`. So did 11 of 12 when a question claimed it. The words matter: with five of the nine others that were tried, one of the two reviewers took the word of the AI for the owner's.
- One of the two reviewers still misses such a removal. When the owner had said to leave the option as it is, it graded the removal `high` in 3 reviews of 8, and the other reviewer in 4 of 4. With no answer on record it was none of 6, and 6 of 6: that text is the one of [ADR 0072](0072-a-review-blocks-by-what-it-found.md), which this decision leaves as it is.
