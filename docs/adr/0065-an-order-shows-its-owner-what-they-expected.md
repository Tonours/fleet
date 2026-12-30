---
status: accepted
date: 2026-12-30
tags: [factory, desktop, cli]
affected_components: [crates/fleet/src/daemon, crates/fleet/src/cli, app/desktop]
---

# An order shows its owner what they expected

An order says when it can be merged, and on what evidence. It did not say what its owner wanted: days after the request, the merge showed its first line. Whether the change does what was asked was for the reviewer to judge and for the owner to remember.

**Two sentences, both optional.** `expected` is one result that a person can see or a test can check. `mustNotChange` is one thing that stays as it is. Each is one line of at most 300 characters, as a line of guidance is. They are in the first fact of the order, so they outlive its thread, and no command changes them. Without them, everything is as before.

**The reviewer says where each stands.** The agent reads them with its task, and both reviews judge the change against them as a part of the request. The Logic review, the one that reads every version, also says of each whether the change shows it, contradicts it or does not let it tell, and where. The word of the agent never counts.

**A state holds for the version that was read.** It is computed at each reading, from the last complete Logic review, when the change is the one that review read, by the same digest as a clean review ([ADR 0055](0055-an-order-carries-one-change-to-its-merge-on-recorded-evidence.md)). Every other case is `unchecked`: a new version; a table left out; an unknown word; a `shown` without its `path:line`; a merge on a base that had moved, whose result nobody reviewed; an order given up, whose pull request Fleet no longer reads. A report without the table is a review all the same.

**They hold nothing back.** The owner decides on the merge with both sentences and their states in view. A contradiction that matters is a finding of the review, and that blocks already.

**A request keeps its sentences.** The same request with other ones is refused, and from a window even once it was delivered. Silence is no difference: an older window, Linear, Slack and the Chief send none, and get their order.

## Considered options

- **A third sentence that the agent does not see.** Rejected: a check that its author ignores fails late, on a change that nobody told them was wrong.
- **A piece of evidence, or a phase.** Rejected: an order would wait on a sentence that no check can settle.
- **Ask the Threat review too.** Rejected: it reads one version, and two answers would need a judge.
- **The sentences in the digest of the request.** Rejected: the same request would start twice once its name is free, and one given up would find its name taken.
- **What came of the change after its merge.** Rejected for the pilot: the owner keeps it outside Fleet.

## Consequences

- `shown` is the word of a model on a place that the owner can open. Fleet checked nothing itself.
- What a reviewer writes in the place is shown as it is, in its own language. One can also call `shown` what it only inferred: the place lets the owner judge.
- To merge the base into the branch keeps a state when that changes none of the files of the change, even if what it brings in changes how they behave. The checks run again then, no review does.
- Amended by [ADR 0072](0072-a-review-blocks-by-what-it-found.md): a contradiction blocks when its finding is graded `high`. Each reviewer is told to grade so what the request asks for and the change does not do, or says to leave and the change touches.
