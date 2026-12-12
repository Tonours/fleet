---
date: 2026-11-18
status: accepted
---

# 29. A queued start keeps its starter

Status: accepted, 2026-11-18.

The owner hands the chief several tickets at once and asks for them one at a time, or at most three in parallel, overnight. Today that chaining lives in chief prompts and cron ticks, and a coordinator at 8 open workers loses the start (`already has 8 open threads`, 7 refusals in the daemon log from 2026-10-23 to 2026-11-18). A start that the daemon runs later has no caller: the rights of a direct start come from the caller of `fleet thread start`.

## Decisions

- **A queued task is a thread start.** `fleet thread start ... --queue <name>` records the start; the daemon starts it when its queue has a free slot. Queueing is explicit: a start refused for capacity is never queued by itself, since a starter that expects a running thread must not get a waiting one.
- **The starter recorded at queue time is replayed.** The item stores the creator and the coordinator `thread start` would have recorded, and the thread it becomes has them, so `controls_thread` and every right on the thread stay as for a direct start, after the queuing session has ended too. The retention sweep keeps the sessions that `queued` items name.
- **No new right and no new role.** Whoever may start a thread may queue one, with the direct start's refusals at queue time, except a coordinator's 8 open workers, which hold the item instead. `fleet queue max` takes the same callers. `fleet queue remove` follows the shape of `controls_thread`.
- **The starter is revalidated before each start.** What can be revoked after admission is asked again in the step that ends with the thread insert: a worker's item is cancelled when its coordinator is resolved, failed, starting, gone or no longer a coordinator, and a specialist's item when its agent left the fleet's specialists. What admission proved about the queuing session (an open pane, an owner-triggered chief one-shot) is not asked again: a queue exists to outlive that session.
- **A slot is held while the thread is `starting`, `working` or `blocked`.** `sleeping`, `resolved` and `failed` free it. The cap is per queue, 1 by default, 1 to 8.
- **At most once.** The item turns `started` in the transaction that writes its thread. Before that it stays `queued`; after it, its thread recovers like a direct start's and is never launched again.

## Considered Options

- **A queue owner role** with its own rights over the threads a queue starts. Rejected: one more ownership refusal on a list the owner already finds painful, and `controls_thread` would need a new case.
- **Replay as the owner.** Rejected: a specialist's or a coordinator's thread would lose its creator and parent, and become one nobody but the owner and the chief can act on.
- **Free a slot on green checks only.** Rejected: a thread with no PR, or a repo with no checks, would hold its queue forever.
- **Queue automatically on a capacity refusal.** Rejected, see above.

## Consequences

- A queue stalls while its threads stay `working`, `blocked`, or `starting` on an unanswered dialog; `fleet queue` names them.
- With a cap of 1, a thread woken from sleep can work beside the next item started while it slept: the cap paces starts, it never stops a wake.
- Any starter may set any queue's cap. The cap paces work; it is not a permission.
- At most 100 starts wait at once, all queues together; one more is refused until a place is freed. The bound keeps the listing whole and a starter from filling the queues.
- A failed or cancelled item raises no notification: it shows in `fleet queue`, in `fleet context` for the owner and the chief, and in the log.
- Schema 61 adds `queued_starts` and `queue_caps`; activation follows the paired upgrade procedure of [Operations](../operations.md#database-upgrades-and-rollback).
