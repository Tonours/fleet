---
date: 2026-12-01
date_source: first git publication
status: accepted
---

# Effects are gated by proposals and script checks; write credentials stay in the daemon

> [!NOTE]
> The read-only `GH_TOKEN` for sessions described below is not wired. Sessions run as the owner and can reach the owner's `gh` login. ADR 0019 adds owner decisions from the chief and coordinators, ADR 0018 adds the Linear state update, and ADR 0020 adds Slack-requested reviews that can post and approve. See [Development](../development.md#enforcement-boundaries) for the current boundaries.

A session never runs an external effect. It writes a proposal with exact arguments, the owner approves the arguments (never the model's summary alone), and the daemon runs the effect after re-checking preconditions in code. The GitHub write token lives only in the daemon; sessions get a read-only `GH_TOKEN`, and the socket refuses owner actions from processes that descend from a session. A thread pushing its own branch is the one exception, guarded by its instructions and by branch protection.

## Consequences

Sessions run as the owner's Unix user, so this stops a model's mistake and an ordinary prompt injection, not code that deliberately escapes (unsetting `GH_TOKEN` reaches the owner's own `gh` login). A separate macOS user for sessions was rejected for v1 as too heavy; it is the path if the threat model has to harden.

- Amended by ADR 0019: the interlocutor and coordinator threads act as the owner, so the socket refuses owner actions only from the other sessions; a thread pushes its own branch without asking.
