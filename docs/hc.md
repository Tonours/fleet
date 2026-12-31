# herdr-core

fleet runs its panes on herdr-core (`hc`) when `runtime = "hc"`, and on herdr by default. herdr-core is the terminal core split off the herdr TUI; the herdr desktop app is one of its clients.

```toml
timezone = "Europe/Paris"
runtime = "hc"

[binaries]
node = "/opt/homebrew/bin/node"
herdr = "/opt/homebrew/bin/herdr"
hc = "/opt/me/.local/bin/hc"
herdr-app = "/opt/me/.local/bin/herdr-app"
claude = "/opt/me/.local/bin/claude"
```

Then run `fleet restart`. fleet is tested with `hc` 0.1.0 to 0.1.17. A newer 0.1 patch still runs and logs one warning on stderr, because its output or flags may have changed. Any other series is refused: fleet will not start a pane on it.

## Connections

The daemon starts its `hc connect` children when it first needs them.

- **Reads** (`terminal.get`, `terminal.list`, `terminal.read`, `server.status`, `server.info`) share one child. They have a 10 s deadline including admission and transport, with at most 64 pending callers. Cancelling a caller leaves the other reads and partial reply frames intact. A read reset by another read's timeout is sent once more on the next connection, within its own deadline.
- **Writes** use up to four more, one for each terminal being written to: a terminal that is still printing delays only its own writes, unless more than four are written to at once and share a child. Writes to one terminal keep their order, and a timed-out write is never replayed. A `terminal.send` that waits keeps its own one-shot process.
- **Rest**: while an ask or a steer waits for a working agent, one `terminal.wait` in a one-shot process of its own ends when the agent stops working, and Fleet then types what waits. There is one per thread, none when nothing waits, and nothing reads the terminal meanwhile. It ends with the pause, the session or what it waits for, and lasts 30 minutes at most before the next sweep starts another. A wait that ends within a second is not started again before the next sweep. When it fails, the 10 s sweep delivers as before.
- **Failures**: a failed connection settles its pending reads and reaps the child before the next read can reconnect; daemon shutdown awaits that cleanup before closing storage. An EOF failure includes captured stderr and an exit status when already available.
- **Limits**: each `hc connect` child takes no new request once it has printed 16 MiB on stdout. Those already accepted can still finish, and the next request starts a new child. Errors keep a 16 KiB stderr tail and at most 4096 diagnostic characters shown.

## What changes

| On herdr | On hc |
| --- | --- |
| A workspace, its tabs and panes | Terminals that share a `fleet.workspace` label. A tab is one terminal. |
| Panes labelled `fleet:<id>` | Terminals named after the session, such as `fix-login`, so `hc ls` and `hc attach fix-login` show them. |
| Status read from the screen | Status the agent reports itself (OSC 7501). `error` counts as blocked. A shell back in front, or any program other than the one fleet started (`fleet.pid`), means the agent ended. |
| Sidebar tokens | Labels: `fleet.display`, `fleet.state`, `fleet.thread`, … Read them with `hc get <name>`. |
| Native Fleet notifications on macOS | The same Fleet sender, with the official icon and action/topic hierarchy. Until authorized, hc falls back to `osascript` and Herdr to its own sender. On Linux both use `/usr/bin/notify-send`, from libnotify 0.7.10 or later: an older one reports a banner nobody saw as shown. Without it, Herdr uses its own sender. |
| `jump` focuses the pane | `jump` focuses the terminal in the herdr app (`herdr-app do agent.focus`). Without `[binaries] herdr-app` it fails: `focus needs the herdr app`. |
| Workspaces and tabs in the herdr TUI | The herdr app shows each fleet workspace as a space and each terminal as a tab: fleet labels them `herdr.space=<workspace>` and `herdr.tab=fleet-<name>`. |

The pane proof is the same: the shell must lead its own process group and session and be born after the create call, and the agent must be a tracked descendant leading another foreground group.

## Harnesses

