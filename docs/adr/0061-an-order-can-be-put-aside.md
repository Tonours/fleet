---
status: accepted
date: 2026-12-29
tags: [factory, desktop]
affected_components: [crates/fleet/src/daemon, app/desktop]
---

# An order can be put aside

The owner could let an order go on or give it up. When something else came first, an order went on waking its agent and asking reviewers. The only other way was to pause all of Fleet.

**Two facts of the owner.** `suspend`, with a reason, and `resume` are recorded like the other steps of an order ([ADR 0055](0055-an-order-carries-one-change-to-its-merge-on-recorded-evidence.md)). The last of the two says whether the order is aside. Its phase stays what the evidence says: aside is not a phase, and nothing has to be put back.

**Fleet starts nothing more for it.** No wake of its agent, no review, no update of the branch, no PR taken out of draft and no notice. A wake about the checks of its PR is dropped: they are read again once it is taken up. What else would give its agent a new turn is kept and given then: what the order lacks, an answer to its question, the end of a job, a session that was lost, replaced or handed over, or a turn that failed. One place holds it: the way of a thread to its panes, which gives an order put aside neither a session nor a turn, as during a pause of Fleet. Only what somebody says to the agent goes through.

**What runs goes to its end.** The agent finishes its turn, and answers whoever writes to it meanwhile, a review keeps its result, and what the agent hands over counts. The PR is still read, so a merge on GitHub delivers the order.

**It waits for nobody.** An order that was held for its owner no longer calls them while it is aside. `next` says `nobody`, with the reason. Taking it up is no new try: an agent that was woken in vain is still held, and `retry` lets it go on.

## Considered options

- **Stop the agent at once.** Rejected: a turn cut in the middle leaves a half-written change, and stopping the thread already does it for who wants that.
- **A phase `suspended`.** Rejected: the order would lose where it is, and each rule about a phase would need one more case.
- **Suspend with an hour to resume.** Left out: nobody asked for it, and a follow-up already reminds the owner.

## Consequences

- An order put aside too long meets a base that moved. Fleet updates the branch, or wakes the agent, once it is taken up.
- The time aside is left out of the time of each step, which says what the work took.
- An older daemon offers neither act, and an older window shows the reason in English under the order.
