---
date: 2026-12-01
date_source: first git publication
status: accepted
---

# The interlocutor asks live threads; threads answer from their own session

ADR 0007 ended with "agents never ask threads": an ask was answered by a fresh one-shot session of the callee, and a thread has no callee session, only the pane that carries its task. The owner wanted to ask a thread where it stands through the interlocutor without opening its pane. `fleet ask thread <thread-id>` records an ask to `thread:<id>`, from the interlocutor's open exchange session only; the daemon types it into the thread's own pane when the pane is idle and its input box empty (or wakes a sleeping thread with it), and only that thread's session answers it with `fleet answer`.

## Considered Options

- Keep reading the handoff note: stale between two notes, and it cannot answer a question the note does not cover.
- Any agent asks any thread: a thread's pane is the owner's working surface; the interlocutor already speaks for the owner, and other agents read `fleet context`.
- A one-shot session in the thread's worktree: a second writer in the same tree, without the thread's context.

## Consequences

- Supersedes "agents never ask threads" in ADR 0007 for the interlocutor alone; the `canAsk` graph and the stack checks are unchanged, and threads still cannot ask.
- An ask to a thread is never delivered as a one-shot, does not count in an agent's open asks, and expires when the thread resolves.
- Typing is at least once: a crash between typing and recording it types the ask again.
