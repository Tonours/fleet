---
status: accepted
date: 2026-12-31
tags: [balancer, threads, machines]
affected_components: [crates/fleet/src/daemon/dispatch.rs, crates/fleet/src/daemon/machine.rs, crates/fleet/src/daemon/placement.rs, crates/fleet/src/daemon/relay.rs]
---

# One hub places threads on other Fleets

The owner has several machines, and one of them does all the work. Two earlier tools ran builds elsewhere. Both failed for the same reason: the owner had to ask for them, then remember which machine held which work.

**Each machine keeps an ordinary Fleet, and one of them, the hub, places the starts.** The owner starts a thread as before. The hub reads what each machine has left and sends the start to the one fit for it, or keeps it. The owner never names a machine, and no text shows one.

**A thread never moves.** Its session, worktree and records belong to the Fleet that started it. The hub keeps one row for it, with its last known state.

**A start runs once.** The hub writes a dispatch before it sends anything. The other Fleet writes a receipt in the transaction that records the thread. When the reply is lost, the hub asks what became of the dispatch. One without a receipt is refused for good in the same transaction, even if it still comes later. Only a refusal, or a start that never left the hub, lets it run on the hub instead. The hub knows that nothing left because it sends its request only once the other end says that it has reached its daemon.

**It is off by default**, and a daemon without `[balancer]` starts threads as it did.

**The hub keeps an SSH connection per alias in its placement hours.** It starts the login in the background when the daemon starts or the hours open. A placement read still has two seconds, including any wait for a login or a free channel. The first channel on a warm link has a short wait for `ready`. If it fails before `ready`, the hub can retry once on a replacement connection while calls on the previous connection finish. The replacement login has its own five seconds within the caller's remaining deadline. A new connection's channel waits for `ready` within the remaining caller deadline. At most eight calls per alias can run at once across these connections, each with its own `fleet machine serve` channel and `ready`. Starts can occupy six of the eight slots. The hub holds each slot until the call ends. Local session saturation does not mark a machine as silent.

When the hours close, the hub lets open calls finish and closes the shared connection. An existing dispatch can still reach its machine with a one-shot connection. The hub gives each master a private socket directory and its own process group. A guard sees the hub's pipe close on shutdown or crash, ends that group and removes the directory.

## Considered options

- **One Fleet that drives sessions on every machine.** Rejected: panes, worktrees, transcripts and hooks are all read locally. Each would need a remote form.
- **Send the builds alone.** Rejected: an agent runs its checks in its worktree, so the files would have to follow at every command.
- **Retry on another machine when no reply comes.** Rejected: a lost reply is not a lost start, and this gives two threads on one task.
- **A time past which the other machine refuses the start.** Rejected: its clock can step back, and the owner would wait for that time.
- **A queue shared by the machines.** Rejected: no start has to wait for a machine. When none has room, the hub starts it, as before.

## Consequences

- A discussion stays on the hub, and a thread placed elsewhere starts no thread. The hub follows one thread for each dispatch: the threads of a placed one would work, ask and keep their files out of its sight.
- Only a plain start by the owner can leave, with its `--done` condition if it has one: the machine that runs the thread keeps the condition and gets the claim. A PR is protected by the hub's own checkout, a ticket by its records.
- A relay is one thread: its planner, its implementer and its adversary run in turn in the same folder, so it leaves whole. The start names the profiles and the `go` of the hub's project, so the owner is asked no more and no less than on the hub.
- Git keeps two worktrees of one checkout off the same branch, and it cannot see another machine. So the dispatch holds the branch of its thread, in its GitHub repository, and the hub refuses any other start on it until the thread is over. Only a branch new to the hub leaves, and the other machine takes it only if it is new there too: a branch that exists has commits that the other side may lack. The branch that the thread makes or moves to is held in the same way, once the hub has read it.
- After that thread, the branch belongs to the hub again. Its next start begins at what was pushed. Commits left out by a forced end stay on the other machine.
- The hub relays the owner's commands on a thread to the Fleet that has it, by the exact id of the thread. One that changes the thread goes once, and no other machine is tried. An agent of the hub gets no reach on another machine. A command that is not relayed says so instead of calling the thread unknown.
- The hub follows a thread at the address and in the database where it was sent, whatever `[balancer]` says later. An answer from another database settles nothing.
- A database copied to another machine keeps its identity. If the SSH alias then moves to the copy while a start is unconfirmed, the copy can wrongly say that it never ran. Do not copy a Fleet database between machines.
- A machine cut off for good leaves its starts unconfirmed and its slugs held, since nothing can prove what it did.
- The hub reaches the others with the owner's own SSH access. That is right for one owner on their own machines, and for nothing wider.
