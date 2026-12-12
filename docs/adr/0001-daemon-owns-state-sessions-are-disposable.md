---
date: 2026-12-01
date_source: first git publication
status: accepted
---

# One daemon owns the state; sessions are disposable and harness-agnostic

A single daemon owns `fleet.sqlite` and decides when every agent, thread and session runs, but it never reasons. Every model runs in a disposable session on Pi, Claude Code or Codex, driven through herdr, and continuity comes only from fleet state and memory documents. We chose this over Pi Durable, the previous runtime, because a durable conversation ties the fleet to one harness and is exactly the long context that made the herdr-projects trial expensive (coordinators read ~1.63 B tokens in two weeks).

## Consequences

Going back to durable conversations means moving state out of SQLite into conversations. A session may run twice after a crash, so results are recorded once per tick or ask id.
