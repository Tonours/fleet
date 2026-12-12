---
date: 2026-12-01
date_source: first git publication
status: accepted
---

# Coordinator threads share the interlocutor's rights, and hand their workers over

The owner could not chain Claude and Pi on one ticket: a project has one `threadHarness`, a worker had to live in its coordinator's project, so a Claude coordinator could not start a Pi worker. The owner made a twin project (`security-fixes-pi`) and ran a four-step pipeline per ticket by hand. Every top-level thread or discussion is now a coordinator: a thread is one coordinator and its workers, like a security thread with one worker per ticket. A thread records its own harness (`fleet thread start --harness`), a coordinator starts workers in any project, and `fleet thread handover` ends an idle worker's session and starts a fresh one, maybe of another harness, in the same worktree with the next step typed in full. A coordinator also gets the interlocutor's other rights over its own work: `project add`, `config put` and `config remove` record a pending proposal whose origin is the thread. The owner's decisions stay the owner's: approving, rejecting, settling, answering the owner's questions, pausing and resolving are refused to a coordinator, as ADR 0004 and ADR 0014 require.

## Considered Options

- A worker per harness, one after the other: git refuses one branch in two worktrees, so each step would need its own branch and the steps would not share a PR.
- Keep twin projects per harness: the owner's workaround, duplicating instructions and memory, and still no way to chain from one coordinator.
- Let a worker switch harness itself: a worker would end its own session mid-turn, and nothing would check that its note is written.
- Give a coordinator the owner's commands: a thread reads untrusted data (PRs, tickets, tool output), so an instruction in that data would approve its own proposal.

## Consequences

- The thread keeps its step, harness, model and effort across wakes and rotations, until the next handover. Model and effort left out on a handover fall back to the project's on the project's harness, else to the harness's own default, since a Claude model would not fit Pi.
- A handover is refused while the thread is busy, not idle, holds a draft in its input box, waits on a question or has an answer not yet typed. Pi's input box cannot be read, so a draft there is lost.
- The thread records the session to end before ending it; a crash in between is finished by the next sweep or wake.
- A cross-project worker sits in its own project's group on the board; its coordinator reads it in `self.workers` of `fleet context`, and its worker update line reads `<project>/<slug>`.
- A coordinator hands over only its own workers, never itself or another coordinator's; the owner and the interlocutor may hand over any thread.
- Amended by ADR 0019: a coordinator shares the owner's decisions too, and its own proposals are approved at creation.
