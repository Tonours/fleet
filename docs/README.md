# fleet docs

fleet runs agents and task threads through herdr on your Mac. Start with [How fleet works](concepts.md), then [Install](install.md).

## Guides

| Page | Read it to |
| --- | --- |
| [How fleet works](concepts.md) | Understand the daemon, sessions, agents, threads and proposals. |
| [Install](install.md) | Install, update or remove fleet on a Mac. |
| [Configuration](configuration.md) | Write `fleet.toml`, agents and projects, and change them safely. |
| [The board](board.md) | Read what needs you, decide from the CLI, and know what interrupts you and what the brief holds. |
| [Desktop connection preview](desktop.md) | Run the read-only desktop window and check recovery after disconnection. |
| [The control cockpit](control.md) | Decide questions, proposals and unknown effects from `fleet control`, and know what it refuses. |
| [The interlocutor](interlocutor.md) | Know how the exchange starts, what it may do and when it rotates. |
| [Threads and discussions](threads.md) | Follow a task from start to merge: workers, queues, PRs, sleep, wakes, rotation, token alerts, end. |
| [Agents](agents.md) | Schedule ticks, ask agents, run effects at most once, and review PRs. |
| [Linear intake](linear.md) | Let the daemon take your assigned Linear tickets to ready PRs. |
| [Slack](slack.md) | Act on what needs you from a Slack DM, and mention fleet in any channel to ask the chief, review a PR or investigate a bug. React :eyes: to a PR announcement to review it and follow findings until a review is clean or you approve. |
| [Automations](automations.md) | Declare rules that run a Slack DM action for you: a fix thread on PR feedback or red checks, a relaunch of a failed thread or ticket. |
| [Source routing, watchdog and Acting Ahead](superagent.md) | Follow conversations, steer work, choose source policies, observe progress and inspect private correction candidates. |
| [Daily improvement](daily-improvement.md) | Install and run the daily improvement job and its weekly decision audit. |
| [Operations](operations.md) | Run the service and the plugin, update, and read context sizes. |
| [CLI reference](cli.md) | Look up a command, who may call it, and its exit codes. |
| [Socket protocol](protocol.md) | Discover the daemon and use its stable local JSON interface. |
| [herdr-core](hc.md) | Run fleet's panes on herdr-core (`hc`) instead of herdr, and decide from the herdr desktop app's Spaces list and window. |
| [Output compression](context-compression.md) | Read large logs and JSON through the Caveman reader, and run the compression pilot. |
| [Development](development.md) | Find each feature in the code, understand its enforcement boundaries, build, test and release fleet. |
| [Speed](performance.md) | Replay the six timings the owner waits for and compare two versions of Fleet. |

When something breaks, see [troubleshooting](../skills/fleet/references/troubleshooting.md).

## Design records

| Folder | Holds |
| --- | --- |
| [`adr/`](adr/) | Architecture decisions, one per file. See the [decision index](adr/README.md). |
| [`spec/`](spec/) | The original tech spec. |

The glossary is [`CONTEXT.md`](../CONTEXT.md), at the root.

For older decisions without a recorded date, `date_source: first git publication` marks the first appearance in this repository. ADR 0013 remains on hold and is classified as proposed.

Use the guides above for current behavior. Specs, plans and research keep the context of their original work; a proposal or design validation there does not prove the feature shipped. ADRs record decisions and their amendments. The table lists those that another ADR changes, and those on hold or proposed:

