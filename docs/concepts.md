# How fleet works

fleet is a daemon that runs agents and task threads for you on one machine. The state lives in the daemon, the work in disposable harness sessions.

```
 owner ───► fleet command ────┐
 sessions ► fleet command ────┤
                              ▼
                        fleet.sock
                              │
                     ┌────────┴────────┐
                     │  fleet-daemon   │──► fleet.sqlite
                     │    (service)    │
                     └────────┬────────┘
                              │  pane runtime (herdr, hc), git, gh, harness CLIs
               ┌──────────────┴──────────────┐
               ▼                             ▼
         pane sessions                one-shot sessions
  interlocutor, threads,          ticks, asks, PR reviews,
       discussions                  brief synthesis
```

## The daemon

One daemon runs per machine, as the [service](operations.md#the-service) `com.tonours.fleet`: a launchd agent on macOS, a systemd user unit on Linux. It loads the configuration folder at start. A compatible project change (`fleet config put`, `fleet project add`) is reloaded in place; any other change made by `fleet config put` asks for a restart, and a hand edit needs `fleet restart`. A write reports `reloaded`, `unchanged`, `restarting` or the reason it could not take effect. It owns `fleet.sqlite` and serves the Unix socket `fleet.sock`. The `fleet` command and every session talk to that socket. Panes are driven through the runtime adapter that `fleet.toml` selects (`runtime`: the herdr CLI or `hc`, [herdr-core](hc.md)).

Sessions are disposable, because the state lives in the daemon ([ADR 0001](adr/0001-daemon-owns-state-sessions-are-disposable.md)). Models run for your messages, scheduled ticks and work events ([ADR 0003](adr/0003-models-woken-only-by-owner-tick-or-own-work.md)). Pending decisions, Linear triage, reviews and a brief synthesis can start one-shot runs without your next message. A sleeping thread has no session and uses no tokens.

## Sessions

A session is one run of a harness (Claude Code, Codex or Pi) that the daemon started. It is one of two kinds:

- **One-shot**: the harness runs a prompt and exits. Ticks, asks, PR reviews, the brief synthesis and the decider run this way.
- **Pane**: the harness lives in a herdr pane. The interlocutor, threads and discussions run this way. The daemon types prompts into the pane and reads its state. The interlocutor has the workspace `fleet:chief-of-staff`. A topic has one workspace, labelled `fleet:<project>/<slug>` after its root thread, and each worker opens as a tab in it.

## Agents

An agent is a file, `agents/<name>.md`. Its frontmatter sets a harness, an optional project, schedule triggers and the agents it may ask. The body is its role.

A schedule trigger admits ticks, and each tick runs as a one-shot session of the agent. An agent asks another with `fleet ask`. The asked agent runs one-shot and answers with `fleet answer` within 30 minutes. The ask graph has no cycles ([ADR 0007](adr/0007-acyclic-ask-graph.md)).

Setup writes two agents when none exists: `chief-of-staff`, the interlocutor, and `pr-shepherd`, which answers questions about PR reviews.

A specialist is an agent that knows some repos. It is a consultant: `fleet context` lists it under `consultants` as advice, and the chief starts threads on any repo itself ([ADR 0028](adr/0028-specialists-are-consultants.md)). A specialist still takes the events of its repos that no thread follows and no live automation rule takes, and starts and follows its own threads. See [Agents](agents.md).

## The interlocutor

`chief-of-staff` lives in a pane, in its own herdr workspace. You talk to the fleet there. The daemon keeps that exchange open and types a handoff into it: role, contract, fleet state and memory.

The chief acts as you. It reads `fleet context`, asks agents, starts threads, relays `fleet topo` for the status, and runs the owner's commands. It never writes code. When its context gets big or cold, the daemon rotates it to a fresh one, but only while you are not using it. See [The interlocutor](interlocutor.md).

## Projects and threads

A project is a file, `projects/<slug>.md`: a goal, a folder, its repositories, the harness its threads run on and their wake rules. The body is the instructions every thread gets. Optional keys pick profiles or pace starts: `relay` makes its code threads plan on one profile and implement on another ([a project relay](threads.md#a-project-relay)), `followUpProfile` runs PR follow-up sessions on a named profile ([a PR follow-up profile](threads.md#a-pr-follow-up-profile)), and `queue` queues its plain starts in one named queue ([Queue thread starts](threads.md#queue-thread-starts)).

A thread carries one task in its own git worktree, on a branch `fleet/<id>-<slug>` (or a name you pick), in its own pane. It commits, pushes its own branch without asking, and opens its PR. It never merges. It never polls its PR or CI either: a `fleet hook` denies `gh pr checks --watch`, `gh run watch` and the like in Claude panes, and its `fleet-guard` extension does the same in Pi panes; fleet wakes the thread instead.

With `gh` configured, the daemon follows the thread's PR:

1. An idle thread whose PR matches its branch goes to sleep. Its session and pane close, whatever its harness.
2. It wakes in a fresh pane, from its handoff note, when checks fail, checks pass on a draft, a reviewer comments or its question is answered.
3. A merged or closed PR resolves it. Its worktree goes away when nothing would be lost. Cleanup errors get up to 3 retries, every 10 minutes. Saved changes or commits go straight to the decider. See [Resolve](threads.md#resolve).

A working thread that goes idle without a question climbs the [idle ladder](threads.md#idle-ladder): a nudge, then a fresh session, then a question to the chief. A thread with no PR ends by [claiming it is done](threads.md#done-claim) with `fleet thread done --evidence`; the chief checks the claim and resolves it, with a reason.

A top-level thread is a coordinator. It starts worker threads, one per PR, in any project, and follows them through `fleet context` instead of watching their panes. It sleeps while it waits on its workers. It hands a worker over to a fresh session, maybe of another harness, for its next step: Claude plans, Pi implements, Claude reviews, in one worktree. See [Threads and discussions](threads.md).

A thread's state (`starting`, `working`, `blocked`, `sleeping`, `resolved` or `failed`) says where it is in that life. It does not say whether its agent is busy right now. That is the pane's state, `pane` in `fleet context`.

## Discussions

A discussion is a thread with no code. You work through a design with it in its pane. It ends with a report, and the `## Remember` lines of that report become memory proposals. You end it with `fleet thread resolve`, or it ends itself with `fleet thread done`.

## Linear intake

With `[linear]` set, the daemon takes the Linear tickets assigned to you to a ready PR. A tool-less triage rates each ticket and picks its repo and branch. In live mode a coordinator thread then starts one worker that plans, implements, reviews and opens the PR, and tells it to push its own branch. In shadow mode the ticket only gets a note on what live mode would do. fleet never merges, and only moves a ticket to its first started state. See [Linear intake](linear.md).

## Slack

With `[slack]` set, the daemon posts what needs you to your Slack DM, or to the channel you set: escalated questions, the proposals the decider left you, and your own PRs once ready, with new feedback, red CI or a merge conflict. You answer and approve from its buttons, start, pause and resolve threads, read `topo`, and send anything else to the chief, which replies in the thread.

Mention `@fleet` in any other channel and the chief reads that conversation and answers in its thread. That answer runs without tools, since your colleagues wrote part of what it reads. Some mentions are commands and start work as you:

- a **review** starts a discussion that reviews the PR and posts its findings on GitHub, or hands the PR to your own review watcher when you configured one. It only comments, unless `council.auto-verdict` lets it approve or request changes;
- a **ticket** starts a discussion that finds or creates the Linear ticket;
- an **investigation** starts a discussion that digs into the bug;
- a **fix** is your go on a Linear ticket, written first when there is none, and the Linear intake starts it. When other people wrote in the thread the ticket comes from, fleet asks you before it starts.

See [Slack](slack.md#commands-in-a-mention).

## Questions, proposals and effects

![Animated diagram: a worker asks its coordinator, which answers; an agent asks the decider, which looks for the answer first; only a question without an answer is escalated to you, and your answer goes back.](../assets/docs/questions.gif)

Nothing waits for you by default. The chief and the coordinators act as you, and a one-shot decider decides what is left ([ADR 0019](adr/0019-the-chief-and-coordinators-decide-for-the-owner.md)).

- **Question**: a session asks with `fleet question`. A worker's goes to its coordinator, a top-level thread's or an agent's to the decider. The decider answers from fleet, its memory, Linear, GitHub and the code. When none of them holds the answer, it escalates the question once, rephrased, with a recommendation (`fleet escalate --recommend <key>` or `--recommend-text <text>`; one is required). A discussion's question and the interlocutor's own go straight to you. You answer only an escalated question. Your answer is typed back into the pane, or read from `fleet context`.
- **Proposal**: anything with an effect is a pending record with its exact arguments. The decider approves or rejects it. A proposal the chief, a coordinator or a specialist makes is approved at creation, with [two exceptions](agents.md#proposals-and-effects). What the decider leaves is yours to approve, reject with a reason, or let expire after 24 hours.
- **Effect**: an approved proposal of an effect tool runs at most once ([ADR 0005](adr/0005-effects-run-at-most-once.md)); no effect tool is built in today, and `fleet.remember`, `fleet.project` and `fleet.config` are applied once by the daemon when approved. When the daemon cannot tell whether a retry already applied, the effect stays `unknown`. The decider settles it, or leaves it to you.

The decider also takes the kept worktrees no retry can clean, and the failed threads, grouped by project and failure. Every decision records who made it. The decisions of the last 24 hours show in `fleet topo` as `Décidé pour toi`. `fleet pause` stops all of them.

The daemon's own proposals are `fleet.remember` (a memory line), `fleet.project` (a new project) and `fleet.config` (a configuration file change). No built-in effect tool exists, so agents cannot propose any other effect.

## Who is calling

The daemon knows who calls from the calling process, never from an argument:

- a process that descends from a fleet session, or runs in a fleet pane, is that session;
- any other caller it can classify is you, the owner;
- a caller it cannot classify is refused owner actions.

Owner actions (decisions, pause, restart and the like) are refused from sessions, with three exceptions that act as you:

- any open session of the interlocutor, its exchange pane or a one-shot such as the decider;
- any open session of a [specialist](agents.md#specialists);
- the open pane session of a coordinator, a top-level thread that is `working` or `blocked` and that no specialist started.

A worker, any other agent and an ended or replaced session stay refused. See [CLI](cli.md#who-may-call-what).

Starting a thread and asking a thread are narrower: the chief makes those calls from its exchange pane or from the one-shot that answers your own Slack message, wherever you wrote it (your DM, the configured channel, a mention, a reply under a fleet post), in a thread that holds a message you sent the chief. Another one-shot is refused: the decider, an ask to the chief, and a run with no message of yours in its thread. A plan-review question is answered only by you.

## What reaches you

- **The board**: what needs you, then your topics by stage, panes, agents, PR reviews and the brief. `fleet topo` prints it as text and ends with the command that decides each item that needs you.
- **The cockpit**: `fleet control` draws the same snapshot live, in tabs, with a journal, activity sparklines and each thread's step trail, and lets you answer, approve or reject from it ([The control cockpit](control.md)).
- **Needs you** holds only an escalated question, a proposal or an unknown effect the decider left, a blocked dialog and a repository to trust.
- **Interruptions**, herdr notifications: questions escalated or unanswered for 15 minutes, your PRs becoming ready or approved, feedback, failed CI, merge conflicts, PR endings and stuck work. Slack has its own quiet, mute and digest settings. See [Interruptions](board.md#interruptions).
- **The brief**: when you come back after 4 hours or more, what changed, in three lines.

See [The board](board.md).

## Where things live

| What | Where |
| --- | --- |
| Configuration | `~/.config/fleet/` (or `FLEET_CONFIG_DIR`) |
| Data folder: database, socket | `~/Library/Application Support/fleet/`, `~/.local/share/fleet/` on Linux (or `FLEET_DATA_DIR`) |
| Daemon log | `~/Library/Logs/fleet/daemon.log`, `~/.local/state/fleet/daemon.log` on Linux |
| Service | `~/Library/LaunchAgents/com.tonours.fleet.plist`, `~/.config/systemd/user/com.tonours.fleet.service` on Linux, and the same name with `.watchdog` while the watchdog is enabled |
| The `fleet` command | `<data dir>/bin/fleet`, rewritten at each daemon start |
| Installed copy of the plugin | `<data dir>/app/<commit>` |
| Thread worktree | `<project dir>/threads/<id>`, or `~/.local/share/fleet/threads/<project>/<id>` when the project dir holds whitespace ([Threads](threads.md#what-happens)) |
| Discussion folder | `<project dir>/discussions/<id>` |
| Handoff note | `<thread folder>.handoff.md` |
| Plan adversary's last run | `<thread folder>.adversary.log` |
| Discussion report | `<project dir>/reports/<id>-<slug>.md` |
| Linear API key | Keychain item `fleet-linear` (or `linear.keychain`); on Linux, the keyring item with that `service` |
| Slack tokens | Keychain items `fleet-slack-bot` and `fleet-slack-app` (or `slack.bot_keychain`, `slack.app_keychain`), stored the same way |
| Firebase key | Keychain item `fleet-firebase` (or `firebase.keychain`), stored the same way |

Next: [Install](install.md) fleet, then [write your first agent and project](configuration.md).
