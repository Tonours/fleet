---
date: 2026-11-25
status: accepted
---

# 36. Fleet control is the owner's terminal surface

Date: 2026-11-25

Status: accepted

## Context

[ADR 0002](0002-herdr-is-the-only-v1-surface.md) made herdr the only v1
surface: a board pane for the decision queue, and the herdr app for the
spaces. The owner now reads activity, timelines and graphs and decides on
questions and proposals in one place, which a list of spaces in an app cannot
hold. [ADR 0035](0035-fleet-publishes-a-versioned-socket-protocol.md) lets a
client discover what the daemon serves.

## Decision

`fleet control` is the owner's terminal surface for reading and deciding. It
is a client of the daemon's socket and keeps no state of its own. The
herdr-app mod keeps only the spaces list. The daemon serves what the surface
reads through owner-only socket methods that stay internal, such as `series`,
the hourly activity series of the last 24 UTC hours.

## Consequences

- Amends ADR 0002: the board pane is no longer the only place the owner reads and decides.
- Every new read the surface needs is an owner-only method documented in the protocol reference, not a second path into the database.
- The herdr-app mod loses its other panels; the spaces list stays.
- Amended by [ADR 0041](0041-the-herdr-app-window-takes-decisions.md): the mod gets a bar and a window that answers.
