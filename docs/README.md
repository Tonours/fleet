# fleet docs

fleet runs agents and task threads through herdr on your Mac. Start with [How fleet works](concepts.md), then [Install](install.md).

## Guides

| Page | Read it to |
| --- | --- |
| [How fleet works](concepts.md) | Understand the daemon, sessions, agents, threads and proposals. |
| [Install](install.md) | Install, update or remove fleet on a Mac. |
| [Configuration](configuration.md) | Write `fleet.toml`, agents and projects, and change them safely. |
| [The board](board.md) | Read what needs you, decide from the CLI, and know what interrupts you and what the brief holds. |
| [The control cockpit](control.md) | Decide questions, proposals and unknown effects from `fleet control`, and know what it refuses. |
| [The interlocutor](interlocutor.md) | Know how the exchange starts, what it may do and when it rotates. |
| [Threads and discussions](threads.md) | Follow a task from start to merge: workers, PRs, sleep, wakes, rotation, end. |
| [Agents](agents.md) | Schedule ticks, ask agents, run effects at most once, and review PRs. |
| [Linear intake](linear.md) | Let the daemon take your assigned Linear tickets to ready PRs. |
| [Slack](slack.md) | Act on what needs you from a Slack DM, and mention fleet in any channel to ask the chief, review a PR or investigate a bug. |
| [Automations](automations.md) | Declare rules that run a Slack DM action for you: a fix thread on PR feedback or red checks, a relaunch of a failed thread or ticket. |
| [Source routing, watchdog and Acting Ahead](superagent.md) | Follow conversations, steer work, choose source policies, observe progress and inspect private correction candidates. |
| [Daily improvement](daily-improvement.md) | Install and run the daily improvement job and its weekly decision audit. |
| [Operations](operations.md) | Run the service and the plugin, update, and read context sizes. |
| [CLI reference](cli.md) | Look up a command, who may call it, and its exit codes. |
| [Socket protocol](protocol.md) | Discover the daemon and use its stable local JSON interface. |
| [herdr-core](hc.md) | Run fleet's panes on herdr-core (`hc`) instead of herdr. |
| [Output compression](context-compression.md) | Read large logs and JSON through the Caveman reader, and run the compression pilot. |
| [Development](development.md) | Find each feature in the code, understand its enforcement boundaries, build, test and release fleet. |

When something breaks, see [troubleshooting](../skills/fleet/references/troubleshooting.md).

## Design records

| Folder | Holds |
| --- | --- |
| [`adr/`](adr/) | Architecture decisions, one per file. |
| [`spec/`](spec/) | The original tech spec. |

The glossary is [`CONTEXT.md`](../CONTEXT.md), at the root.

Use the guides above for current behavior. Specs, plans and research keep the context of their original work; a proposal or design validation there does not prove the feature shipped. ADRs record decisions and their amendments. In particular, [ADR 0013](adr/0013-fleet-ships-prebuilt-binaries-on-a-dist-branch.md) is on hold, and [ADR 0019](adr/0019-the-chief-and-coordinators-decide-for-the-owner.md) supersedes the approval lock of ADR 0014 and the `answer-own` flow of ADR 0016.
