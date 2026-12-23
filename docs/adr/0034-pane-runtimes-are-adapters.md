---
date: 2026-11-19
status: accepted
---

# 34. Pane runtimes are adapters

Date: 2026-11-19

Status: accepted

## Context

Fleet's daemon calls a concrete Herdr client. That client dispatches to the
Herdr CLI or herdr-core (`hc`), while the installer also packages Herdr's
panel. A third host would have to know these distinctions and Fleet's current
socket details.

## Decision

The daemon uses a compiled Rust port, `PaneRuntime`, for pane and workspace
operations. Herdr CLI and `hc` implement the same port. The startup code selects
the adapter from configuration. The daemon owns session state, caller
authorization and scheduling. It sees runtime identifiers, neutral pane
types and declared capabilities through the port.

Fleet exposes its client contract through the CLI and the local socket. The
socket contract will publish a protocol version, access requirements and
stable error codes. A separate ADR will approve which methods the contract
guarantees.

An integration can contain up to three parts. The term "plugin" can
refer to any of them.

| Part | Direction | Example |
| --- | --- | --- |
| Runtime adapter | Fleet calls the host | The Herdr CLI or `hc` implementation of `PaneRuntime` |
| Client | The host calls Fleet | A panel that reads board state and sends decisions |
| Packaging | The host installs or configures the integration | The Herdr plugin manifest, install script and panel assets |

Fleet verifies caller identity independently of the host's pane identifier.
A process launched inside a Fleet session must never be classified as
`Owner`, regardless of the adapter. An unverifiable caller is refused owner
access. Phase 0 compiles the library on Linux. The Linux peer credential
path keeps daemon startup disabled until phase 4 validates Linux caller
authorization.
[ADR 0053](0053-on-linux-the-owner-is-told-by-ancestry-and-environment.md)
brings that authorization and lets the daemon start on Linux.

## Considered Options

- Keep adding backends to the Herdr client. Its callers would continue to
  depend on types and behavior named after one host.
- Load external drivers now. That would commit Fleet to a driver protocol
  and an identity contract before measuring how a third host uses the port.

## Consequences

- The Herdr CLI and `hc` keep their current behavior, covered by the same
  conformance scenarios. The architecture test guards the daemon boundary.
- Host-specific installation lives at the integration boundary. Existing
  Herdr installs need a verified upgrade path before any package move.
- Sessions recorded under another runtime remain open while that runtime is
  inactive. Startup checks still close a recorded session if its process has
  died.
- Orca starts as a prototype against the port. Driver packaging and a
  separate driver protocol can follow when a concrete host needs them.
- This decision amends [ADR 0002](0002-herdr-is-the-only-v1-surface.md) and
  [ADR 0023](0023-herdr-core-is-a-second-pane-runtime.md).
