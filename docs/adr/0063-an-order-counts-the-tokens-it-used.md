---
status: accepted
date: 2026-12-29
tags: [factory, cost, desktop]
affected_components: [crates/fleet/src/daemon, app/desktop]
---

# An order counts the tokens it used

An order said how long each step took and how many versions and reviews it needed, but not what it used. The owner asked for the cost of each order. `fleet thread cost` has the tokens of a thread, without its reviewers and without the steps.

**Fresh tokens.** The count leaves out what came from a cache, as the spend of the day does. With it, a long conversation would weigh by its length and not by its work.

**By step, like the time.** A call of the agent counts in the phase that the order was in at that moment. A review counts in the review, whatever its end: a reviewer that failed used tokens too.

**On record once the order closes.** The harnesses delete their transcripts after some weeks. The daemon counts a closed order once and keeps the result as a fact, `cost`. It moves nothing, and the journal leaves it out. Orders that closed before are counted one by one, with what is left of them.

**Every five minutes while it is open.** Reading the transcripts of an order takes up to a second, and its page is read at each change. The daemon keeps the last count in memory.

**A least says so.** When a transcript is gone, or a report names no usage, `whole` is false and the window says **au moins**.

## Considered options

- **An amount of money.** Rejected: the owner pays subscriptions, and a table of prices would be wrong within weeks.
- **A budget that stops an order.** Rejected: no limit of tokens blocks a work. The count informs the owner and the study of the last orders.
- **Count when the page asks.** Rejected: a page would wait on transcripts, and a closed order would lose its count.

## Consequences

- What another agent does for the order outside its thread is not counted.
- The tokens of the study of the orders belong to none of them, and are not shown here.
