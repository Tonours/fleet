---
date: 2026-12-10
status: accepted
---

# 44. A held queue keeps a sleeping thread's slot

Status: accepted, 2026-12-10. Amends [0029](0029-a-queued-start-keeps-its-starter.md).

A queue can stand for a pool of machines, one per thread: the thread's machine stays leased until the thread ends, and its environment keeps running while the thread sleeps. With 0029's rule a sleeping thread frees its slot, so the queue starts the next item while the pool has no free machine.

## Decisions

- **A queue may hold its slots until the thread ends.** `fleet queue hold <name> on` makes a `sleeping` thread hold its slot too; only `resolved` and `failed` free it. `off` returns the queue to 0029's rule. The setting is per queue, off by default, and takes the callers of `fleet queue max`.
- **One state set.** The listing and the busy count read the same SQL condition, so `fleet queue` names exactly the threads that hold the slots.

## Considered Options

- **A global rule: sleeping always holds.** Rejected: 0029 frees the slot of a sleeping thread on purpose, so a queue of overnight tickets keeps moving while a thread waits on CI.
- **A cap on sleeping threads only.** Rejected: one more number that paces nothing the pool needs.

## Consequences

- A held queue stalls while its threads sleep; `fleet queue` names them, and `fleet thread resolve` frees the slot.
- Turning the hold on counts the threads already asleep: the queue can hold more slots than its cap, and starts nothing until enough of them end. Nothing is stopped.
- Like the cap, the hold is per queue name, outlives the queue's items, and any starter may set it on any queue: a hold can stall a queue its setter never used, as a cap of 1 can slow it.
- Schema 82 adds `queue_caps.hold`; activation follows the paired upgrade procedure of [Operations](../operations.md#database-upgrades-and-rollback).
