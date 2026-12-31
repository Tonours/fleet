<p align="center">
  <img src="assets/brand/fleet-logo.png" alt="fleet logo: a lowercase f and an underscore on an apricot square" width="128">
</p>

# fleet

**Run several coding agents at once without holding them all in your head.**

- **One conversation.** You talk to the chief of staff, whatever the number of agents and projects. It starts the others for you.
- **One list.** What needs you is in one place, with how to decide it.
- **Few interruptions.** Agents settle what they can between them. fleet follows each PR and wakes its agent when there is work. You decide the rest, and you merge.

fleet is a daemon for your Mac or your Linux machine. It runs Claude Code, Codex or Pi through [herdr](https://herdr.dev), on demand or on a schedule.

> [!NOTE]
> A personal tool, in daily use on its author's Macs. It runs on macOS, and on Linux with systemd. No external effect tool is built in: agents propose memory, project and configuration changes inside fleet.

<p align="center">
  <img src="assets/fleet-loop.gif" alt="Animated diagram: you ask the chief, which starts a coordinator; the coordinator can ask a specialist and starts two workers; each worker opens a PR and sleeps; a check fails, fleet wakes that worker and it fixes the PR; both PRs are ready, and you merge." width="100%">
</p>

1. **You ask** the chief of staff in plain words. It runs the `fleet` commands for you.
2. **It starts a coordinator**, a thread that splits the task into workers and can ask a specialist. One worker, one branch, one git worktree, one PR.
3. **Each worker opens its PR and sleeps.** A sleeping thread has no session and uses no tokens.
4. **fleet wakes it** when checks fail, a trusted reviewer comments or you answer its question.
5. **You merge.** A thread never merges its own PR. Only a [generalist](docs/agents.md#generalist) agent, if you add one, may merge small PRs on its repos.

The chief and the coordinators answer what fleet, its memory, Linear, GitHub and the code can settle. Only the rest reaches you. Only a thread's own branch and its PR leave the machine without a decision.

## Install

| You want | Where | Follow |
| --- | --- | --- |
| fleet itself: the daemon and the `fleet` command | macOS or Linux | [Quick start](#quick-start), below |
| fleet with the herdr app, without the herdr terminal app | macOS or Linux | [Install without herdr](docs/install.md#install-without-herdr) |
| The window, Fleet Desktop (optional) | macOS or Linux | [Install Fleet Desktop](#install-fleet-desktop), below |

### Prerequisites

- A Mac, Apple silicon or Intel. Or a Linux machine, x86-64 or ARM64 (not tested), with systemd and a kernel 6.5 or later ([what Linux needs](docs/install.md#on-linux-first)).
- [herdr](https://herdr.dev) 0.9.0 or later (or `herdr-core` with the herdr desktop app), and git (`xcode-select --install` on a Mac).
- At least one harness, logged in: Claude Code, Codex or Pi.
- `gh`, logged in, for threads to follow their PRs.
- A stable Rust toolchain ([rustup](https://rustup.rs)), to build `main` from source. On a Mac you can skip it when a [prebuilt binary](docs/operations.md#prebuilt-from-the-dist-branch) matches your checkout.

### Quick start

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
   export PATH="$HOME/Library/Application Support/fleet/bin:$PATH"  # macOS
   export PATH="$HOME/.local/share/fleet/bin:$PATH"                 # Linux
   ```

5. Check: `fleet status` answers. With `agents/chief-of-staff.md` configured, the chief of staff waits in `fleet:chief-of-staff`: tell it what you need. For a Codex-only or Pi-only setup, create that agent yourself ([Configuration](docs/configuration.md#agents)).

6. Register a project, then start a thread in it: [your first thread](docs/install.md#8-start-a-first-thread).

[Install](docs/install.md) has every step, including [installing with `herdr-core` only](docs/install.md#install-without-herdr) and working on a linked checkout. [Update](docs/install.md#update) has the command for each kind of install.

### Install Fleet Desktop

Fleet Desktop is an optional window on a running daemon. Download it from the [latest release](https://github.com/Tonours/fleet/releases/latest):

| System | File |
| --- | --- |
| macOS 13.3 or later, Apple silicon | [`fleet-desktop-macos-arm64.zip`](https://github.com/Tonours/fleet/releases/latest/download/fleet-desktop-macos-arm64.zip) |
| Ubuntu 24.04 or later, Debian 13 or later (x86-64) | [`fleet-desktop-linux-amd64.deb`](https://github.com/Tonours/fleet/releases/latest/download/fleet-desktop-linux-amd64.deb) |
| Another Linux distribution with glibc 2.39 or later (x86-64), such as Arch or Fedora | [`fleet-desktop-linux-amd64.tar.gz`](https://github.com/Tonours/fleet/releases/latest/download/fleet-desktop-linux-amd64.tar.gz) |

On a Mac, from a terminal:

```sh
curl -fLO https://github.com/Tonours/fleet/releases/latest/download/fleet-desktop-macos-arm64.zip
ditto -x -k fleet-desktop-macos-arm64.zip /Applications
open "/Applications/Fleet Desktop.app"
```

On Linux, the window reads the daemon of the machine or a Mac over SSH. The app is not notarized by Apple, so macOS blocks a copy downloaded with a browser until you allow it. [Install Fleet Desktop](docs/install.md#fleet-desktop) covers that, Linux, updates and Intel Macs.

## Every day

**You talk, the chief runs the commands.** Write to the chief of staff in plain words, in the `fleet:chief-of-staff` workspace. It knows the `fleet` CLI from its contract and, on Claude Code and Pi, from its [skill](skills/fleet/SKILL.md), so you have no command to learn. `prefix+alt+j` jumps to what needs you.

| You say | The chief runs |
| --- | --- |
| "What needs me?" | `fleet topo` |
| "Start a thread on `api`: the login page times out." | `fleet thread start` |
| "Where is the login thread?" | `fleet context` |
| "On its question, go with option a." | `fleet answer-question` |
| "Approve that proposal." | `fleet approve` |
| "Review this PR: `<pr-url>`." By default it [only comments](docs/agents.md#pr-reviews) on the PR. | `fleet review` |
| "The login thread is done, clean it up." | `fleet thread resolve` |
| "Pause everything." Then "Resume." | `fleet pause`, `fleet resume` |

### In a window

Fleet Desktop is an optional window on the same daemon. Its interface is in French.

<p align="center">
  <img src="assets/docs/desktop-tour.gif" alt="Animated tour of Fleet Desktop: the Fleet space lists what needs you first, and you answer a question there; Mes PR shows each of your pull requests with its checks and reviews; from there you ask for a review, reread the message and send it to Slack." width="100%">
</p>

| Space | Key | What you do there |
| --- | --- | --- |
| **Aujourd’hui** | `0` | See what waits for you, sorted by what you do of it, and what goes on without you. |
| **Fleet** | `1` | Answer what waits for you, see what changed, talk to the chief. |
| **Mes PR** | `2` | See which of your PRs can move and what blocks the others. |
| **Reviews** | `3` | Handle the PRs that colleagues sent you. |

**Aujourd’hui** comes first along the top, then each work that you open. The other spaces are under **Autres vues**. With [orders](docs/factory.md), **Usine** takes `2`: **Mes PR** has `3` and **Reviews** `4`.

[Install it](#install-fleet-desktop) from the latest release. [Fleet Desktop](docs/desktop.md) is its guide, with a demo on synthetic data that runs without fleet installed.

### By hand

You can also look and decide without the chief (run CLI commands from a terminal outside fleet panes):

| I want to | Open |
| --- | --- |
| Decide from the herdr desktop app | [The Spaces list and Fleet window](docs/hc.md#the-herdr-app-mod) |
| Decide from a live cockpit | `fleet control` |
| See what needs me, with the command for each item | `fleet topo` |
| Follow what happens | `fleet logs` |

Some answers stay yours alone, such as the go on a [plan](docs/threads.md#the-plan-gate) (reminded once after 2 h), and a [daily token alert](docs/threads.md#token-alert) flags runaway threads without stopping them. The [CLI reference](docs/cli.md) lists every command and who may call it.

## Turn on more

All off by default.

| Feature | What it adds |
| --- | --- |
| [Linear intake](docs/linear.md) | Takes the tickets assigned to you to a ready PR. Shadow mode first; in live mode each start waits for your approval. |
| [Slack](docs/slack.md) | What needs you lands in a DM. Answer, approve and start threads from your phone, or mention `@fleet` in a channel to ask, investigate or [fix a bug](docs/slack.md#commands-in-a-mention). React :eyes: to a PR announcement to review it and follow findings until a review is clean or you approve; a colleague whose feedback is fixed is told. |
| [PR reviews](docs/agents.md) | Reviews the PRs awaiting yours and saves a local report. |
| [Automations](docs/automations.md) | Rules that press a Slack DM button for you. |
| [Source routing](docs/superagent.md) | Sends Slack, GitHub or Linear events to the threads that follow them. |
| [Watchdog](docs/superagent.md) | Flags work that appears stuck; `setup` installs its launchd job when enabled. |
| [Acting Ahead](docs/superagent.md) | Prepares a private fix for a failed workflow or a labelled issue. You inspect it, publish a draft PR, or settle an unknown publication from GitHub. |
| [Daily improvement](docs/daily-improvement.md) | Proposes at most three improvements a day. |

From a message to a PR. This needs Slack and a project whose Linear team is in live mode. The message below names no ticket and no repo, so it also needs the `linear-ticket-create` skill and `[slack] investigate_project` or `review_project` ([what `fix` needs](docs/slack.md#fix)):

<p align="center">
  <img src="assets/docs/slack-fix.gif" alt="Animated diagram: you write @fleet fix empty export in a Slack channel; fleet creates a Linear ticket and links it in the thread; a worker opens a PR; the PR is ready, and you merge." width="100%">
</p>

## How it is built

One daemon holds the state. Sessions are disposable.

<p align="center">
  <img src="assets/docs/architecture.gif" alt="Animated diagram: the chief, Fleet Desktop, Slack, herdr and the terminal all reach one fleet daemon; it keeps its state in SQLite and runs threads, agents and reviews; sessions stop and start again while the state stays." width="100%">
</p>

- **The daemon** runs under launchd. It alone writes the SQLite database and drives herdr, git, `gh` and the harnesses.
- **Pane sessions** stay open while they work: the chief, threads and discussions.
- **One-shot sessions** end with their answer: ticks, asks and reviews.

The configuration lives in `~/.config/fleet/`: `fleet.toml`, one file per agent, one per project. The docs call the chief of staff the *interlocutor*. [How fleet works](docs/concepts.md) explains each piece.

## Documentation

| Page | Covers |
| --- | --- |
| [How fleet works](docs/concepts.md) | The daemon, sessions, agents, threads, proposals. |
| [Install](docs/install.md) | Install, update, remove. |
| [Configuration](docs/configuration.md) | `fleet.toml`, agents, projects, safe changes. |
| [The board](docs/board.md) | What needs you, deciding from the CLI, interruptions, the brief. |
| [Fleet Desktop](docs/desktop.md) | The window: its spaces, decisions, PRs, reviews and the demo. |
| [The control cockpit](docs/control.md) | `fleet control`: read and decide in one terminal view. |
| [The interlocutor](docs/interlocutor.md) | The exchange and its rotation. |
| [Threads and discussions](docs/threads.md) | Workers, queues, PRs, sleep, wakes, rotation, token alerts, resolution. |
| [Agents](docs/agents.md) | Ticks, asks, effects, PR reviews. |
| [Linear intake](docs/linear.md) | Assigned tickets to ready PRs. |
| [Slack](docs/slack.md) | What needs you in a Slack DM, mentions, reviews from :eyes: with follow-up, fixed notices and investigations. |
| [Automations](docs/automations.md) | Rules that press a Slack DM button for you: fix threads on PR feedback or red checks, relaunches. |
| [Source routing, watchdog and Acting Ahead](docs/superagent.md) | Follow conversations, steer work, choose source policies, observe progress and inspect private correction candidates. |
| [Daily improvement](docs/daily-improvement.md) | The daily improvement job and its weekly decision audit. |
| [Operations](docs/operations.md) | Service, plugin, binaries, housekeeping. |
| [CLI reference](docs/cli.md) | Every command. |
| [Socket protocol](docs/protocol.md) | The daemon's versioned local JSON interface. |
| [herdr-core](docs/hc.md) | Run panes on herdr-core (`hc`) instead of herdr, and decide from the herdr desktop app. |
| [Output compression](docs/context-compression.md) | Read large logs and JSON for fewer tokens. |
| [Speed](docs/performance.md) | Six timings to compare two versions of fleet. |
| [Development](docs/development.md) | Build, test, release. |

The glossary is [`CONTEXT.md`](CONTEXT.md), and the decisions are in [`docs/adr/`](docs/adr/) (see [ADR 0042](docs/adr/0042-fleet-keeps-what-the-harnesses-do-not-give.md) for what fleet keeps alongside harness-native features). LLM sessions use the [`fleet` skill](skills/fleet/SKILL.md).

## Development

```sh
sh scripts/check.sh
```

You need a stable Rust toolchain, Node 24 and jq, on macOS 14 or later or on Linux. See [Development](docs/development.md).

## License

[MIT](LICENSE)
