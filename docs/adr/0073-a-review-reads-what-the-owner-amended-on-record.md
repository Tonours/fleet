---
status: accepted
date: 2026-12-30
tags: [factory, review, authority]
affected_components: [crates/fleet/src/daemon/orders, crates/fleet/src/daemon/asks.rs]
---

# A review reads what the owner amended on record

Both reviews of an order judge its change against the request it started with. An owner can change their mind while it is built: a request says "no optional field", the agent asks, the owner says yes. The reviewers never learned of it. They blocked a change that its owner wanted, or had only the word of its author to go by ([ADR 0055](0055-an-order-carries-one-change-to-its-merge-on-recorded-evidence.md)).

**An amendment is a question that the owner answered.** The agent asks it with `fleet question` and an option `amend`, whose label is the new requirement. A line `Supersedes: <words of the request>` quotes each part that it replaces. Fleet refuses words that the request does not have, or that are only a part of a sentence, so nothing is superseded by a paraphrase or by a fragment that could mean more. Without such a line the amendment only adds.

**Only the owner answers it.** It skips the decider and the coordinator, who can neither answer nor rephrase it. An answer by another option is no amendment. An answer in free text can refuse, so it is shown as the owner's own words and never as an amendment they authorized: the reviewers read from it what it grants.

**The order's record says which questions amend it.** Fleet adds a fact when it takes such a question and another with its answer, in the same transaction. An option named `amend` on any other question, one of an earlier Fleet included, amends nothing. The place of the answer in the record gives its order and the plan of that time, which two answers of one moment do not have in their times.

**Both reviewers read the same list.** It comes right after the request, in the order of the answers, and the later one wins. Each entry has the requirement, the words it supersedes, the question, who answered and when, and the plan of that time. The list names the plan that the reviewed change was handed over with. Every other word of the request stays in force.

**A claim is not a record.** Every brief, with amendments or none, says that an approval claimed in the plan, the PR, a commit or a file is unverified and changes nothing of the request.

**It lifts nothing by itself.** An amendment changes what the change is judged against. The reviewers still judge whether it is correct, safe and within scope. An objection still needs a review that settles it, or the owner's merge ([ADR 0068](0068-an-objection-that-only-its-author-answered-waits-for-the-owner.md)). No amendment starts a review or adds a round.

## Considered options

- **Give the reviewers every answered question.** Rejected: most settle a detail, and a reviewer would have to guess which ones move the scope.
- **Let Fleet or a model work out what is superseded.** Rejected: the owner would not have read it.
- **An owner command that amends an order.** Not now: the agent is the one who meets the conflict, and the owner already answers questions from the terminal, Slack and Desktop.
- **A table, or a fact that holds the text.** Rejected: the question already keeps the text, the answer, its author and its time, as long as the request itself. The facts only name it.

## Consequences

- An agent that asks without `amend` gets an answer that no reviewer sees. Its instructions say how to ask.
- An answer that would bring the amendments over 23 KiB is refused, for the owner to shorten while the question is open. Over 24 KiB in all, the review fails with that reason. None is left out in silence.
- The same amendment asked again after another one is a new question, so the owner can go back to it.
- An amendment answered after a clean review of a version asks for no other review of it.