- Claude Code and Codex report OSC 7501. A thread waits up to 90 s for that first report, whatever its harness: on a loaded host Claude Code can take more than 30 s to send it. A command that leaves the shell and hands it back before any report, such as a wrapper that refuses, fails the start once the shell has stayed in front for 3 s: `agent <name> exited before it reported its status (OSC 7501)`, followed by the end of the screen. The [smoke test](development.md#herdr-smoke-test) passed with Claude Code 2.1.317 and codex-cli 0.166.0 on `hc` 0.1.17.
- Pi reports it from 1.1.0, once the terminal answers its support query, as hc does. With Pi 1.5.0 on `hc` 0.1.17 the smoke test passed start, prompt, read, and pause and resume while working; update to 1.5.0 or later, which stops writing shell prompt markers (OSC 133) in its `regular` TUI mode. An older Pi, or one with `PI_PROGRAM_STATUS=0`, fails to start: `agent <name> did not start: no status report (OSC 7501) within <n> ms`.

## Caveats

- Terminals inherit the core's environment. A core started from inside a Claude Code session passes its `CLAUDE_CODE_*` variables to every agent. Start the core from a plain terminal or from the app.
- A login zsh runs macOS `path_helper`, which moves system folders before the `PATH` fleet gives the pane. That is how herdr panes behave too.
- `hc send` waits for a person to stop typing in that terminal for 3 s before it types a prompt or a key.
- Any `hc` call starts the core when it is not running, so fleet never reports `herdr server is not running` on hc.
- A shell startup file that `exec`s a wrapper with its own terminal hides the agent from hc, and the start fails with `the agent does not run inside the pane shell`. cursor-agent's shell integration does it (`exec agent record`) unless `CURSOR_RECORD_SESSION` or `SSH_CONNECTION` is set. herdr panes opened over ssh inherit `SSH_CONNECTION`; hc terminals do not. Skip that line of your `.zshrc` when `HC_TERMINAL_ID` is set.
- fleet finds a session's terminal by its address (`t7`), whatever labels other terminals carry, and an agent by its `fleet.agent` label. Do not name a fleet agent like an address: an agent called `t7` is looked up as terminal `t7`. Once terminal `t7` is gone, `t7` goes back to the label lookup: a terminal labelled `fleet.agent=t7` answers for it. Only `hc label` and `hc run --label` set labels; Claude Code threads may run neither, while Codex and Pi threads run without tool denies (they can already `hc send` to any terminal).
- hc reads are plain text with the terminal's hard wraps: `hc read` has no unwrapped or ANSI form (0.1.17). The rotation's and the watchdog's screen snapshots get that text on hc.
- macOS does not show the environment of processes in hc terminals to `ps -E`. fleet does not read it; check a pane's variables from inside it.
- The app turns on core keep for the terminals it shows. After a core crash, a session's terminal comes back as a shell at the same address, and fleet reads that as the agent ended.
- Closing a fleet tab in the app ends its terminal and the agent in it, as closing a herdr pane does.
- The fleet mod names spaces after their workspace and tabs after their role (`coordinator`). Thread spaces are named `project/slug`, including discussions; agent spaces keep names like `chief-of-staff`. A thread space named `↳ project/slug` gets its plain name back, even when marked custom. Other custom names stay in place. Setting a name to `""` restores Fleet's name when a new mod instance opens. Herdr defaults to the first terminal's folder and the tab number.

## The herdr app mod

![Animated diagram: two threads wait on you and the bar counts their questions; it opens the window, you pick an option and the first thread goes on; the second question changes while you type, fleet refuses the old reply, you edit it and send it, and nothing waits any more.](../assets/docs/window.gif)

`fleet-service setup` (and every activation) copies `app/mods/fleet` into the app's home, `~/.config/herdr-app/mods/fleet` (or `$HERDR_APP_HOME`), when that folder exists. It writes `.fleet.json` beside it, with the `bin` folder of the running fleet and `FLEET_CONFIG_DIR`/`FLEET_DATA_DIR` when they are set. A `mods/fleet` folder without `.fleet.json` is yours, and setup leaves it.

The mod has three views: the spaces list, in place of the app's **Spaces** list, a bar that counts what waits on you, and a window where you answer. Its `mod.json` says `"place": "none"`, so the app docks nothing by itself. The app replaces its shipped layouts at each start, so clone `main` first:

```sh
herdr-app do layout.clone '{"name":"main","as":"fleet"}'
```

Then, in `~/.config/herdr-app/layouts/fleet.json`, swap the content of the `spaces` block, `{ "mod": "sheet-side", "props": { "part": "spaces" } }`, for:

```json
{ "mod": "fleet" }
```

A layout that still says `{ "mod": "fleet", "props": { "view": "spaces" } }` keeps working: the mod draws the spaces list for any `view` but `bar`.

The layout has no status row, so the **Spaces** heading carries the count: `3 à toi` in the blocked color, its tooltip the bar's text, a click opens the window. The bar is optional, a block of 28 px, for example in the `sidebar` column above `sidebar-footer`:

```json
{ "id": "fleet-bar", "type": "block", "content": { "mod": "fleet", "props": { "view": "bar" } }, "size": { "px": 28 } }
```

The bar reads `2 questions · 1 PR · 1 review`: the questions and proposals, the PRs flagged for you, the reviews requested from you, then `autre` for a trust need, an unknown effect, a blocked pane or a need the board left out. With nothing waiting it says how many threads are active. It says `fleet ≠ mod : format` when it cannot read this fleet's board format, `fleet illisible` when no board could be read, and adds `fleet pas à jour` when the last one is over 30 s old. A click opens the window.

The window opens from the bar, from **Fleet** in the command palette, or from a key you bind in `~/.config/herdr-app/keys.json` (setup leaves that file alone):

```json
{ "global": { "cmd-shift-f": "mod.open:fleet" } }
```

On Linux `ctrl-shift-f` is the app's terminal search, so pick another key. The window shows the bound key; the same key closes it, and so do Esc and its **✕**.

Its search field takes the keyboard when the window opens and on every press inside it, so typing filters the open tab at once: a case-insensitive part of the text a row shows (a thread's slug, `#<number>`, project, state or note; a PR's repo, number or title; the title and subject of what waits on you). The query stays when you switch tabs and goes when the window closes. Esc clears a query first, then closes the window.

A project under **Chantiers** shows while one of its threads matches, unfolded, with the counts of the whole project; a tab with no match says `Aucun résultat.`, and the `autres dans fleet topo` lines wait for an empty query. A reply field keeps its own text.

Each tab shows its total, before any search: `À toi (3)`, `PR (10)`, `Chantiers (4)`.

- **À toi**: questions, with their options and a reply field; proposals, with the exact arguments, **Approuver** and **Rejeter** (then a reason); your flagged PRs; the reviews requested from you (the 50 oldest); then everything else that waits, each with its command. A reply carries the `seen` token of the question as it read when you began to type, so Fleet refuses it if the question changed since; edit the reply to send it to the new text. A question or proposal the feed cannot show exactly has no button, only its command. A decision with several linked questions has no reply field here: answer it in [Fleet Desktop](desktop.md#decisions).
- **PR**: the reviews requested from you and your open PRs by next action, a red dot on those that wait on you. A click opens the PR.
- **Chantiers**: the live threads by project, folded at first. A click on a thread focuses its terminal, when a local one is live. A click on a sleeping thread wakes it with a `fleet thread steer` asking for its status, then focuses its terminal once it is live (`réveil…` meanwhile; after 90 s without one, the row says so). On hover, a row shows **Mettre en sleep** (a working thread with a local terminal: `fleet thread sleep`) and **Clore**, which asks **Terminé** or **Abandonné** before it runs `fleet thread resolve --reason done|abandoned`.

![Animated diagram: the threads tab lists three threads, one asleep; clicking the sleeping one shows that it is waking, then its terminal gets focus; hovering a row shows a moon to put it to sleep and a check that asks done or abandoned; Esc closes the window.](../assets/docs/thread-actions.gif)

Anything the board left out of a list is counted as `autres dans fleet topo`. A refused action shows its error on the item.

### The spaces list

The list groups the spaces as Fleet sees them:

- **Fleet**, for agents without a project (the chief of staff).
- Each project, in the order its spaces appear, with its threads only. One that failed or resolved is left out unless it needs you.
- **Other spaces**, folded by default, for project agents, spaces fleet did not label and spaces on other machines.

A space row shows its mark as the app draws it, a color dot or, with **Space marks: Letter** in Settings > Look, its first letter on a colored square. A thread row shows a branch icon and its slug (a custom name stays as is); while the board is fresh, it shows its PR number at the right and the hover tooltip adds the PR state. The oldest live labelled terminal of a space names it (an ended one when none is live).

The mark on the right, **●**, shows only on a row that needs you: a live terminal asks, its pane is blocked, or its PR is flagged for you. A group heading counts the rows that need you, folded or not. A click selects the space, a right click opens the app's space menu, and **+** creates one. Groups fold and stay folded.

On macOS, outside full screen, the app's **Search or run** field stays above the list, as in the shipped one. Under 160 px (the rail, 76 px on macOS and 44 px elsewhere) the sidebar draws one cell per space with its mark, folded groups shown, as the shipped list does.

The grouping is visual: the app's space order is unchanged, so dragging spaces stays in the shipped list. Every copy reads `fleet topo --json` every 5 s, sharing one read between copies, and names unnamed spaces and tabs after their Fleet labels.

When a proposal, an unknown effect or a trust need appears after the app's first read, the app toasts it once: the toast says to run `fleet topo` and to act with `fleet approve`, `reject` or `settle`, and gives each trust need its step, `cd <repo> && claude`, accepted once. With [coordinated silence](desktop.md#watches-and-silence) on, only a new unknown effect raises that toast. `pane.go` reaches the list (`"focusable": true`); of the bound keys it answers only `fleet.focus`.

Decisions are taken in the window, on the CLI ([`fleet control`](control.md), [`fleet topo`](cli.md), `fleet answer-question`, `fleet approve`, `fleet reject`, `fleet settle`) or in Slack. The window runs `answer-question`, `approve`, `reject`, `thread steer`, `thread sleep` and `thread resolve`; unknown effects, trust needs and blocked panes are settled on the CLI. Pause, resume, fresh chief, restart and update are `fleet pause`, `fleet resume`, `fleet fresh`, `fleet restart` and `fleet-service update`.

The icons come from [Lucide](https://lucide.dev) (ISC, `app/mods/fleet/LICENSE.icons`).

See [ADR 0023](adr/0023-herdr-core-is-a-second-pane-runtime.md) for the decision.
