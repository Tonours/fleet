# fleet docs

fleet runs agents and task threads in terminal panes on your Mac or your Linux machine.

- New to fleet: read [How fleet works](concepts.md), then follow [Install](install.md) up to your first thread.
- Something is broken: see [troubleshooting](../skills/fleet/references/troubleshooting.md).
- Looking for a command: see the [CLI reference](cli.md).

## Start

| Page | Read it to |
| --- | --- |
| [How fleet works](concepts.md) | Understand the daemon, sessions, agents, threads and proposals. |
| [Install](install.md) | Take a Mac or a Linux machine from nothing to a first thread, update fleet or remove it. |
| [Configuration](configuration.md) | Look up every key of `fleet.toml`, agents and projects, and change them safely. |

## Every day

| Page | Read it to |
| --- | --- |
| [The board](board.md) | Read what needs you, decide from the CLI, and know what interrupts you and what the brief holds. |
| [The interlocutor](interlocutor.md) | Talk to the chief of staff, and know what it may do for you. |
| [Threads and discussions](threads.md) | Follow a task from start to merge: workers, queues, PRs, sleep, wakes, rotation and end. |
| [Agents](agents.md) | Schedule ticks, ask agents, run effects at most once, and review PRs. |
| [The control cockpit](control.md) | Follow and decide in a full-screen terminal view, `fleet control`. |
| [Fleet Desktop](desktop.md) | Answer what waits for you, talk to the chief of staff and follow PRs and reviews in a window. |

## Turn on more

Each of these is optional.

| Page | Read it to |
| --- | --- |
| [Slack](slack.md) | Decide from a Slack DM, and mention fleet in a channel to ask the chief, review a PR or fix a bug. |
| [The factory](factory.md) | Carry one request to a reviewed PR that you only have to merge. |
| [Linear intake](linear.md) | Let the daemon take your assigned Linear tickets to ready PRs. |
| [Automations](automations.md) | Run a Slack DM action on its own, such as a fix thread on red checks. |
| [Source routing, watchdog and Acting Ahead](superagent.md) | Send source events to threads, watch progress from outside the daemon, and inspect private correction candidates. |
| [Daily improvement](daily-improvement.md) | Run the daily improvement job and its weekly decision audit. |
| [herdr-core](hc.md) | Run the panes on herdr-core (`hc`) instead of herdr. |
| [Output compression](context-compression.md) | Shorten large logs and JSON files before an agent reads them. |

## Operate and look up

| Page | Read it to |
| --- | --- |
| [Operations](operations.md) | Run the service, update, read logs and context sizes, and go back to an earlier copy. |
| [CLI reference](cli.md) | Look up a command, who may call it, and its exit codes. |
| [Socket protocol](protocol.md) | Write a client on the daemon's local JSON socket. |

## Contribute

| Page | Read it to |
| --- | --- |
| [Development](development.md) | Find each feature in the code, build, test and release fleet. |
| [Desktop design](desktop-design.md) | Build a page of the window: what it becomes, and the rules that each page follows. |
| [Speed](performance.md) | Replay the six timings the owner waits for and compare two versions. |
| [Desktop release rehearsal](desktop-rehearsal.md) | Check the desktop window against an isolated daemon before a release. |

## Design records

| Folder | Holds |
| --- | --- |
| [`adr/`](adr/) | Architecture decisions, one per file. See the [decision index](adr/README.md). |
| [`spec/`](spec/) | The original tech spec, and [the link between the phone and the host](spec/phone-link.md). |

The glossary is [`CONTEXT.md`](../CONTEXT.md), at the root.

Use the guides above for current behavior: a spec or an ADR keeps the context of its time, and does not prove that a feature shipped. In an ADR, `date_source: first git publication` means the decision had no recorded date, so its date is its first appearance in this repository.

This table lists the ADRs that another one changes, and the one on hold:

