<p align="center">
  <img src="assets/brand/fleet-logo.png" alt="fleet logo: a lowercase f and an underscore on an apricot square" width="128">
</p>

# fleet

Run proactive agents and task threads through [herdr](https://herdr.dev) on your Mac, using Claude Code, Codex or Pi.

Agents run on a schedule or when asked, and prepare the work ahead of time. Threads carry tasks in their own git worktrees, open their PRs and sleep until something needs them. You follow everything from `fleet topo` and talk to one interlocutor. Only a thread's own branch and its PR leave the machine without a decision.

> [!NOTE]
> **Status**: a personal tool, in daily use on its author's Macs. macOS only. No built-in effect tool yet: agents propose memory, project and configuration changes, nothing outside fleet.

## Features

- **One daemon per Mac**, under launchd. It holds the state. Sessions are disposable. Models run when you, a schedule, their own work or an enabled source policy wakes them.
- **Threads in worktrees**: one task, one branch, one pane, one PR, named by a slug. A coordinator thread splits a ticket into worker PRs and follows them without watching their panes. It hands a worker over from Claude to Pi and back in the same worktree.
- **PR-aware sleep**: an idle thread with an open PR sleeps, and wakes when checks fail, a trusted reviewer (repository peer or bot) comments or you answer its question. Its session and pane close. A wake starts a fresh pane from the handoff note, and a merged PR cleans the thread up.
- **An interlocutor**, `chief-of-staff`, in its own pane: ask where things stand, start a thread, change a project. It and the coordinator of each topic decide for you whatever fleet, its memory, Linear, GitHub and the code can answer. They escalate the rest.
- **A proactive chief**: the daemon hands the chief what it cannot settle on its own. A thread idle for 30 minutes gets a nudge, then a fresh session, then a question to the chief. A thread that claims its work is done (`fleet thread done --evidence`) and a follow-up that comes due (`fleet followup add`) reach it the same way.
- **Linear intake**, opt-in: the daemon takes the Linear tickets assigned to you to a ready PR, in shadow mode first. In live mode each start waits for your approval. It never merges.
- **Slack**, opt-in: what needs you lands in a Slack DM, your own PRs included once ready, with new feedback, red CI or a merge conflict. Answer, approve, start, pause, resolve, read `topo` and talk to the chief from your phone. Mention `@fleet` in any channel: the chief reads the conversation and answers there, `review` starts a discussion that reviews the PR, and `investigate`, in a Slack thread, one that digs into the bug. A message you wrote carries your rights wherever you wrote it: the DM, the configured channel, a mention or a reply under a fleet post.
- **Source subscriptions**: send your Slack replies to the task threads following that conversation. Follow GitHub or Linear events too, with explicit source policies. Subscriptions survive session rotation and daemon restarts. Stop following with `handback`.
- **Direct control**: steer a working Claude thread after fleet checks its input box, or stop one authorized background job. Inspect the source event and recipient sessions with `fleet context`.
- **A progress watchdog**, opt-in: compare observations from a separate process and flag work that appears stuck. Recovery and daemon restart each need explicit configuration.
- **Acting Ahead**, opt-in: reproduce a failed default-branch workflow or a labelled issue, prepare a private candidate and verify it in a macOS sandbox. Inspect the diff before you explicitly publish a draft PR. It never merges.
- **A board** in `fleet topo`: what needs you, then your topics by stage, panes, agents and PR reviews. Each row says what its thread does now, such as its last tool and its progress note. The list of what needs you ends with the command that decides each item. `fleet control` is the live cockpit over the same snapshot: tabs, a journal, activity sparklines and each thread's step trail, with answers, approvals and rejections from the keyboard. Herdr keeps a list of Fleet's spaces.
- **Owner notifications**: questions, PR readiness, feedback, failed CI and stuck work reach you in herdr. Slack adds quiet hours, muted notices and a digest once or twice a day. A question that needs you posts at once. A brief tells you what changed when you come back.
- **Recorded effects**: supported memory, project and configuration changes follow Fleet's proposal rules. Unknown outcomes wait for inspection instead of blind retry. Acting Ahead publication has its own explicit owner mandate.
- **PR reviews**, opt-in: `[reviews]` reviews the PRs awaiting yours and saves a local report. `fleet review <pr-url>`, the board and a Slack mention share one review route: it posts the council's review to GitHub and may approve a clean PR from someone else. Your own PRs are refused.
- **Loop metrics and daily improvement**: `fleet metrics` reads escalations, notifications, reviews, failed threads and steers over a window. An optional daily job proposes at most three improvements and audits a sample of the week's decisions.

The source router, progress watchdog and Acting Ahead executor are disabled
by default. Start with observation before enabling execution. Acting Ahead
publication is a separate switch and still requires your exact candidate SHA.
See [Source routing, watchdog and Acting Ahead](docs/superagent.md) for setup,
permissions and the limits of the local validation.

## How it works

<p align="center">
  <img src="assets/coordination.svg" alt="Animated diagram: you ask the chief of staff, which starts a coordinator thread through the fleet daemon; the coordinator consults a specialist and starts worker threads that open PRs and sleep; the daemon wakes a worker on CI or review, the worker reports to the coordinator, and the chief tells you the PR is ready to merge." width="100%">
</p>

You talk to the chief of staff. It starts a coordinator thread for the task through the daemon. The coordinator asks a specialist when it needs one, then splits the work into worker threads, one branch and one PR each. Workers sleep once their PR is open. The daemon follows GitHub and wakes a worker when CI fails or a reviewer comments. Each worker reports to its coordinator, and the chief tells you when a PR is ready. You decide the merge.

Under the hood:

```
 owner ───► fleet command ─────────┐
 sessions ► fleet command ─────────┤
                                   ▼
                fleet-daemon (launchd) ──► fleet.sqlite
                                   │
                                   │  herdr, git, gh, harnesses
                   ┌───────────────┴───────────────┐
                   ▼                               ▼
             pane sessions                  one-shot sessions
   interlocutor, threads, discussions    ticks, asks, reviews
```

The configuration lives in `~/.config/fleet/`: `fleet.toml`, one file per agent, one per project. [How fleet works](docs/concepts.md) explains each piece.

Optional source routing runs in the daemon. The watchdog runs separately and
reads Fleet state without migrating it. Acting Ahead uses a native executor and
private Git candidates, separate from pane threads.

## Prerequisites

- A Mac, Apple silicon or Intel.
- herdr 0.9.0 or later, and git (`xcode-select --install`).
- At least one harness, logged in: Claude Code, Codex or Pi.
- `gh`, logged in, for threads to follow their PRs.

A stable Rust toolchain ([rustup](https://rustup.rs)): each Mac builds `main` from source, unless a prebuilt `dist` binary matches your checkout ([Operations](docs/operations.md#prebuilt-from-the-dist-branch)).

## Quick start

1. Install the plugin:

   ```sh
   herdr plugin install Tonours/fleet --ref main --yes
   ```

2. Run setup. It writes a starter `~/.config/fleet/fleet.toml`, adds two agents when Claude Code is found and no agent exists, then starts the daemon:

   ```sh
   herdr plugin action invoke fleet-setup --plugin fleet
   ```

3. Check the paths in `fleet.toml`, then bind the jump key in herdr's `config.toml` ([Install](docs/install.md#5-wire-herdr)).
4. Put `fleet` on your `PATH`:

   ```sh
   export PATH="$HOME/Library/Application Support/fleet/bin:$PATH"
   ```

5. Check: `fleet status` answers. With `agents/chief-of-staff.md` configured, the interlocutor waits in `fleet:chief-of-staff`. For a Codex-only or Pi-only setup, create that agent yourself ([Configuration](docs/configuration.md#agents)).

[Install](docs/install.md) has every step, including how to work on a linked checkout.

## Usage

Talk to the interlocutor in `fleet:chief-of-staff`. Decide from the CLI: `fleet topo` lists what needs you and the command for each, and `fleet control` lets you decide from a cockpit. Jump to what needs you with `prefix+alt+j`.

Common commands, from a terminal outside fleet panes:

| Command | Does |
| --- | --- |
| `fleet status` | Shows the daemon's state. |
| `fleet context [<project>]` | Prints the fleet state as JSON: questions, proposals, threads, agents. |
| `fleet topo [<topic>]` | Prints the board's grouped status, then, without a topic, what needs you with the command to decide each; a topic filters by ticket, title, slug or project. |
| `fleet control [--once]` | Opens the cockpit: what needs you, threads, PRs, loops, activity and the log in six tabs. `--once` prints one picture as text. |
| `fleet thread start <project> --slug <slug> --task <text>` | Starts a thread in its own worktree and pane. |
| `fleet thread resolve <project>/<slug>` | Ends a thread and cleans up its worktree (an id or a bare slug works too). |
| `fleet followup add --text <text> --at 2h` | Sets a reminder that comes back to the chief as a question; `--on checks` or `--on resolved` with `--thread` waits on a thread instead. |
| `fleet thread follow <thread> --source slack --key <channel>:<root-ts>` | Sends your replies in that Slack conversation to the thread. |
| `fleet thread handback <thread> --source slack --key <channel>:<root-ts>` | Stops that subscription, including an implicit Slack link. |
| `fleet thread steer <thread> --request 'Use the existing parser'` | Gives a thread a new direction from your owner terminal. |
| `fleet review <pr-url>` | Asks for a review of one PR, through the one review route. |
| `fleet metrics [--since 7d]` | Prints the loop metrics over a window, as JSON. |
| `fleet context --thread <thread>` | Shows the thread's source links, recipient asks and session references. |
| `fleet run --thread <thread> [--resource <name>] -- <command> [args...]` | From the owner's terminal outside Fleet panes: runs a long command for a thread and wakes it with the exit code and the end of the log. With `--resource`, jobs naming the same resource run one at a time. |
| `fleet job stop <job-id>` | Stops a job you control and sends its completion wake. |
| `fleet watchdog --once` | Runs one observation sweep when the watchdog is configured. |
| `fleet ahead show <shadow-id>` | Shows a shadow candidate, its exact SHA and a bounded diff. |
| `fleet approve <proposal-id>` | Approves a proposal. The interlocutor does the same. |
| `fleet answer-question <question-id> --key <key>` | Answers a question. |
| `fleet pause`, `fleet resume` | Kill switch: nothing new starts while paused. |
| `fleet fresh [<agent>]` | Rotates the interlocutor's exchange now, or the named specialist's. |
| `fleet config put <file> --from <path>` | Changes a configuration file, checked first. |

[CLI reference](docs/cli.md) lists every command and who may call it.

## Documentation

| Page | Covers |
| --- | --- |
| [How fleet works](docs/concepts.md) | The daemon, sessions, agents, threads, proposals. |
| [Install](docs/install.md) | Install, update, remove. |
| [Configuration](docs/configuration.md) | `fleet.toml`, agents, projects, safe changes. |
| [The board](docs/board.md) | What needs you, deciding from the CLI, interruptions, the brief. |
| [The control cockpit](docs/control.md) | `fleet control`: read and decide in one terminal view. |
| [The interlocutor](docs/interlocutor.md) | The exchange and its rotation. |
| [Threads and discussions](docs/threads.md) | Workers, PRs, sleep, wakes, rotation, resolution. |
| [Agents](docs/agents.md) | Ticks, asks, effects, PR reviews. |
| [Linear intake](docs/linear.md) | Assigned tickets to ready PRs. |
| [Slack](docs/slack.md) | What needs you in a Slack DM, mentions, reviews and investigations. |
| [Automations](docs/automations.md) | Rules that press a Slack DM button for you: fix threads on PR feedback or red checks, relaunches. |
| [Source routing, watchdog and Acting Ahead](docs/superagent.md) | Follow conversations, steer work, choose source policies, observe progress and inspect private correction candidates. |
| [Daily improvement](docs/daily-improvement.md) | The daily improvement job and its weekly decision audit. |
| [Operations](docs/operations.md) | Service, plugin, binaries, housekeeping. |
| [CLI reference](docs/cli.md) | Every command. |
| [Socket protocol](docs/protocol.md) | The daemon's versioned local JSON interface. |
| [herdr-core](docs/hc.md) | Run panes on herdr-core instead of herdr. |
| [Development](docs/development.md) | Build, test, release. |

The glossary is [`CONTEXT.md`](CONTEXT.md), and the decisions are in [`docs/adr/`](docs/adr/). LLM sessions use the [`fleet` skill](skills/fleet/SKILL.md).

## Development

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

You need macOS, a stable Rust toolchain and node 24. See [Development](docs/development.md).

## License

[MIT](LICENSE)
