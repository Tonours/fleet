---
date: 2026-12-01
date_source: first git publication
status: superseded by ADR-0019
superseded_by: ADR-0019
---

# A Claude thread records the owner's pick in its own session

> Superseded by [ADR 0019](0019-the-chief-and-coordinators-decide-for-the-owner.md). `answer-own` is removed and sleeping threads close their panes on every harness. The flow below is historical.

The owner follows threads from Claude Remote Control on a phone, but a thread's question only reached the board and the exchange: Remote Control pushes nothing for it, and the owner could not answer in the thread's own conversation. A Claude thread now presents its open question with AskUserQuestion, which Remote Control pushes, and records the owner's pick with `fleet answer-own <question-id>`, a session method that answers only an open question of the caller's own thread, from the session the thread runs in now. The answer is recorded as delivered, so fleet does not type it back. A Claude thread also keeps its pane when it falls asleep, so a wake continues the same Remote Control session instead of opening a new one.

## Considered Options

- Gate `answer-own` behind a permission prompt, as ADR 0014 does for the exchange: a thread runs with `bypassPermissions` and general Bash, so it could script past any prompt; the gate would prove nothing. A thread that wants to go on without the owner can already do so; answering its own question unlocks nothing in the daemon.
- Let the thread run `fleet answer-question`: that method is the owner's, and the exchange's lock (ADR 0014) would then have to tell a thread from the owner.
- Push herdr notifications to the phone: `herdr notification_show` is local to the machine.

## Consequences

- Breaker questions stay the owner's: `answer-own` refuses them, since the breaker guards rotation; it refuses questions handed to the coordinator too.
- A board answer given while the dialog is open waits until the pane is idle; the thread then finds its question answered and follows the typed answer.
- Codex and Pi threads get neither the dialog line nor a kept pane: they have no pushed dialog, and an ended pane saves memory.
- A kept pane costs one idle Claude process per sleeping Claude thread until it wakes or resolves.
- Superseded by ADR 0019: `answer-own` is removed, a thread asks with `fleet question`, and a sleeping Claude thread ends its pane like Codex and Pi.
