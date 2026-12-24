# Runtime, install and configuration

Herdr and hc, install and update, and the configuration files. Details: `docs/hc.md`, `docs/install.md` and `docs/configuration.md` in the fleet checkout.

## Herdr or hc

Read `runtime` in `fleet config show fleet.toml`; the default is Herdr.

With `runtime = "hc"`, herdr-core provides the terminals and the herdr app displays them:

- A session is a terminal named after it (`hc ls`, `hc get <name>`), labelled `fleet.*`. The app shows each fleet workspace as a space and each terminal as a tab.
- Its mod draws the spaces list, with a count on the **Spaces** heading, an optional bar and a window. In that window the owner searches the open tab, answers questions, decides proposals, and wakes, sleeps or resolves threads, through the same CLI verbs. The owner's whole board is `fleet topo` or the `fleet control` cockpit.
- `fleet jump` focuses the terminal in the app and fails with `focus needs the herdr app` without `[binaries] herdr-app`.
- Pi on hc needs Pi 1.5.0 or later; an older one fails with `no status report (OSC 7501)`.
- A repository Claude Code has not trusted needs `cd <repo> && claude` once, accepted by the owner. `fleet topo` lists it as `trust <project>: cd <repo> && claude, accept once`; the app's toast announces only the ones not yet recorded in its shared state.

## Install (owner)

- With the herdr TUI: `herdr plugin install Tonours/fleet --ref main --yes`, then the action `fleet: setup` (`herdr plugin action invoke fleet-setup --plugin fleet`).
- Without the herdr TUI (herdr app and herdr-core only): clone into `<data dir>/source` (`~/Library/Application Support/fleet/source`, `~/.local/share/fleet/source` on Linux), then `sh <clone>/scripts/install`. Setup writes `runtime = "hc"` and installs the app mod. The script refuses while herdr lists the fleet plugin: one machine runs one fleet.
- On a Mac, installs and updates take the `dist` binaries when they match your clean `HEAD`; otherwise, and always on Linux, they build from source, so keep a stable Rust toolchain (`FLEET_BUILD=source` forces the build).
- Setup links the `fleet` skill into the Claude Code and Pi homes, writes a starter `fleet.toml` and agents when missing, checks the configuration, loads the service `com.tonours.fleet` (a launchd agent, a systemd user unit on Linux) and installs `com.tonours.fleet.watchdog` when `[superagent.watchdog] enabled = true`.

## Update (owner)

- Plugin install: the action `fleet: update` (`herdr plugin action invoke fleet-update --plugin fleet`).
- Install without herdr: `fleet-service update`. A clone with local changes is refused; a failed build returns the clone to its commit.
- Linked checkout (the machine where fleet is developed): `git pull --ff-only`, `sh plugin/fleet.sh build`, `fleet restart`.
- Switching to hc ends the sessions open in herdr panes; later restarts keep the hc ones running.

## Configuration

`~/.config/fleet/` (`FLEET_CONFIG_DIR`) holds `fleet.toml`, `agents/<name>.md`, `projects/<slug>.md` and the owner's `automations/<name>.md` (rules that run a Slack DM button on an owner event; only the owner writes them). Hidden entries, folders and non-`.md` files inside `agents/`, `projects/` and `automations/` are skipped (non-hidden ones logged once); an unparseable `.md` file or a `.MD` name still refuses the load.

- `[profiles]`: named harness kind, model, effort and args, used by `--profile`, relays and `followUpProfile`.
- `[relay] adversaries`: the profiles a relay may run as its plan adversary, in order.
- `[reviews] agent = "<name>"`: fleet's own local reviews of the PRs awaiting the owner's.
- `[alerts] thread_tokens_per_day`: daily fresh-token threshold per active thread (default 5 000 000; `0` turns it off). Alerts once per local day and never throttles the thread.
- `[slack] owner = "U…"`: turns on Slack; `agent = true` also needs the app changes in `docs/slack.md`.
- Project keys worth knowing: `canAsk`, `setup`, `threadHarness` (never put a model there: it would reach the workers too), `relay: { planProfile, implementProfile, go: auto|owner }` (relay by default), `followUpProfile` (cheaper profile for PR follow-up wakes and fix threads started from a PR event), `queue` (default queue for plain starts without `--queue` or `--pr`).

`fleet config put|remove` validates and reloads compatible project changes in the running daemon; agent and service changes restart it. After a hand edit, `fleet restart` validates and applies it. The daemon log is `~/Library/Logs/fleet/daemon.log`, `~/.local/state/fleet/daemon.log` on Linux.
