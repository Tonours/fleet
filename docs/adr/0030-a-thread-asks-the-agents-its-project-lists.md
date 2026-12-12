---
date: 2026-11-18
status: accepted
---

# 30. A thread asks the agents its project lists

Status: accepted, 2026-11-18. Amends ADR 0011.

ADR 0011 let the interlocutor ask a live thread and kept "threads still cannot ask". A thread that needs an agent's knowledge (a specialist's repo, a reviewer) had to go through `fleet question` and wait for the owner or its coordinator to relay. A project already declares `canAsk`, parsed and checked for unknown callees, but nothing read it at runtime.

## Decisions

- **The project list authorises, and nothing else.** A thread session, worker included, may `fleet ask` an agent its project's `canAsk` lists. No chief or specialist shortcut applies to a thread asker. Any other agent is refused with ``thread <id> may not ask <agent>: project <p> does not list it in canAsk; use `fleet question` `` and no ask is recorded.
- **The asker is `thread:<id>`.** Only the thread's current, open session asks, while the thread is working or blocked. The ask is dispatched to the agent as a one-shot like any agent ask, and the callee's prompt names the thread by project and slug.
- **Three bounds beyond an agent's.** On top of pause, size, cycle, depth and the 30-minute deadline:
  - one open ask to an agent per thread at a time; the identical retry from the same session returns it, and a later session of the thread is refused with the open ask's id;
  - at most 6 asks to agents per thread per rolling hour;
  - the stack starts with `thread:<id>`, so the callee's own asks count the thread in their depth, and a session whose stack holds the thread cannot `fleet ask thread` it back.
- **The answer is the asking thread's.** An ask from `thread:<t>` is read by who reads thread `t` (its session, its coordinator, its specialist, the owner, the chief), or, sent to a thread, by who reads that thread, or, sent to an agent, by that agent's open sessions. The thread reads it with `--wait`, `fleet ask-result` or `fleet context`.

## Considered Options

- **Any agent, like the chief.** Rejected: a thread's task is narrow and its project knows which agents serve it.
- **No bounds beyond an agent's.** Rejected: a thread runs long and loops on its own; a thread and an agent asking each other would not stop, and every ask runs a paid one-shot.
- **Ask through `fleet question` only.** Rejected: it spends the owner's attention on questions an agent answers.

## Consequences

- Supersedes "threads still cannot ask" in ADR 0011 for the agents a project lists; asks to threads are unchanged.
- A thread-to-thread ask is now hidden from callers that read neither thread.
- The bounds count asks to agents only; a coordinator's asks to its workers do not count.
