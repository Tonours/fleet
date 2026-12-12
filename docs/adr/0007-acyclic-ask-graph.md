---
date: 2026-12-01
date_source: first git publication
status: accepted
---

# The ask graph is acyclic, checked at startup

Agents and project threads may ask only the agents listed in their `canAsk`, and the daemon refuses to start if that graph has a cycle or names an unknown agent. Asks no longer queue behind a busy callee, so there is no wait deadlock to prevent; the rule keeps the fleet readable and bounds recursion. The envelope's stack check (no agent twice, depth at most 3) stays as defence in depth, and agents never ask threads (superseded for the interlocutor by ADR 0011).

## Amended 2026-11-05: specialist pairs

Two specialists may ask each other (`frontend` and `backend`, the owner's choice): the check counts such a pair as one edge, so any other cycle, including a longer one through the pair, still refuses the start. The stack check stops the ping-pong: an ask to an agent already in its chain is refused (`ask cycle`), and the chain holds 3 agents at most.
