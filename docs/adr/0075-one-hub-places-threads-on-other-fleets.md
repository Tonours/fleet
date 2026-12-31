---
status: accepted
date: 2026-12-31
tags: [balancer, threads, machines]
affected_components: [crates/fleet/src/daemon/dispatch.rs, crates/fleet/src/daemon/machine.rs, crates/fleet/src/daemon/placement.rs]
---

# One hub places threads on other Fleets

The owner has several machines, and one of them does all the work. Two earlier tools ran builds elsewhere. Both failed for the same reason: the owner had to ask for them, then remember which machine held which work.

**Each machine keeps an ordinary Fleet, and one of them, the hub, places the starts.** The owner starts a thread as before. The hub reads what each machine has left and sends the start to the one fit for it, or keeps it. The owner never names a machine, and no text shows one.

**A thread never moves.** Its session, worktree and records belong to the Fleet that started it. The hub keeps one row for it, with its last known state.

**A start runs once.** The hub writes a dispatch before it sends anything. The other Fleet writes a receipt in the transaction that records the thread. When the reply is lost, the hub asks what became of the dispatch. One without a receipt is refused for good in the same transaction, even if it still comes later. Only a refusal lets the start run on the hub instead.

**It is off by default**, and a daemon without `[balancer]` starts threads as it did.

## Considered options

- **One Fleet that drives sessions on every machine.** Rejected: panes, worktrees, transcripts and hooks are all read locally. Each would need a remote form.
- **Send the builds alone.** Rejected: an agent runs its checks in its worktree, so the files would have to follow at every command.
- **Retry on another machine when no reply comes.** Rejected: a lost reply is not a lost start, and this gives two threads on one task.
- **A time past which the other machine refuses the start.** Rejected: its clock can step back, and the owner would wait for that time.
- **A queue shared by the machines.** Rejected: no start has to wait for a machine. When none has room, the hub starts it, as before.

## Consequences

- A discussion stays on the hub, and a thread placed elsewhere starts no thread. The hub follows one thread for each dispatch: the threads of a placed one would work, ask and keep their files out of its sight.
- Only a plain start by the owner can leave. A named branch or a PR is protected by the hub's own checkout, a ticket or a relay by its records.
- Until the hub relays the other commands, a thread on another machine is steered and resolved there. Fleet says so instead of calling it unknown.
- The hub follows a thread at the address and in the database where it was sent, whatever `[balancer]` says later. An answer from another database settles nothing.
- A database copied to another machine keeps its identity. If the SSH alias then moves to the copy while a start is unconfirmed, the copy can wrongly say that it never ran. Do not copy a Fleet database between machines.
- A machine cut off for good leaves its starts unconfirmed and its slugs held, since nothing can prove what it did.
- The hub reaches the others with the owner's own SSH access. That is right for one owner on their own machines, and for nothing wider.
