---
status: accepted
date: 2026-12-28
tags: [factory, storage, authority, etabli]
affected_components: [crates/fleet/src/storage/db, crates/fleet/src/daemon/prs.rs, crates/fleet/src/daemon/threads.rs, crates/fleet/src/daemon/threads/relay.rs, crates/fleet/src/daemon/proofs/observation.rs]
---

# An order carries one change to its merge on recorded evidence

Fleet can start an agent, relay a plan, watch a PR and wake a thread, but nothing in it says how far a request has come or what is still missing before it may ship. A thread describes an agent's work, and most of its rows go with the 30-day prune. Fleet now has an **order**: one request, one change, at most one PR. It moves through admitted, planning, building, checking, reviewing and ready, and ends delivered or abandoned. Any phase can be held, with a reason.

**The daemon alone moves an order.** An agent may say it is done; the daemon then reads git and GitHub again and decides. No model coordinates the line, in keeping with [ADR 0001](0001-daemon-owns-state-sessions-are-disposable.md).

**Etabli says what must be proven, Fleet checks that it is.** Etabli ships a versioned recipe that lists the evidence each tier asks for. Fleet reads the installed copy, never the one in the branch under review, and pins its version and digest to the order. A path can raise the tier, never lower it. The first line takes only the `standard` tier; a change that needs more leaves the line for the usual Etabli route.

**Evidence is bound to what it proves.** Each piece names its commit, base, attempt, producer and recipe. A push or a new base voids the checks. A review survives only on an identical patch, with the exception below. A skipped, neutral or missing check is not a pass, and the branch must contain the current base when the order becomes ready.

**Fleet asks for the reviews itself.** It runs Etabli's reviewer on a clean checkout of the pushed commit and reads the report, so no agent hands in a verdict on its own work. The reviewer's family wrote none of the change; a change every family wrote part of is held, where Etabli would fall back to the same family. Etabli's two rounds are the limit for what a review found. A change that moves after a clean Logic review is read anew, up to five reviews in all. A clean Threat review is not run again when the change moves, because Logic reads every later version. After the second round the agent's written account of each finding stands in for a review, and is shown as declared, not as proven. So is its reason for asking no Threat review: Fleet does not judge it, and the owner reads it before the merge.

**A `READY` plan starts the build with nobody's go.** This is the owner's choice for the pilot. The daemon refuses a missing, repeated or other status and records the digest it hands over. An order uses neither the plan adversary nor `go: auto` of [ADR 0027](0027-the-daemon-relays-a-ready-plan-to-an-implement-profile.md): Etabli keeps that adversary for high-risk work, and `go: auto` builds a plan contested twice.

**An order has one way out.** On its branch, from before the PR exists, Fleet refuses `fleet merge` to the owner and to `generalist` and does not tell the agent to leave draft. Its "ready" event follows the order, not the PR: when the order is ready, Fleet takes the PR out of draft and tells the owner. The owner merges on GitHub. A merge that happens before the evidence is complete closes the order as merged outside the line, with what was missing. `generalist` keeps merging other PRs ([ADR 0024](0024-specialists-own-domains-and-dispatch-threads.md)).

**Two tables hold it.** `factory_orders` has the current state; `factory_facts` is append-only and has every transition, piece of evidence and outcome. One transaction checks the order's sequence number, adds the fact and moves the order. The prune touches neither table, so the plan digest, effective model, verdict and token counts are copied from the relay and the thread before those go. A third table needs a decision that reads it.

An external action is recorded before it runs and looked up on GitHub after a crash, never repeated blind. Updating the branch and leaving draft need no such record: GitHub is read just before, the update names the commit it expects, and doing either twice changes nothing ([ADR 0005](0005-effects-run-at-most-once.md)).

## What it does not protect against

Agents run under the owner's account and can reach the database, the recipe and the GitHub credentials. The evidence guards against mistakes, not against a hostile agent. So an order is written by the owner, on the owner's own repository, and merged by a human. Its agent receives check results as fixed statuses, never the text of an outside review or comment. Text from anyone else, or an automatic merge, needs a separate GitHub identity first.

## Considered options

- **Extend managed missions.** A mission also takes a request to a PR and outlives its threads. But it is keyed by a Linear issue, needs an approved plan revision and may hold several threads and PRs, and no window starts one any more. An order must start with no ticket and hold one change. A Linear issue belongs to a mission or to an order, never both. If orders take over the Linear intake, missions should be removed.
- **Add phases to the relay.** Its row is deleted with its thread, and a request must outlive the agent that worked on it.
- **Run the line on Pi Durable, Pi Roam, Temporal or DBOS.** Each would be a second owner of state beside the daemon. ADR 0001 already left Pi Durable for that reason.
- **Let a model coordinate the steps.** Its word would become the evidence.
- **Copy Etabli's tiers into Rust.** Two versions of one rule drift apart.
- **Ask the owner to approve each plan.** Cheaper when a plan is wrong, but the owner preferred not to wait on it.

## Consequences

- Good: a restart, a prune or a lost session no longer loses the state of a request, and "what is missing?" has one answer.
- Bad: nobody but its author judges a `standard` plan. A wrong direction costs a whole build. The pilot counts failures caused by the plan apart; two in ten orders reopen this choice.
- Amended by [ADR 0066](0066-two-failed-plans-reopen-the-choice-to-build-without-approval.md): every order that got a plan counts, and the second plan failure reopens this choice.
- Bad: a moving `main` makes an order run its CI again.
- Orders are off until a project turns them on. The pilot is three orders on alambic, then ten on fleet.
- Review on 2027-03-31, or after those thirteen orders if sooner. If orders are unused by then, remove them.
- Amended by [ADR 0065](0065-an-order-shows-its-owner-what-they-expected.md): an order can keep two sentences of its owner, which the Logic review answers and which hold nothing back.
- Amended by [ADR 0067](0067-without-a-required-check-every-check-that-reported-counts.md): when the base requires no check, every one that reported counts, and the order says that this proves less.
- Amended by [ADR 0068](0068-an-objection-that-only-its-author-answered-waits-for-the-owner.md): after the second round, the agent's account of each finding no longer stands in for a review. The owner decides. A Threat review that blocked twice is asked of each later version.
- Amended by [ADR 0070](0070-an-order-may-change-claude-for-a-threat-review.md): a path that the recipe opens stays on the line, for a Threat review of each version.
