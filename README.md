<p align="center">
  <img src="assets/brand/fleet-logo.png" alt="fleet logo: a lowercase f and an underscore on an apricot square" width="128">
</p>

# fleet

**Run several coding agents at once without holding them all in your head.**

- **One conversation.** You talk to the chief of staff, whatever the number of agents and projects. It starts the others for you.
- **One list.** What needs you is in one place, with how to decide it.
- **Few interruptions.** Agents settle what they can between them. fleet follows each PR and wakes its agent when there is work. You decide the rest, and you merge.

fleet is a daemon for your Mac. It runs Claude Code, Codex or Pi through [herdr](https://herdr.dev), on demand or on a schedule.

> [!NOTE]
> A personal tool, in daily use on its author's Macs. macOS only. No external effect tool is built in: agents propose memory, project and configuration changes inside fleet.

<p align="center">
  <img src="assets/fleet-loop.gif" alt="Animated diagram: you ask the chief, which starts a coordinator; the coordinator can ask a specialist and starts two workers; each worker opens a PR and sleeps; a check fails, fleet wakes that worker and it fixes the PR; both PRs are ready, and you merge." width="100%">
</p>

1. **You ask** the chief of staff in plain words. It runs the `fleet` commands for you.
2. **It starts a coordinator**, a thread that splits the task into workers and can ask a specialist. One worker, one branch, one git worktree, one PR.
3. **Each worker opens its PR and sleeps.** A sleeping thread has no session and uses no tokens.
4. **fleet wakes it** when checks fail, a trusted reviewer comments or you answer its question.
5. **You merge.** A thread never merges its own PR. Only a [generalist](docs/agents.md#generalist) agent, if you add one, may merge small PRs on its repos.

The chief and the coordinators answer what fleet, its memory, Linear, GitHub and the code can settle. Only the rest reaches you. Only a thread's own branch and its PR leave the machine without a decision.

## Prerequisites

- A Mac, Apple silicon or Intel.
- [herdr](https://herdr.dev) 0.9.0 or later (or `herdr-core` with the herdr desktop app), and git (`xcode-select --install`).
- At least one harness, logged in: Claude Code, Codex or Pi.
- `gh`, logged in, for threads to follow their PRs.
- A stable Rust toolchain ([rustup](https://rustup.rs)): each Mac builds `main` from source, unless a prebuilt `dist` binary matches your checkout ([Operations](docs/operations.md#prebuilt-from-the-dist-branch)).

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

5. Check: `fleet status` answers. With `agents/chief-of-staff.md` configured, the chief of staff waits in `fleet:chief-of-staff`: tell it what you need. For a Codex-only or Pi-only setup, create that agent yourself ([Configuration](docs/configuration.md#agents)).

[Install](docs/install.md) has every step, including [installing with `herdr-core` only](docs/install.md#install-without-herdr) and working on a linked checkout.

## Every day

**You talk, the chief runs the commands.** Write to the chief of staff in plain words, in the `fleet:chief-of-staff` workspace. It knows the `fleet` CLI from its contract and, on Claude Code and Pi, from its [skill](skills/fleet/SKILL.md), so you have no command to learn. `prefix+alt+j` jumps to what needs you.

| You say | The chief runs |
| --- | --- |
| "What needs me?" | `fleet topo` |
| "Start a thread on `api`: the login page times out." | `fleet thread start` |
| "Where is the login thread?" | `fleet context` |
| "On its question, go with option a." | `fleet answer-question` |
| "Approve that proposal." | `fleet approve` |
| "Review this PR: `<pr-url>`." It posts its findings on GitHub as comments and never approves the PR. | `fleet review` |
| "The login thread is done, clean it up." | `fleet thread resolve` |
| "Pause everything." Then "Resume." | `fleet pause`, `fleet resume` |

### By hand

You can also look and decide without the chief (run CLI commands from a terminal outside fleet panes):

| I want to | Open |
| --- | --- |
| Rehearse Fleet Desktop on isolated data | [Window and recovery checklist](docs/desktop-rehearsal.md) |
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
| [Slack](docs/slack.md) | What needs you lands in a DM. Answer, approve and start threads from your phone, or mention `@fleet` in a channel. React :eyes: to a PR announcement to review it and follow findings until a review is clean or you approve; a colleague whose feedback is fixed is told. |
| [PR reviews](docs/agents.md) | Reviews the PRs awaiting yours and saves a local report. |
| [Automations](docs/automations.md) | Rules that press a Slack DM button for you. |
| [Source routing](docs/superagent.md) | Sends Slack, GitHub or Linear events to the threads that follow them. |
| [Watchdog](docs/superagent.md) | Flags work that appears stuck; `setup` installs its launchd job when enabled. |
| [Acting Ahead](docs/superagent.md) | Prepares a private fix for a failed workflow or a labelled issue. You inspect it, publish a draft PR, or settle an unknown publication from GitHub. |
| [Daily improvement](docs/daily-improvement.md) | Proposes at most three improvements a day. |

## How it is built

One daemon holds the state. Sessions are disposable.

```
 you ─► chief ─► fleet command ────┐
 threads, agents ► fleet command ──┤
                                   ▼
                fleet-daemon (launchd) ──► fleet.sqlite
                                   │
                                   │  herdr, git, gh, harnesses
                   ┌───────────────┴───────────────┐
                   ▼                               ▼
             pane sessions                  one-shot sessions
   interlocutor, threads, discussions    ticks, asks, reviews
```

The configuration lives in `~/.config/fleet/`: `fleet.toml`, one file per agent, one per project. The docs call the chief of staff the *interlocutor*. [How fleet works](docs/concepts.md) explains each piece.

## Documentation

| Page | Covers |
| --- | --- |
| [How fleet works](docs/concepts.md) | The daemon, sessions, agents, threads, proposals. |
| [Install](docs/install.md) | Install, update, remove. |
| [Configuration](docs/configuration.md) | `fleet.toml`, agents, projects, safe changes. |
| [The board](docs/board.md) | What needs you, deciding from the CLI, interruptions, the brief. |
| [Fleet desktop](docs/desktop.md) | Follow missions, talk to Fleet and try the offline demo. |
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
| [Development](docs/development.md) | Build, test, release. |

The glossary is [`CONTEXT.md`](CONTEXT.md), and the decisions are in [`docs/adr/`](docs/adr/) (see [ADR 0042](docs/adr/0042-fleet-keeps-what-the-harnesses-do-not-give.md) for what fleet keeps alongside harness-native features). LLM sessions use the [`fleet` skill](skills/fleet/SKILL.md).

## Development

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

You need macOS, a stable Rust toolchain and node 24. See [Development](docs/development.md).

## License

[MIT](LICENSE)
