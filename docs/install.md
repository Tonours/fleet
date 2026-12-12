# Install

You get the fleet daemon running under launchd and a starter configuration. The herdr plugin fetches or builds the binaries, then its `fleet: setup` action installs the service. With Claude Code available, setup also seeds the interlocutor in its herdr workspace.


## Optional Fleet Desktop window

Use the [source build and local demo](desktop.md#run) on Linux or macOS. The daemon still runs on macOS. This checkout builds the window separately from the service. Start with the simulated peer. Before connecting a real instance, follow the [staged rehearsal](desktop-rehearsal.md) and verify your previous control and alert routes.

### Build a desktop package

Use the [desktop prerequisites](desktop.md#run) on the target operating system. From the repository root, run

```sh
cd app/desktop
npm ci
npm run package
```

The build embeds the web assets and packages only the window. Keep the daemon and CLI on their own installation path. The probe remains available through `npm run probe`. CI builds the packages for inspection without uploading or installing them.

- On Linux, find the native Debian package under `src-tauri/target/release/bundle/deb/`. Inspect its dependencies with `dpkg-deb --info` before using it on a compatible system. Build on the oldest distribution you intend to support.
- On macOS, find `src-tauri/target/release/bundle/macos/Fleet Desktop.app`. The build signs it locally and checks the signature. Keep the separate Fleet notification helper in place. Public distribution still needs Developer ID signing and notarization.

For handoff, record the source revision, operating system and architecture. Archive the Mac app with `ditto -c -k --keepParent "Fleet Desktop.app" Fleet-Desktop.zip` from its bundle directory. Run `shasum -a 256` on each archive and compare the digest after transfer. To discard a test build, remove its package. Closing the window leaves the daemon running. Follow the [rollback procedure](desktop-rehearsal.md#return-to-the-previous-controls) before changing an active deployment.

## Prerequisites

- A Mac, Apple silicon or Intel.
- herdr 0.9.0 or later.
- The Xcode Command Line Tools, for git: `xcode-select --install`.
- At least one harness, already logged in: Claude Code, Codex or Pi.
- `gh`, logged in. It is optional, but without it threads do not follow their PRs and never sleep for them, so the `checks-failed` and `review-commented` wakes never fire. Only reviews by repository peers (owner, member or collaborator) and bots wake a worker; other feedback stays visible as an event.

The build first takes the binaries published on the `dist` branch (by `scripts/publish-dist.sh`), when they were built from your exact clean commit and run on your Mac. Otherwise it compiles from source, so install a stable Rust toolchain ([rustup](https://rustup.rs)). `FLEET_BUILD=source` forces the compile. GitHub Releases provide [Apple silicon archives](development.md#release) for manual download.

## 1. Install the plugin

On a Mac where you only run fleet:

```sh
herdr plugin install Tonours/fleet --ref main --yes
```

herdr clones fleet into its plugin folder, and the build puts the binaries in `<checkout>/bin/`. At setup, the plugin is copied into `<data dir>/app/<commit>` and the daemon runs that copy, because herdr deletes an installation once an update replaces it.

On the Mac where you work on fleet, link your checkout instead. The daemon and the CLI then run from the checkout itself:

```sh
sh plugin/fleet.sh build
herdr plugin link <checkout>
```

## 2. Run setup

Run the herdr action `fleet: setup`:

```sh
herdr plugin action invoke fleet-setup --plugin fleet
```

Without the plugin, run `bin/fleet-service setup` from the checkout, or see [Install without herdr](#install-without-herdr). Setup:

1. links the `fleet` skill into the Claude Code and Pi homes;
2. writes a starter `~/.config/fleet/fleet.toml` from what it finds on the Mac, when the file is missing;
3. writes the agents `chief-of-staff` and `pr-shepherd`, when no agent exists and Claude Code is found;
4. checks the configuration;
5. writes `~/Library/LaunchAgents/com.tonours.fleet.plist` and loads it, so the daemon starts now and at each login. When `[superagent.watchdog] enabled` is true it also installs the watchdog job `com.tonours.fleet.watchdog`.

The daily improvement job is separate: `fleet-service` neither installs nor updates it ([Daily improvement](daily-improvement.md)). It keeps your existing configuration and agent files. It refreshes the skill links and launchd plist. Each refusal is one line, shown as a herdr notification. [Operations](operations.md#the-service) has the details.

## 3. Review the configuration

Open `~/.config/fleet/fleet.toml` and check the paths. launchd gives the daemon no shell, so every binary is an absolute path.

> [!WARNING]
> If your shell moves a harness home (`CLAUDE_CONFIG_DIR`, `CODEX_HOME`, `PI_CODING_AGENT_DIR`), set the same folder under `[homes]`. Otherwise the daemon may use another login and transcript folder. Starts can block on authentication or fail.

Then write your agents and projects. If you use only Codex or Pi, setup creates no starter agents: add `agents/chief-of-staff.md` with your chosen harness to get the interlocutor. [Configuration](configuration.md) covers every key.

## 4. Let the harnesses run `fleet`

Sessions call the daemon through the `fleet` command, which the daemon puts first on their `PATH`. Each harness has to allow it:

- **Claude Code**: add `--allowedTools Bash(fleet:*)` to the harness `args`. The interlocutor uses a command-specific list that includes approvals without a permission prompt ([Configuration](configuration.md#the-interlocutors-harness)). Claude Code also asks once to trust each repository. The board lists the ones not trusted yet: run `claude` there once and trust the folder.
- **Codex and Pi**: allow whatever their sandbox needs to run a local command that reaches the socket. Neither is verified against a real harness.

## 5. Wire herdr

fleet never writes herdr's `config.toml`. Keep it in your dotfiles to share it between Macs. Add the key binding and the sidebar tokens:

```toml
[[keys.command]]
key = "prefix+alt+j"
type = "plugin_action"
command = "fleet.fleet-jump"
description = "fleet jump to what needs you"

[ui.sidebar.agents]
rows = [["terminal_title_stripped"], [{ token = "$fleet_state", rules = [{ starts_with = "needs you", fg = "#f38ba8", bold = true }] }]]
```

Then reload: `herdr server reload-config`.

- The other actions bind the same way: `fleet-pause`, `fleet-resume`, `fleet-fresh`, `fleet-restart`.
- `$fleet_project` and `$fleet_thread` are the other sidebar tokens.
- A `rows_by_agent` entry replaces `rows` for its agent. Add the fleet rows to the entry of each harness fleet runs (`claude`, `codex`, `pi`).

## 6. Put `fleet` on your `PATH`

The daemon writes `<data dir>/bin/fleet` at each start. Add it to your shell profile:

```sh
export PATH="$HOME/Library/Application Support/fleet/bin:$PATH"
```

Or run `bin/fleet <command>` from the checkout.

> [!WARNING]
> Run owner commands from a terminal outside fleet panes. Inside a fleet pane you are that session: owner commands are refused, and whatever you start there is killed when the session ends.

## 7. Check

- `fleet status` prints the daemon's pid and run.
- `fleet topo` prints the board, ending with what needs you.
- `fleet control` opens the [cockpit](control.md), a live view of what needs you.
- With `agents/chief-of-staff.md` configured, the interlocutor waits in the herdr workspace `fleet:chief-of-staff`.

## Troubleshooting

- **`fleet status` cannot reach the daemon**: read `~/Library/Logs/fleet/daemon.log`, which says why the configuration does not load.
- **The build asks for cargo**: no published binaries matched your commit. `dist` is published by hand, so install Rust ([rustup](https://rustup.rs)) and run `fleet: update` again.
- **A pane start ends `blocked`**: the harness shows a dialog, often Claude Code's folder trust prompt. Answer it in the pane.

[troubleshooting.md](../skills/fleet/references/troubleshooting.md) covers every refusal and failure.

## Update

Run the action `fleet: update`:

```sh
herdr plugin action invoke fleet-update --plugin fleet
```

It runs `herdr plugin update fleet --yes`, then activates the new version, which restarts the daemon on it. An update herdr reports as unchanged restarts nothing.

Each update fetches the published binaries or builds from source, as at install. CI runs Node tests, checks Rust formatting and checks that the Rust library compiles on Linux. A published GitHub release attaches the Apple silicon binaries. If the build fails, herdr keeps the installed version. Read the build error, fix the local requirement and retry.

A linked checkout updates by hand:

```sh
git pull --ff-only
sh plugin/fleet.sh build
fleet restart
```

Run setup again whenever the checkout moves: the launchd plist pins it.

## Install without herdr

On a Mac with the herdr app and herdr-core but no herdr TUI, `scripts/install` replaces the plugin. Install the app (`brew install --cask herdr-app`) and start it once so it sets up herdr-core. Setup looks for `hc` on your `PATH`, in `~/.local/bin` and in Homebrew; otherwise set `[binaries] hc` by hand. Then:

```sh
git clone https://github.com/Tonours/fleet.git "$HOME/Library/Application Support/fleet/source"
sh "$HOME/Library/Application Support/fleet/source/scripts/install"
```

The script builds that clone (`sh plugin/fleet.sh build`), then runs `bin/fleet-service setup`. Setup copies the clone into `<data dir>/app/<commit>` and the daemon runs that copy, as with the plugin, so a new build that does not start falls back to the previous copy, mod and skill links included. Without herdr, setup writes `runtime = "hc"` with `hc` and `herdr-app`, and installs the [app mod](hc.md#the-herdr-app-mod). `FLEET_DATA_DIR` moves the clone with the data folder, and `FLEET_REPO` and `FLEET_REF` pick another remote or branch for the first clone. `FLEET_SOURCE` points only this script at another clone: setup and `fleet-service update` manage `<data dir>/source` alone, so a clone elsewhere runs as a linked checkout, with no rollback copy, and update refuses it. To move an install, set `FLEET_DATA_DIR`.

`fleet-service update` runs the script again: it fast-forwards the clone, builds it, and runs setup, which restarts the daemon. A clone with local changes is refused, and so is a second install while one runs. When the build fails, the clone goes back to the commit it was on, unless it changed meanwhile: then it stays as it is. An install that was stopped leaves its lock; the next one takes it over once no process has that pid, and names the lock when it refuses. The script finds herdr on `PATH`, then in `~/.local/bin`, `~/bin`, `/opt/homebrew/bin` and `/usr/local/bin`.

The script refuses while herdr lists the fleet plugin, or when herdr cannot list its plugins: one Mac runs one fleet. Update the plugin with `fleet: update`, or remove it first.

## Remove

The action `fleet: remove service` (or `bin/fleet-service remove`) unloads the launchd agent and deletes its plist. The configuration and the data folder stay.

## Several Macs

Each Mac runs its own daemon, with its own configuration and data. Nothing is shared between them. On a Mac you drive remotely, set `[host] idle` so the brief sees your input on the laptop ([Configuration](configuration.md#owner-idle-on-a-remote-mac)).
