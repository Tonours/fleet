---
date: 2026-12-02
status: accepted
---

# 41. The herdr app window takes decisions

Date: 2026-12-02

Status: accepted

## Context

[ADR 0036](0036-fleet-control-is-the-owners-terminal-surface.md) left the
herdr-app mod only the spaces list. The owner works in that app: a list could
say that something waits, not what, and every answer meant leaving the app for
a terminal.

## Decision

The mod draws a bar that counts what waits on the owner and a window with three
tabs. The window answers questions and approves or rejects proposals. It is a
client like any other: it reads `fleet topo --json` and runs `fleet
answer-question`, `fleet approve` and `fleet reject`. A reply carries the `seen`
token of the question the owner read, so the daemon refuses it when the question
changed since. `fleet control` stays the terminal surface.

## Consequences

- Amends ADR 0002 and ADR 0036: the herdr app is a surface for deciding, not only a list.
- The window acts only on what the feed shows exactly. Anything else has its command and no button.
- Unknown effects, trust needs and blocked panes are still settled on the CLI.
- The feed carries what a decision needs (question text and token, proposal content, requested reviews), and the daemon stays the one place that checks it.
