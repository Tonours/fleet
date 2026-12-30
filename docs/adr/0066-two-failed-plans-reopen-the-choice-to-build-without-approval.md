---
status: accepted
date: 2026-12-30
tags: [factory, pilot, etabli]
affected_components: [docs/factory.md]
---

# Two failed plans reopen the choice to build without approval

[ADR 0055](0055-an-order-carries-one-change-to-its-merge-on-recorded-evidence.md) starts the build on a `READY` plan with nobody's go. It reopens this choice when the plan is what failed in "two in ten orders". The pilot has thirteen, and the record says neither what such a failure is nor what to do when nobody knows the cause.

**Every order that got a plan counts, from the first one.** The abandoned ones count too: a wrong plan can end there. An order got a plan when `fleet order show <id>` lists a `plan` step, which Fleet writes once the plan is `READY`. An order that never had one does not count: nothing was built, so it says nothing of building without approval.

**An order failed when it was abandoned, started again, corrected or reverted,** before its merge or after it. Each failed order gets one main cause. It is a plan failure when that cause is `plan`:

| Cause | When |
| --- | --- |
| `plan` | The plan did not answer the request, whether or not a change followed it |
| `execution` | The plan was right, and the change did something else |
| `base` | Another change, merged meanwhile, broke it |
| `CI` | A check was wrong, unstable or missing |
| `review` | A reviewer's demand caused the rework |
| `changed request` | The change did what the request said, and the owner then wanted something else |

The cause is what went wrong, not who saw it: when a review shows that the plan missed the request, the cause is the plan. Between `plan` and `changed request`, the owner reads the request again. If its words already excluded this result, the cause is the plan.

**The second plan failure reopens the choice.** It does so when it comes, without waiting for the rest of the pilot.

**A cause that nobody can tell is listed as unknown.** When the known plan failures are fewer than two, and the unknown causes could bring them to two, the rule is undecided. The owner then says so, and does not call the pilot good.

**This is a count, not a rate.** The figures below take the thirteen orders as counted. Each one that never got a plan makes the pilot say less. Thirteen orders show that a frequent trouble exists: one that hits an order in five appears at least once in about 95% of such pilots. They do not say how frequent it is: one failure in thirteen fits any true rate from 0.2% to 36% (95% interval, for independent orders). So the threshold is low. A false alarm costs one discussion, and a miss lets whole builds go in the wrong direction.

## Considered options

- **Two in the first ten orders.** Rejected: if one plan in five fails, this rule stays silent 38 times in 100, against 23 over the thirteen.
- **Judge once the pilot ends.** Rejected: builds would go on after the answer is known.
- **Let Fleet record the causes.** Left out: the cause is the owner's judgement, and thirteen orders fit in a note.

## Consequences

- The owner keeps this count by hand. Fleet keeps the reason of an abandoned order, but no cause, and it does not know that a later PR corrects or reverts an order.
- Fleet can delete a request once its thread has been resolved for 30 days ([what is kept](../operations.md#what-is-kept-of-an-order)). The owner chooses the cause before that, or keeps a copy.
- Silence proves little: no failure in thirteen orders still fits one plan in four that fails.
- The date and the end of the pilot stay those of ADR 0055.
