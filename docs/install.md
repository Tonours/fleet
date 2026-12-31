# Install

This page takes a Mac or a Linux machine from nothing to a first running thread. You install the herdr plugin, which fetches or builds the binaries. Its setup action then writes a starter configuration and runs the daemon as a service: a launchd agent on macOS, a systemd user unit on Linux.

| You have or want | Follow |
| --- | --- |
| herdr on this machine | Steps 1 to 8 |
| The herdr app, without the herdr terminal app | [Install without herdr](#install-without-herdr) in place of steps 1 and 2, then steps 3 to 8 without step 5 |
| The optional window, on macOS or Linux | [Fleet Desktop](#fleet-desktop) |
| A machine that already runs fleet | [Update](#update), for each kind of install |

## Prerequisites

- A Mac, Apple silicon or Intel, or a Linux machine ([below](#on-linux-first)).
- herdr 0.9.0 or later.
- git. On a Mac it comes with the Xcode Command Line Tools: `xcode-select --install`.
- At least one harness, already logged in: Claude Code, Codex or Pi.
- `gh`, logged in. It is optional, but without it threads do not follow their PRs and never sleep for them, so the `checks-failed` and `review-commented` wakes never fire.
- A stable Rust toolchain ([rustup](https://rustup.rs)), unless published binaries match your version. The build first tries the `dist` branch, whose binaries must come from your exact clean commit and run on your Mac. Otherwise, and always on Linux, it compiles from source. `FLEET_BUILD=source` forces the compile ([Operations](operations.md#prebuilt-from-the-dist-branch)).

Each GitHub release also carries the five binaries for Apple silicon and for Linux x86-64, for [manual use](development.md#release). The plugin does not read them.

### On Linux first

- A user session run by systemd, or setup refuses, and a kernel 6.5 or later, or the daemon does not start. x86-64, or ARM64, which is built from source and not tested by the CI.
- To build: a C compiler, `pkg-config` and OpenSSL's development files (`sudo apt install build-essential pkg-config libssl-dev` on Debian and Ubuntu, `sudo pacman -S base-devel openssl` on Arch).
- `secret-tool` (`libsecret-tools` on Debian and Ubuntu, `libsecret` on Arch) and a running keyring, for the Linear key, the Slack tokens and the Firebase key.
- `notify-send` (`libnotify-bin` on Debian and Ubuntu, `libnotify` on Arch) and a notification server, for the alerts.
- `/usr/bin/bwrap`, from `bubblewrap`, for [Acting Ahead](superagent.md#acting-ahead) only.

The daemon stops when your last session closes, unless your user lingers. To keep it running without a login, and to start it at boot, run this once:

```sh
loginctl enable-linger
```

## 1. Install the plugin

On a machine where you only run fleet:

```sh
herdr plugin install Tonours/fleet --ref main --yes
```

herdr clones fleet into its plugin folder, and the build puts the binaries in `<checkout>/bin/`. At setup, the plugin is copied into `<data dir>/app/<commit>` and the daemon runs that copy, because herdr deletes an installation once an update replaces it.

On the machine where you work on fleet, link your checkout instead. The daemon and the CLI then run from the checkout itself:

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
2. writes a starter `~/.config/fleet/fleet.toml` from what it finds on the machine, when the file is missing;
3. writes the agents `chief-of-staff` and `pr-shepherd`, when no agent exists and Claude Code is found;
4. checks the configuration;
5. writes the service and loads it, so the daemon starts now and at each login: `~/Library/LaunchAgents/com.tonours.fleet.plist` on macOS, `~/.config/systemd/user/com.tonours.fleet.service` on Linux. When `[superagent.watchdog] enabled` is true it also installs the watchdog job `com.tonours.fleet.watchdog`.

Setup keeps an existing configuration and existing agent files. It refreshes the skill links and the service file each time. Each refusal is one line, shown as a herdr notification. [Operations](operations.md#the-service) has the details.

The daily improvement job is separate: `fleet-service` neither installs nor updates it ([Daily improvement](daily-improvement.md)).

## 3. Review the configuration

Open `~/.config/fleet/fleet.toml` and check the paths. The service starts the daemon without a shell, so every binary is an absolute path.

> [!WARNING]
> If your shell moves a harness home (`CLAUDE_CONFIG_DIR`, `CODEX_HOME`, `PI_CODING_AGENT_DIR`), set the same folder under `[homes]`. Otherwise the daemon may use another login and transcript folder. Starts can block on authentication or fail.

Then write your agents and projects. If you use only Codex or Pi, setup creates no starter agents: add `agents/chief-of-staff.md` with your chosen harness to get the interlocutor. [Configuration](configuration.md) covers every key.

The daemon started in step 2 with the first version of the file. After your edits, run setup again: it checks the configuration, refreshes the service with the new paths and restarts the daemon.

## 4. Let the harnesses run `fleet`

Sessions call the daemon through the `fleet` command, which the daemon puts first on their `PATH`. Each harness has to allow it:

- **Claude Code**: add `--allowedTools Bash(fleet:*)` to the harness `args`. The interlocutor uses a command-specific list that includes approvals without a permission prompt ([Configuration](configuration.md#the-interlocutors-harness)). Claude Code also asks once to trust each repository. The board lists the ones not trusted yet: run `claude` there once and trust the folder.
- **Codex and Pi**: allow whatever their sandbox needs to run a local command that reaches the socket. Neither is verified against a real harness.

## 5. Wire herdr

fleet never writes herdr's `config.toml`. Keep it in your dotfiles to share it between machines. Add the key binding and the sidebar tokens:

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
export PATH="$HOME/Library/Application Support/fleet/bin:$PATH"  # macOS
export PATH="$HOME/.local/share/fleet/bin:$PATH"                 # Linux
```

Or run `bin/fleet <command>` from the checkout.

> [!WARNING]
> Run owner commands from a terminal outside fleet panes. Inside a fleet pane you are that session: owner commands are refused, and whatever you start there is killed when the session ends.

## 7. Check

- `fleet status` prints the daemon's pid and run.
- `fleet topo` prints the board, ending with what needs you.
- `fleet control` opens the [cockpit](control.md), a live view of what needs you.
- With `agents/chief-of-staff.md` configured, the interlocutor waits in the herdr workspace `fleet:chief-of-staff`, or in a terminal of the herdr app when you installed without herdr.

## 8. Start a first thread

A thread works in a project. Create one from a terminal outside fleet, with the path of a clone you have. This example is for Claude Code. With Codex or Pi, name that harness and leave out the `--harness-arg` options, which are Claude Code's:

```sh
git -C /opt/me/work/api remote set-head origin --auto
fleet project add api --goal "Ship the API." --harness claude \
  --repo /opt/me/work/api --instructions "Run the tests before each commit." \
  --harness-arg=--permission-mode --harness-arg=acceptEdits \
  --harness-arg=--allowedTools --harness-arg="Bash(fleet:*)" \
  --harness-arg="Bash(git:*)" --harness-arg="Bash(gh:*)"
```

The first command sets the default branch threads start from.

> [!WARNING]
> The last two arguments let the thread run every `git` and `gh` command with your login and without asking: commits and pushes, but also merges and deletions. Leave them out to approve each command in the pane, or list narrower ones.

[Projects](configuration.md#projects) lists every key. Then start the thread:

```sh
fleet thread start api --slug login-timeout --task "The login page times out. Find out why and fix it."
```

It works on its own branch and git worktree, in its own pane. When the outcome is `blocked`, answer the dialog in that pane, often Claude Code's folder trust prompt. Follow it with `fleet topo` or `fleet control`.

With the interlocutor running, you can ask for the same thing in plain words in `fleet:chief-of-staff`. [Threads](threads.md) covers what happens next.

## Troubleshooting

- **`fleet status` cannot reach the daemon**: run `fleet logs daemon --no-follow`. The log says why the configuration does not load.
- **The build asks for cargo**: no published binaries matched your commit. `dist` is published by hand, so install Rust ([rustup](https://rustup.rs)) and run `fleet: update` again.
- **A pane start ends `blocked`**: the harness shows a dialog, often Claude Code's folder trust prompt. Answer it in the pane.

[troubleshooting.md](../skills/fleet/references/troubleshooting.md) covers every refusal and failure.

## Update

| Installed with | Update with |
| --- | --- |
| The herdr plugin | The action `fleet: update`, below |
| A linked checkout | [By hand](#update-a-linked-checkout) |
| `scripts/install`, without herdr | `bin/fleet-service update`, from the [clone](#install-without-herdr) |
| Fleet Desktop | [A new download](#update-or-remove-the-window) |

With the plugin, run the action `fleet: update`:

```sh
herdr plugin action invoke fleet-update --plugin fleet
```

It runs `herdr plugin update fleet --yes`, then activates the new version, which restarts the daemon on it. An update herdr reports as unchanged restarts nothing. From the installed plugin, it puts back a file that the copy in `<data dir>/app` has lost.

Each update fetches the published binaries or builds from source, as at install. If the build fails, herdr keeps the installed version. Read the build error, fix the local requirement and retry.

### Update a linked checkout

```sh
git pull --ff-only
sh plugin/fleet.sh build
fleet restart
```

Run setup again whenever the checkout moves: the service file pins it.

## Install without herdr

On a machine with the herdr app and herdr-core but no herdr TUI, `scripts/install` replaces the plugin. Install the app (`brew install --cask herdr-app` on a Mac) and start it once so it sets up herdr-core. Setup looks for `hc` on your `PATH`, in `~/.local/bin` and in Homebrew; otherwise set `[binaries] hc` by hand. Then:

```sh
case "$(uname)" in
Darwin) data="$HOME/Library/Application Support/fleet" ;;
*) data="$HOME/.local/share/fleet" ;;
esac
checkout="${FLEET_SOURCE:-${FLEET_DATA_DIR:-$data}/source}"
git clone https://github.com/Tonours/fleet.git "$checkout"
sh "$checkout/scripts/install"
```

The script builds that clone (`sh plugin/fleet.sh build`), then runs `bin/fleet-service setup`, which:

- copies the clone into `<data dir>/app/<commit>`, and the daemon runs that copy, as with the plugin. A new build that does not start falls back to the previous copy, mod and skill links included;
- writes `runtime = "hc"` with `hc` and `herdr-app` when it creates `fleet.toml` without herdr;
- installs the [app mod](hc.md#the-herdr-app-mod).

| Variable | Effect |
| --- | --- |
| `FLEET_DATA_DIR` | Moves the data folder, and the clone with it. Set it to move an install. |
| `FLEET_REPO`, `FLEET_REF` | Another remote or branch for the first clone. |
| `FLEET_SOURCE` | Points only this script at another clone. Setup and `fleet-service update` manage `<data dir>/source` alone, so a clone elsewhere runs as a linked checkout, with no rollback copy, and update refuses it. |

To update, run `bin/fleet-service update` from the clone. It runs the script again: it fast-forwards the clone, builds it, and runs setup, which restarts the daemon.

The script refuses:

- a clone with local changes;
- a second install while one runs. A stopped install leaves its lock, which the next one takes over once no process has that pid. The refusal names the lock;
- a machine where herdr lists the fleet plugin, or cannot list its plugins: one machine runs one fleet. Update the plugin with `fleet: update`, or remove it first. The script finds herdr on `PATH`, then in `~/.local/bin`, `~/bin`, `/opt/homebrew/bin` and `/usr/local/bin`.

When the build fails, the clone goes back to the commit it was on, unless it changed meanwhile: then it stays as it is.

## Fleet Desktop

[Fleet Desktop](desktop.md) is a separate window on a running daemon, for macOS or Linux. The plugin does not install it. Each [release](https://github.com/Tonours/fleet/releases/latest) carries it ready to run, and these links always give the latest one:

| System | File |
| --- | --- |
| macOS 13.3 or later, Apple silicon | [`fleet-desktop-macos-arm64.zip`](https://github.com/Tonours/fleet/releases/latest/download/fleet-desktop-macos-arm64.zip) |
| Ubuntu 24.04 or later, Debian 13 or later (x86-64) | [`fleet-desktop-linux-amd64.deb`](https://github.com/Tonours/fleet/releases/latest/download/fleet-desktop-linux-amd64.deb) |
| Another Linux distribution with glibc 2.39 or later (x86-64), such as Arch or Fedora | [`fleet-desktop-linux-amd64.tar.gz`](https://github.com/Tonours/fleet/releases/latest/download/fleet-desktop-linux-amd64.tar.gz) |

On an Intel Mac or an ARM Linux machine, [build it](#build-a-desktop-package).

The window holds neither the daemon nor the CLI. Keep it on the same version as the daemon: a window hides the commands its daemon does not support. To look around without a daemon, try the [demo](desktop.md#try-the-demo). Before you rely on it for a daemon in service, follow the [staged rehearsal](desktop-rehearsal.md).

### On macOS

```sh
curl -fLO https://github.com/Tonours/fleet/releases/latest/download/fleet-desktop-macos-arm64.zip
ditto -x -k fleet-desktop-macos-arm64.zip /Applications
open "/Applications/Fleet Desktop.app"
```

The app carries a local signature and Apple has not notarized it. A copy downloaded with a browser is blocked at its first launch: open **System Settings > Privacy & Security** and choose **Open Anyway**. `curl` does not mark the file, so the commands above skip that step.

### On Linux

On Ubuntu or Debian, `apt` installs the libraries it needs:

```sh
curl -fLO https://github.com/Tonours/fleet/releases/latest/download/fleet-desktop-linux-amd64.deb
sudo apt install ./fleet-desktop-linux-amd64.deb
```

Elsewhere, install WebKitGTK 4.1 and GTK 3 from your distribution (`webkit2gtk-4.1` on Arch), then unpack the archive in your home:

```sh
curl -fLO https://github.com/Tonours/fleet/releases/latest/download/fleet-desktop-linux-amd64.tar.gz
mkdir -p ~/.local
tar -xzf fleet-desktop-linux-amd64.tar.gz -C ~/.local --strip-components=1
fleet-desktop
```

`~/.local/bin` must be on your `PATH`, and on the one of your graphical session for the entry the archive adds to the application menu.

The window opens on **Ce poste**, the daemon of this machine. To read a Mac over SSH instead, it needs:

- the OpenSSH client, at `/usr/bin/ssh`;
- on the Mac, **System Settings > General > Sharing > Remote Login**, on for the account that runs fleet;
- a host named `macbook-work` in your `~/.ssh/config`, a name fixed in the code, that connects without a prompt. `ssh macbook-work true` checks it.

Then choose **macbook-work** as the [source](desktop.md#read-a-real-daemon) in the bar. The window reads no other machine, and no Linux daemon over SSH.

### Check a download

`SHA256SUMS` lists every file of its release. Fetch it right after the file:

```sh
curl -fLO https://github.com/Tonours/fleet/releases/latest/download/SHA256SUMS
shasum -a 256 --check --ignore-missing SHA256SUMS
```

On Linux, use `sha256sum` in place of `shasum -a 256`.

That says the download is whole. To know where the file comes from, ask GitHub, with [`gh`](https://cli.github.com) 2.97 or later:

```sh
gh attestation verify fleet-desktop-linux-amd64.deb --repo Tonours/fleet --signer-workflow Tonours/fleet/.github/workflows/release.yml
```

It accepts only a file that the release workflow of this repository made. Add `--source-ref refs/tags/v1.2.3` to ask for one version. It does not judge the code, and it refuses the files of v0.1.1, which was released before they were signed.

### Update or remove the window

The window does not update itself. Quit it, then:

- **macOS**: move `Fleet Desktop.app` to the Trash, then install the new one as above.
- **Linux**: install the new file as above.

To remove it, move the app to the Trash on a Mac, or run `sudo apt remove fleet-desktop` for the `.deb`. For the archive, delete the four paths it installed:

```sh
rm -r ~/.local/bin/fleet-desktop ~/.local/lib/"Fleet Desktop" \
  ~/.local/share/applications/"Fleet Desktop.desktop" \
  ~/.local/share/icons/hicolor/64x64/apps/fleet-desktop.png
```

Closing or removing the window leaves the daemon running. Before you change an active deployment, follow the [rollback procedure](desktop-rehearsal.md#return-to-the-previous-controls).

### Build a desktop package

On the target operating system, with the [build tools](desktop.md#run), from the repository root:

```sh
cd app/desktop
npm ci
npm run package
```

- On Linux, the package is under `src-tauri/target/release/bundle/deb/`. Inspect its dependencies with `dpkg-deb --info`. Build on the oldest distribution you intend to support.
- On macOS, the app is `src-tauri/target/release/bundle/macos/Fleet Desktop.app`. The build signs it locally and checks the signature. Keep the separate Fleet notification helper in place.

To hand over a build of your own, record its commit, operating system and architecture. Archive the Mac app from its folder with `ditto -c -k --keepParent "Fleet Desktop.app" Fleet-Desktop.zip`.

## Remove

If you paired phones, revoke each one first:

```sh
fleet phone list
fleet phone revoke <id>
```

What follows leaves the keys of the phone in `~/.ssh/authorized_keys`, and the program that they open. Without the daemon, the phone no longer reads this machine, but it still reaches `macbook-work` through it: it reads there, and decides.

The action `fleet: remove service` (or `bin/fleet-service remove`) unloads the service and the watchdog, and deletes their files. It removes `com.tonours.fleet.watchdog.plist` even if you wrote that file yourself: copy it first to keep your changes. On Linux it removes `com.tonours.fleet.watchdog.service` with any change you made to it, but refuses, and removes nothing, when Fleet did not write that unit. Only a watchdog with its own label and its own file name is left alone: unload it yourself. The configuration and the data folder stay.

## Several machines

Each machine runs its own daemon, with its own configuration and data. Nothing is shared between them. One of them can start threads on the others by itself. The others run Linux, and a Mac can send to them ([`balancer.threads = 0`](configuration.md#several-machines)): install Fleet on each, declare the same projects there, check that `ssh <host>` opens without a prompt, then list them under [`[balancer]`](configuration.md#several-machines) on the one you use. On a Mac you drive remotely, set `[host] idle` so the brief sees your input on the laptop ([Configuration](configuration.md#owner-idle-on-a-remote-mac)).
