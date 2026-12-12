---
date: 2026-12-01
date_source: first git publication
status: accepted
---

# No token budget; a breaker stops runaway loops

The fleet sets no token budget or quota per agent or project. A harness does not always expose tokens, and a budget stops useful work along with runaway work. Instead, after five wakes for the same cause without progress, the daemon stops waking the thread or agent and asks the owner. Spend is recorded and shown, never enforced.

## Consequences

- Amended by ADR 0043: spend may also alert the owner once per thread and local day; it is still never enforced.
