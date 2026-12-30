---
status: accepted
date: 2026-12-30
tags: [factory, review, authority]
affected_components: [crates/fleet/src/daemon/orders, app/desktop]
---

# A review blocks by what it found, not by its verdict

A review of an order ended on a verdict, and `BLOCK` held the change whatever stood under it. Of the first 19 reviews that ended, 16 said `BLOCK`. Ten of these graded nothing `high`, and two of the ten rested on one `low` finding. Reviewers are told to end so for less than a defect: a question left open, or a part that they did not open. Since [ADR 0068](0068-an-objection-that-only-its-author-answered-waits-for-the-owner.md) a second round that blocks calls the owner, so the word alone cost them a decision.

**What is graded `high` holds the change back, whatever the verdict.** A finding or an open question counts at its grade, and a grade that Fleet does not know counts as `high`. This is the rule that Etabli gives its own rounds. A `BLOCK` that names nothing at all still counts for one: something is wrong, and nobody knows what. The next review is told the `high` ones alone.

**Each reviewer knows what its grades do.** Etabli's brief lets a request that is not met be `medium`. Fleet now tells the reviewer of each axis what `high` is for: a part of the request that is not done, something that worked and no longer does, data that is lost or exposed. No other grade is to be raised to block.

**What does not block reaches the owner.** It is a remark: it takes no round and wakes no agent. Beside each merge that it offers, the window counts the remarks of the last review of each axis, and shows each one with its review. The notice that the PR is ready counts them too, since it leads straight to GitHub. The journal of the order counts those of every review.

## Considered options

- **Keep the verdict for the first round.** Rejected: a round is what it costs, in time and in tokens, and more than half of the reviews would still have asked for one.
- **Let the agent alone decide what such a review is worth.** Rejected: its word lifts nothing a reviewer said. The owner reads the remarks as they were written.

## Consequences

- A real defect that a reviewer grades `medium` can now reach the merge with a remark instead of a round. Its agent can read it and is not asked to, so what becomes of it is up to the owner.
- The text was tried on small made-up changes, with two reviewers. A request half done came out `high` in 8 reviews of 8, and in 1 of 4 without the text. A lost exit code did in 8 of 8, against 3 of 4. A line changed against the request did in 6 of 8, against none of 4: the text lowers the risk and does not remove it. A key written to a log did each time, with the text and without it. So did a new action without the check for its owner that its neighbours have, in 8 of 8, though the text does not name that case. None of the 11 reviews of a sound change graded anything `high`.
- Etabli also blocks on a Threat finding that its attack test proved. Fleet does not see that proof. The tests that a review lists stay owed whatever their grade.
- At the update, an order whose last review blocked on its verdict alone goes on, and one that runs meanwhile is read as it is. A review keeps the number of the round it was asked in, so an order whose second round blocks still waits for its owner when the first no longer counts. An objection that an earlier Fleet recorded as `high` because it stood stays `high`, whatever its first grade: its owner decides, as they were told.
- An earlier Fleet put back on the same database counts the verdicts again ([Orders across versions](../operations.md#database-upgrades-and-rollback)).
