---
status: accepted
date: 2026-12-30
tags: [factory, review, authority]
affected_components: [crates/fleet/src/daemon, app/desktop]
---

# An objection that only its author answered waits for the owner

After the second round of a review, what the agent wrote of each finding stood in for a review ([ADR 0055](0055-an-order-carries-one-change-to-its-merge-on-recorded-evidence.md)). The order was then ready on the word of the author of the change, and its owner read that nothing was missing.

**Two things lift an objection.** A clean review that was told of it, or the owner's merge. Silence does not, and neither does the word of the agent. When the last round blocks and the agent has answered it in words, the order is held for its owner. It stays in `reviewing`, and Fleet leaves its PR as it is, a draft or not.

**The owner comes last.** The hold waits until the agent has given everything else. It does not wait for the archive of the plan, which the agent writes last, nor for the base: it would never come.

**One more check, when the owner asks.** `fleet order retry` starts it, and the record keeps which review and which version it was for. A retry of a failed reviewer starts none. When the check blocks too, the agent answers, then the owner is asked again. Etabli's two rounds stay the limit of what starts by itself.

**A review after a blocking one settles each objection.** It is told them as quoted data, with the first commit that was blocked and the files that changed since, and never what the agent answered. Its report says of each one whether it is answered, and the line of code that shows it. One blocks again in its first words when the report leaves it out, answers it from a line that is not there or of a changed file that was not read, or was asked of a part of it only. A file name that also fits a file that was not read shows nothing. This holds for the second round too: it used to be told nothing, so a `GO` that never looked at a finding closed it.

**A contested Threat review is asked of each later version.** A clean one counts for what changes later, because Logic reads it. Once two rounds in a row blocked, that is not enough.

## Considered options

- **A command that accepts an objection.** Rejected: the merge on GitHub is the one decision, and the record already keeps what was missing then.
- **A third review that starts by itself.** Rejected: Etabli settled two rounds, and each review costs. The owner can reopen this.
- **A new state of evidence.** Rejected: an older window refuses a page with a state it does not know. The piece is `missing`, and comes from the owner.

## Consequences

- The owner is asked more often: once for each version handed over after the last round.
- A reviewer that does not write its table blocks a sound change, and the owner decides. Two reviewers were tried on a small repository, on changes that answer an objection and on changes that do not: the 34 reviews that ended all had the table, and judged the 51 objections right.
- What a reviewer wrote reaches the next one. It could already, through the code that it quotes.
- At the update, an order that was ready on its agent's word is held, and its PR stays out of draft. A second round that ended clean before stays clean, and one that runs meanwhile is judged as it was asked.
- An earlier Fleet put back on the same database applies its own rule: a contested order can be ready again, and its PR leave draft ([Orders across versions](../operations.md#database-upgrades-and-rollback)).
- Amended by [ADR 0072](0072-a-review-blocks-by-what-it-found.md): a review blocks on what it grades `high`, and no longer because its verdict says `BLOCK`.
- Amended by [ADR 0073](0073-a-reviewer-reads-what-the-owner-answered.md): an objection to what the owner allowed, by answering a question of the agent, is answered at the line that does it.
