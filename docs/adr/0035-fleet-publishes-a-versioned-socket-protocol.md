---
date: 2026-11-21
status: accepted
---

# 35. Fleet publishes a versioned socket protocol

Date: 2026-11-21

Status: accepted

## Context

[ADR 0034](0034-pane-runtimes-are-adapters.md) separates Fleet's pane
adapters from its client contract. Fleet already serves a local socket used
by its CLI, board and watchdog. An external client needs to discover what
the installed daemon supports and know which operations Fleet will keep
compatible.

## Decision

Fleet publishes protocol 1 through `hello` and documents the request and
response envelopes, error codes, method access and stability in
[the socket protocol reference](../protocol.md). The daemon builds discovery
from its registered method table and its selected runtime.

`hello` and `status` are the initial stable methods. For `status`, clients
may depend on `pid` and `paused`. The nested status diagnostics and the other
socket methods remain internal. Their documentation records current
behavior so maintainers can see what clients already use. The access class
describes the socket gate even when a handler imposes additional checks.

Changes to a stable value must preserve its documented meaning and JSON
type. Clients accept additional fields and method names. An incompatible
change to the stable contract requires a new protocol version. The SQLite
schema and the board feed each have their own version.

## Consequences

The documentation test compares every documented method and gate with the
daemon's `hello` result. Clients can discover new runtimes without treating
the internal board snapshot, configuration or action shapes as permanent
interfaces.
