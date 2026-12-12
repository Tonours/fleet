---
date: 2026-12-01
date_source: first git publication
status: accepted
---

# herdr is the only v1 surface, with one interlocutor for every project

In v1 the owner reaches the fleet only through herdr: a board pane, one decision queue and one interlocutor (`chief-of-staff`) for all projects. There is no GUI and no phone channel; a Telegram bot comes after v1. We chose one interlocutor over one coordinator per project because four places to look made the owner lose track when switching projects, and because one pane keeps the mental load low.

## Considered Options

- An Electron app: most of the cost is packaging and IPC, not agent value. The socket keeps a GUI possible as one more client.
- ntfy for the channel: its approval buttons need an HTTP endpoint reachable from the phone. Telegram long polling does not.

## Consequences

- Amended by ADR 0020: with `[slack]`, a Slack DM is a second, opt-in surface for answers, approvals, rejections, `topo` and the chief.
- Amended by ADR 0023: with `runtime = "hc"`, panes run on herdr-core and the herdr app can show them.
- Amended by ADR 0036: `fleet control` is the owner's terminal surface for reading and deciding, and the herdr app keeps only the spaces list.
- Amended by ADR 0041: the herdr app also counts what waits and takes decisions in a window.
- [ADR 0034](0034-pane-runtimes-are-adapters.md) defines the boundary for pane runtimes and Fleet clients.

## Amendment: herdr is no longer the only surface (2026-12-09)

The title and the first paragraph describe v1 and no longer hold: "There is no GUI and no phone channel" is false. The daemon serves four owner surfaces, each added by a later ADR:

- Slack DM, opt-in with `[slack]`: answers, approvals, rejections, `topo` and the chief, away from the Mac. [ADR 0020](0020-the-owner-acts-from-a-slack-dm.md). Slack replaced the planned Telegram bot, which was never built.
- The herdr app window, with `runtime = "hc"`: panes run on herdr-core and the app shows a Spaces list. [ADR 0023](0023-herdr-core-is-a-second-pane-runtime.md). [ADR 0041](0041-the-herdr-app-window-takes-decisions.md) adds a bar and a window that takes decisions.
- `fleet control`, the terminal cockpit that reads activity and decides on questions and proposals. [ADR 0036](0036-fleet-control-is-the-owners-terminal-surface.md), over the versioned socket protocol of [ADR 0035](0035-fleet-publishes-a-versioned-socket-protocol.md).
- The herdr board pane and the chief's pane, which this ADR chose, stay.

The one-interlocutor decision stands: every surface reaches the same `chief-of-staff`. [ADR 0034](0034-pane-runtimes-are-adapters.md) defines the boundary for pane runtimes and Fleet clients. See the [README](../../README.md#by-hand) for the commands.
