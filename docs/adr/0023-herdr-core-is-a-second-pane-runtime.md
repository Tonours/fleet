---
date: 2026-11-02
status: accepted
---

# 23. herdr-core is a second pane runtime

Date: 2026-11-02

Status: accepted

## Context

The new herdr splits its terminal core (`hc`) from its TUI and adds a desktop app. `hc` has no workspaces, tabs or agents: it runs terminals, labels them and takes status reports from the programs (OSC 7501). fleet's daemon is written against herdr's agent commands, and about fifty pane tests pin that behavior.

## Decision

Keep the daemon unchanged and add `hc` as a backend of the `Herdr` client, chosen by `runtime = "hc"`. The client keeps every signature, result shape and error code. On `hc` it emulates herdr's model: a workspace is a label, a tab is a terminal running the login shell, and an agent start types the harness command into that shell, then waits for its first status report. A contract suite runs one scenario list against the fake herdr and against an isolated `hc`.

Pi does not report OSC 7501, so it is refused on `hc`.

## Considered Options

- Rewrite the pane layer on `hc` primitives (`hc run claude`): simpler on `hc`, but it drops the shell-then-agent proof and the existing tests stop covering it.
- Replace herdr outright: the app mod and a plugin-free install do not exist yet.

## Consequences

- Amends ADR 0002: the herdr app is a second surface once a mod exists; until then `hc attach` and the app's terminal list show the sessions.
- Tests that need a real `hc` run only with `FLEET_TEST_HC` (`scripts/hc-e2e.sh`), in a scratch core that never registers a launchd job.
- [ADR 0034](0034-pane-runtimes-are-adapters.md) defines the shared port for the Herdr CLI and `hc` adapters.