| ADR | Status |
| --- | --- |
| [0002](adr/0002-herdr-is-the-only-v1-surface.md) | Amended by [0020](adr/0020-the-owner-acts-from-a-slack-dm.md), [0023](adr/0023-herdr-core-is-a-second-pane-runtime.md), [0034](adr/0034-pane-runtimes-are-adapters.md), [0036](adr/0036-fleet-control-is-the-owners-terminal-surface.md), [0041](adr/0041-the-herdr-app-window-takes-decisions.md) |
| [0003](adr/0003-models-woken-only-by-owner-tick-or-own-work.md) | Amended by [0021](adr/0021-opt-in-source-routing-and-independent-progress-observation.md), [0039](adr/0039-the-daemon-hands-the-chief-what-it-cannot-settle.md) |
| [0004](adr/0004-effects-gated-by-proposals-credentials-in-daemon.md) | Amended by [0018](adr/0018-the-daemon-takes-assigned-linear-tickets-to-a-ready-pr.md), [0019](adr/0019-the-chief-and-coordinators-decide-for-the-owner.md), [0020](adr/0020-the-owner-acts-from-a-slack-dm.md), [0032](adr/0032-fleet-follows-two-review-watchers-and-requests-the-owner-as-reviewer.md) |
| [0006](adr/0006-no-token-budget-breaker-instead.md) | Amended by [0043](adr/0043-thread-spend-alert.md) |
| [0007](adr/0007-acyclic-ask-graph.md) | Partly superseded by [0011](adr/0011-the-interlocutor-asks-threads.md) |
| [0009](adr/0009-projects-added-through-the-daemon.md) | Partly superseded by [0010](adr/0010-configuration-files-changed-through-the-daemon.md) |
| [0011](adr/0011-the-interlocutor-asks-threads.md) | Amended by [0030](adr/0030-a-thread-asks-the-agents-its-project-lists.md), [0031](adr/0031-a-threads-controller-steers-it.md) |
| [0012](adr/0012-fleet-is-one-rust-build.md) | Amended by [0013](adr/0013-fleet-ships-prebuilt-binaries-on-a-dist-branch.md) |
| [0013](adr/0013-fleet-ships-prebuilt-binaries-on-a-dist-branch.md) | On hold |
| [0014](adr/0014-the-owner-decides-in-the-exchange-through-the-permission-prompt.md) | Superseded by [0019](adr/0019-the-chief-and-coordinators-decide-for-the-owner.md) |
| [0015](adr/0015-threads-decide-in-task-choices-coordinators-answer-their-workers.md) | Amended by [0019](adr/0019-the-chief-and-coordinators-decide-for-the-owner.md), [0023](adr/0023-herdr-core-is-a-second-pane-runtime.md) |
| [0016](adr/0016-a-claude-thread-records-the-owners-pick-in-its-own-session.md) | Superseded by [0019](adr/0019-the-chief-and-coordinators-decide-for-the-owner.md) |
| [0017](adr/0017-coordinator-threads-share-the-interlocutors-rights.md) | Amended by [0019](adr/0019-the-chief-and-coordinators-decide-for-the-owner.md), [0033](adr/0033-a-handover-waits-for-a-free-thread.md) |
| [0019](adr/0019-the-chief-and-coordinators-decide-for-the-owner.md) | Amended by [0039](adr/0039-the-daemon-hands-the-chief-what-it-cannot-settle.md) |
| [0020](adr/0020-the-owner-acts-from-a-slack-dm.md) | Amended by [0021](adr/0021-opt-in-source-routing-and-independent-progress-observation.md) |
| [0023](adr/0023-herdr-core-is-a-second-pane-runtime.md) | Amended by [0034](adr/0034-pane-runtimes-are-adapters.md) |
| [0024](adr/0024-specialists-own-domains-and-dispatch-threads.md) | Partly superseded by [0028](adr/0028-specialists-are-consultants.md) |
| [0029](adr/0029-a-queued-start-keeps-its-starter.md) | Amended by [0044](adr/0044-a-held-queue-keeps-a-sleeping-threads-slot.md) |
| [0030](adr/0030-a-thread-asks-the-agents-its-project-lists.md) | Amended by [0031](adr/0031-a-threads-controller-steers-it.md) |
| [0032](adr/0032-fleet-follows-two-review-watchers-and-requests-the-owner-as-reviewer.md) | Amended by [0038](adr/0038-retire-pr-review-watch.md) |
| [0036](adr/0036-fleet-control-is-the-owners-terminal-surface.md) | Amended by [0041](adr/0041-the-herdr-app-window-takes-decisions.md) |
