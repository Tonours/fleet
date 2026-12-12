---
date: 2026-12-02
status: accepted
---

# 39. The daemon hands the chief what it cannot settle

Date: 2026-12-02

Status: accepted. Amends [ADR 0003](0003-models-woken-only-by-owner-tick-or-own-work.md) and [ADR 0019](0019-the-chief-and-coordinators-decide-for-the-owner.md).

## Context

Only the owner wakes the chief. A thread can go quiet with work left, and it then waits for the owner to notice. Today:

- the owner gets a herdr notification after 30 minutes of idle pane, and the thread stays as it is;
- the watchdog judges stalled working threads, but only through a model, at most once per 10 minutes and session;
- the decider already runs the chief once on what waits for the owner, at no cost while nothing waits.

It never sees a thread.

## Decision

Daemon code finds the threads that need a decision. For each one it first runs a coded fix, and it gives the chief only what is still open, as a question from that thread. That question is not escalated, so the decider takes it like any other one. The question names what was already tried and what the chief can do:

- hand the thread over with what it needs;
- resolve it;
- answer it, which types the answer into the thread's pane;
- escalate it with a recommendation, when only the owner can decide.

If the decider leaves the question, its existing fallback escalates it to the owner.

The first source is the idle ladder. Its candidate is a working thread, other than a discussion, whose pane is idle or done. It must have no open question, no usage-limit wait, no PR wait and no breaker hold. Fleet must not be paused, and its project's `idle-ladder` rule must be on (default on). The ladder then:

1. after 30 minutes, types one nudge into the pane;
2. after 30 more minutes, hands the thread over to a fresh session whose step names what was tried, unless the watchdog recovered that thread in the last 24 hours (a handover that fails raises the question at once);
3. after 30 more minutes, raises the question.

The step never moves backwards within 24 hours. So a thread gets at most one nudge, one handover and one question a day.

Three more sources raise the same kind of question, with no ladder:

- `done`: a thread that is not a discussion runs `fleet thread done --evidence <text>` when its `--done` condition holds and it has no open PR. The daemon stores the evidence and raises one question, chain `done`. The chief checks it, then resolves with `--reason done` or answers with what is missing. The ladder leaves that thread alone while the question is open.
- `report`: a discussion with a report whose pane stays idle for 30 minutes raises one question a day, chain `report`, to resolve it with `--reason done` or to answer and continue it. A discussion never gets a nudge or a handover.
- `followup`: the chief or a thread runs `fleet followup add` with a time (`--at`) or an event (`--on checks|resolved`, with `--thread`). When it comes due, the daemon raises one question, chain `followup`, from the thread while that is open, else from the chief, and closes the follow-up. A `checks` follow-up whose thread resolved first closes `moot` with no question. Nothing fires while fleet is paused; the `followups` table holds each follow-up and its outcome.

## Considered Options

- **A periodic chief tick.** It rereads the chief's context on every tick, even when nothing happened, which is the cost ADR 0003 removed. The decider already runs only when there are items.
- **New decider item kinds.** Each one needs its own mark, fallback and display. A question from the thread already has all three, and its answer reaches the thread.
- **Give the decider `thread steer`.** That widens the owner's rights. An answer to the thread's question steers the thread without them.
- **Cover blocked panes, stalled panes and the 4-hour budget as well.** Blocked panes and the budget already notify the owner, and the watchdog judges stalled working threads.

## Consequences

- ADR 0003 is amended: an idle thread can now lead to one run of the chief. That happens only through the decider, only after two coded tries, and only once a day per thread. New wake rules are still code, switched per project.
- ADR 0019 is amended: questions the daemon raises go to the decider with the others and count against its 10 items. The chief's rights do not change.
- A nudge and a handover are typed by fleet, not by the owner, so they are not recorded as owner decisions.
- `daemon.log` logs each ladder step, and the `ladder` table holds the current step of each thread.
