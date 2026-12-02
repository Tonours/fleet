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
