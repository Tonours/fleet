---
date: 2026-11-02
status: accepted
---

# 22. Native shadow candidates require explicit owner publication

Date: 2026-11-02

Status: accepted

## Context

Source admission and ordinary branch threads have different effect contracts.
Ordinary handoffs may publish; speculative source input must not acquire that
right. A prompt restriction cannot isolate executable repository tests or grant
a model responsibility for validating its own correction.

## Decision

Use a separate opt-in native Acting Ahead executor. GitHub SourcePolicy and an
exact configured repository rule jointly admit default-branch failed CI or a
labelled open issue. SQLite owns receipts, attempts, concurrency, rolling limits,
process recovery and publication state. Shadow receipts never enter the ordinary
router's queued/running states.

Native code reproduces an actual marker-bearing failure, obtains closed file
replacement data from an anonymous tool-less Claude evaluation, constructs a
private Git candidate and verifies it in a fresh export. A macOS sandbox isolates
repository commands from the network, Fleet socket, credentials, source checkouts
and native Git metadata. There is no unsandboxed fallback. Explicit toolchain
read grants are followed by protected-root and credential denies.

Only the actual OS owner can publish an exact confirmed SHA when publication is
configured. A durable claim precedes the create-only branch push and draft PR
request. Published requests are idempotent; ambiguous ones remain unknown and
are never automatically retried. Source changes, pause and stale policy prevent
confirmation/publication. No merge path is added.

## Consequences

This supports a locally verified speculative path without using an ordinary
thread's publication authority. It adds a platform-specific executor and durable
attempt/process tables. Existing owner-UID trust still applies to trusted native
clients; separate accounts/credentials remain outside this decision. Offline
commands and explicit toolchain paths are required. The local product tests use
real Git and sandboxed tests with external model/GitHub/push adapters faked;
production toolchains, authentication and publication remain unverified.

See [superagent operations](../superagent.md) and [ADR 21](0021-opt-in-source-routing-and-independent-progress-observation.md).