| ADR | Status |
| --- | --- |
| [0002](adr/0002-herdr-is-the-only-v1-surface.md) | Amended by [0020](adr/0020-the-owner-acts-from-a-slack-dm.md), [0023](adr/0023-herdr-core-is-a-second-pane-runtime.md), [0034](adr/0034-pane-runtimes-are-adapters.md), [0036](adr/0036-fleet-control-is-the-owners-terminal-surface.md), [0041](adr/0041-the-herdr-app-window-takes-decisions.md) |
| [0003](adr/0003-models-woken-only-by-owner-tick-or-own-work.md) | Amended by [0019](adr/0019-the-chief-and-coordinators-decide-for-the-owner.md), [0021](adr/0021-opt-in-source-routing-and-independent-progress-observation.md), [0039](adr/0039-the-daemon-hands-the-chief-what-it-cannot-settle.md) |
| [0004](adr/0004-effects-gated-by-proposals-credentials-in-daemon.md) | Amended by [0018](adr/0018-the-daemon-takes-assigned-linear-tickets-to-a-ready-pr.md), [0019](adr/0019-the-chief-and-coordinators-decide-for-the-owner.md), [0020](adr/0020-the-owner-acts-from-a-slack-dm.md), [0032](adr/0032-fleet-follows-two-review-watchers-and-requests-the-owner-as-reviewer.md) |
| [0006](adr/0006-no-token-budget-breaker-instead.md) | Amended by [0043](adr/0043-thread-spend-alert.md) |
| [0007](adr/0007-acyclic-ask-graph.md) | Partly superseded by [0011](adr/0011-the-interlocutor-asks-threads.md) |
| [0009](adr/0009-projects-added-through-the-daemon.md) | Partly superseded by [0010](adr/0010-configuration-files-changed-through-the-daemon.md) |
| [0011](adr/0011-the-interlocutor-asks-threads.md) | Amended by [0030](adr/0030-a-thread-asks-the-agents-its-project-lists.md), [0031](adr/0031-a-threads-controller-steers-it.md) |
| [0012](adr/0012-fleet-is-one-rust-build.md) | Amended by [0013](adr/0013-fleet-ships-prebuilt-binaries-on-a-dist-branch.md) |
| [0013](adr/0013-fleet-ships-prebuilt-binaries-on-a-dist-branch.md) | On hold, classified as proposed |
| [0014](adr/0014-the-owner-decides-in-the-exchange-through-the-permission-prompt.md) | Superseded by [0019](adr/0019-the-chief-and-coordinators-decide-for-the-owner.md) |
| [0015](adr/0015-threads-decide-in-task-choices-coordinators-answer-their-workers.md) | Amended by [0019](adr/0019-the-chief-and-coordinators-decide-for-the-owner.md), [0023](adr/0023-herdr-core-is-a-second-pane-runtime.md) |
| [0016](adr/0016-a-claude-thread-records-the-owners-pick-in-its-own-session.md) | Superseded by [0019](adr/0019-the-chief-and-coordinators-decide-for-the-owner.md) |
| [0017](adr/0017-coordinator-threads-share-the-interlocutors-rights.md) | Amended by [0019](adr/0019-the-chief-and-coordinators-decide-for-the-owner.md), [0033](adr/0033-a-handover-waits-for-a-free-thread.md) |
| [0019](adr/0019-the-chief-and-coordinators-decide-for-the-owner.md) | Amended by [0024](adr/0024-specialists-own-domains-and-dispatch-threads.md), [0039](adr/0039-the-daemon-hands-the-chief-what-it-cannot-settle.md), [0047](adr/0047-fleet-desktop-centers-on-an-actionable-chief-of-staff-and-three-spaces.md) |
| [0020](adr/0020-the-owner-acts-from-a-slack-dm.md) | Amended by [0021](adr/0021-opt-in-source-routing-and-independent-progress-observation.md) |
| [0022](adr/0022-native-shadow-candidates-require-explicit-owner-publication.md) | Amended by [0054](adr/0054-on-linux-bubblewrap-and-a-kernel-filter-replace-sandbox-exec.md) |
| [0023](adr/0023-herdr-core-is-a-second-pane-runtime.md) | Amended by [0034](adr/0034-pane-runtimes-are-adapters.md) |
| [0024](adr/0024-specialists-own-domains-and-dispatch-threads.md) | Partly superseded by [0028](adr/0028-specialists-are-consultants.md) |
| [0029](adr/0029-a-queued-start-keeps-its-starter.md) | Amended by [0044](adr/0044-a-held-queue-keeps-a-sleeping-threads-slot.md) |
| [0030](adr/0030-a-thread-asks-the-agents-its-project-lists.md) | Amended by [0031](adr/0031-a-threads-controller-steers-it.md) |
| [0032](adr/0032-fleet-follows-two-review-watchers-and-requests-the-owner-as-reviewer.md) | Amended by [0038](adr/0038-retire-pr-review-watch.md) |
| [0034](adr/0034-pane-runtimes-are-adapters.md) | Amended by [0053](adr/0053-on-linux-the-owner-is-told-by-ancestry-and-environment.md) |
| [0036](adr/0036-fleet-control-is-the-owners-terminal-surface.md) | Amended by [0041](adr/0041-the-herdr-app-window-takes-decisions.md) |
| [0039](adr/0039-the-daemon-hands-the-chief-what-it-cannot-settle.md) | Amended by [0047](adr/0047-fleet-desktop-centers-on-an-actionable-chief-of-staff-and-three-spaces.md) |
| [0046](adr/0046-fleet-desktop-owns-a-tailwind-and-shadcn-design-system.md) | Amended by [0047](adr/0047-fleet-desktop-centers-on-an-actionable-chief-of-staff-and-three-spaces.md), [0069](adr/0069-fleet-desktop-shows-one-sheet-for-each-work.md) |
| [0047](adr/0047-fleet-desktop-centers-on-an-actionable-chief-of-staff-and-three-spaces.md) | Amended by [0059](adr/0059-the-factory-is-a-space-of-the-desktop.md), [0069](adr/0069-fleet-desktop-shows-one-sheet-for-each-work.md) |
| [0059](adr/0059-the-factory-is-a-space-of-the-desktop.md) | Amended by [0069](adr/0069-fleet-desktop-shows-one-sheet-for-each-work.md) |
