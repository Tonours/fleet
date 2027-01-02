# Operations

fleet runs on each machine as a service: a launchd agent on macOS, a systemd user unit on Linux. The herdr plugin installs its binaries (published or built from source) and keeps an installed copy outside herdr's folders. For the first setup, see [Install](install.md). For the usual failures, see [troubleshooting.md](../skills/fleet/references/troubleshooting.md). The optional [daily improvement job](daily-improvement.md) runs independently of the daemon.

## The board

`fleet topo` prints the board and ends with what needs you ([The board](board.md)). `fleet control` shows the same snapshot in a live [cockpit](control.md). `fleet topo --json` is the same snapshot for machine readers, such as the herdr app mod. A successful board read does not imply fresh upstream data or permission to merge a PR. Routine agent facts and old errors stay in `fleet context` rather than competing with current exceptions.

## The routines view

A routine is a scheduled job with an end, such as a nightly cleanup. Each run of a wrapped routine leaves a small record in a folder (record contract v1). Point `[sources] routines` at that folder and fleet reads it; without the key it reads nothing, shows nothing and reports nothing.

- `fleet topo --json` lists the routines in `scheduledTasks`, the ones that need you first. `fleet context` carries `routines` (see [the state reference](../skills/fleet/references/state.md)); the chief's prompt carries only the rows that need attention.
- A `fleet context` row shows its state, when the last run ended (or started), its exit code and signal, the slots missed, the next slot, and the run's summary. States: `running`, `ok`, `failed`, `interrupted`, `never` (no run since it was adopted), `off`, `unwrapped` (the launchd job no longer starts the wrapper) and `unreadable` (a record fleet cannot read, with the reason). `failed`, `interrupted`, `unwrapped`, `unreadable` and two missed slots need attention. A routine in another time zone than fleet's shows `schedule unknown` and is never late.
- A run is `running` while its wrapper or its command is alive. fleet tells a live process from a reused pid by the process's birth second, read from the kernel and compared with the record. When both are gone, the run is `interrupted`.
- The owner can edit supported calendars and descriptions with `fleet schedule edit`. The installed producer verifies and applies each change. Older producers show the reason editing is unavailable. To stop one, create a file `off` in its folder, or in the parent folder for all of them.
- Alerts go to Slack, one message at a time per routine: see [Routine alerts](slack.md#routine-alerts).

### Going back to the earlier copy

Keep the database when the earlier copy supports its schema; for a copy with an older schema, follow [Database upgrades and rollback](#database-upgrades-and-rollback). Two differences remain.

- The earlier copy does not know `[sources] routines` and refuses a `fleet.toml` that has it. Put back the saved `fleet.toml` (`fleet config put`) without the key before you start it.
- The earlier copy prunes routine reports its own way and may digest them. A routine report older than 30 days goes with its Slack post, even when it is the routine's latest, and an unsent report counts like any other, a digest line included when `report` is in `digest`.

When this version runs again, each routine repeats at most one message: an incident open for more than 30 days is sent again, a recovery that waited more than 30 days for Slack is lost, and a report the earlier copy put in a digest is sent again as its own message. Records on disk are never touched, so no procedure exports these rows around a rollback.

## Logs

The daemon logs to `~/Library/Logs/fleet/daemon.log`, `~/.local/state/fleet/daemon.log` on Linux. Start there. It says why a configuration does not load, why a thread stays awake, why a wake failed. A failure that repeats is logged once in a row, not at every sweep.

Each refusal also leaves one line, so you can count refusals by rule and caller kind (`fleet logs daemon` shows only the last 50 lines). On Linux, end the command with the Linux path above:

```sh
grep -E '^[^ ]+ fleet: friction (socket|hook) rule=' ~/Library/Logs/fleet/daemon.log
```

The line is `friction <source> rule=<rule> [method=<m> | tool=<t>] caller=<kind> [session=<id>]`. It never holds a command, a path or a caller's text.

| Field | Values |
| --- | --- |
| `source` | `socket` (a method was refused) or `hook` (`fleet hook` denied a tool). |
| `rule` | From the socket: `owner`, `owner-terminal`, `session`, `claim`, `bad-claim` or `handler`. From the hook: `anti-poll`, `allow` or `reply`. |
| `tool` | A built-in Claude tool name, else `other`. |
| `caller` | `session`, `owner`, `unknown`, or `unclassified` when the refusal came before the caller was classified. |

- `ask` and `answer` authorization refusals (an agent that may not ask the callee, a session that is not the callee) are `refused` and counted. Bad input stays `invalid`, or `error` for a missing or mistyped field, and is not counted.
- Hook counts are a signal, not an audit: a hook that cannot reach the daemon within half a second is not counted, and a local process can send a line no hook denied.

Each entry fits on one line: a newline shows as ` ⏎ `, and an entry past 2000 characters is cut with `… (<n> more chars)`. A pane that fails to start names its subject: `pane session <id> for thread <thread> failed to start: <error>`, or `for agent <name>`. The same error back within 2 minutes, its numbers aside, is counted, not repeated: `failed to start: the same error 4 times in a row`, at 2, 4, 8 times and so on.

When `gh` answers with the GitHub API rate limit, the log says once `gh: GitHub API rate limit reached; background reads pause until <time>`. For 15 minutes, or until the hourly budget is back if that comes first, or until the time that GitHub gave with a limit, however long, the thread PR reads, your own PRs' pass and the PR reviews make no `gh` call. Commands you run still call `gh`. A [submission of an order](cli.md#fleet-order-submit---checks-text---spec-text---findings-text---tests-text---no-threat-reason---step-nametext) that waits for GitHub does not wait for that pause: it is tried again at the time GitHub gave. Nor does the look at every open order, each minute, when GraphQL alone is over its limit: it reads the PRs through REST. The looks between two of these wait for the pause. Until that time, no order calls the API that is over its limit, and none calls GitHub at all when the limit is a secondary one or comes with a `Retry-After`, even for a new submission, to bring a base in or to open a PR. The hourly limit of REST holds the background reads of REST alone when GitHub says when it ends; the one of GraphQL holds them all. A secondary limit that another reader of GitHub met holds them too, for the minute that GitHub asks for at least when that reader sees no time. Only a single call of `gh api` shows one: another command, such as `gh pr view`, or a read with `--paginate`, does not. When the hourly budget of an API is used up under a secondary limit, only the reads of that API wait for it to come back. A server error with a `Retry-After` holds the API that was asked alone, for the orders and for the background reads. Those times are kept in `orders/github-limits.json` in the data folder as soon as Fleet learns them, so a restart does not shorten them, for the orders or for the background reads. A pause for which GitHub gave no time is kept in memory alone: an hourly limit without one holds the API that was asked for a minute, for the orders of this daemon.

## Health counters

`fleet metrics --since 24h` flushes and reads the daemon's health counters. The log also reports each call that takes at least 1000 ms, at most once per key every 60 seconds, with the key, duration and outcome only. The time that a call is made to wait is left out of its duration, in the log and in the counters: `ask` and `ask-thread` with `wait`, for an answer, and `desktop-orders` with `after`, for a change. A turn behind other work stays in: it tells that the daemon is busy.

| Layer | What it counts |
| --- | --- |
| `host` | hc JSON-RPC calls (`terminal.*`, `server.status`, `agent.focus`). |
| `command` | Whole one-shot commands: hc, herdr, host idle commands, git and `gh` reads, and the `curl` and Keychain calls of Linear, Slack and Firebase. A persistent hc process counts its spawn only, under `command.<binary>.spawn`, never its lifetime. |
| `socket` | Every daemon method, with refused, failed and malformed requests. |
| `board` | Snapshot stages: `sessions`, `pane_states`, `threads`, `activity_signals` and `rest`. They measure board work, not more host calls. |

How to read them:

- **The layers overlap.** One hc request can count under both `host` and `command`.
- **Not covered**: setup, service, CLI and watchdog processes, long harness one-shots, and the GitHub comparison `metrics` itself runs.
- **Private by design**: no argument, output, environment value, URL, token or request ID is used as a key.
- **Bounded**: at most 32 binary names and 256 named keys. Unknown or extra keys count as `other`. The kept keys are reloaded at restart, so restarting does not bypass the caps.
- **Kept 30 days** in UTC hour buckets, with summed duration and maximum. A bucket that starts before the limit and ends after it stays.
- **Flushed** every 60 s, before a metrics query and at a graceful shutdown. A failed flush keeps the batch and retries without counting twice. A query returns the failure and the timer logs it, rather than showing an empty sample.
- **Gaps are possible.** An abrupt daemon death can lose the last minute, more when storage was failing or the daemon stalled. The daemon does not wait for the counters to reach the disk, so a power cut or a kernel crash can also lose those written since the last commit that waited. The aligned `health.since` and `until` may include time outside the requested window or when the daemon was stopped: they do not prove uninterrupted uptime.

## The service

The daemon runs as the launchd agent `com.tonours.fleet` on macOS and as the systemd user unit `com.tonours.fleet.service` on Linux. `fleet: setup` (or `bin/fleet-service setup`) installs it.

The rest of this page uses the words of macOS. On Linux, read them so:

| | macOS | Linux |
| --- | --- | --- |
| Service file, the "plist" | `~/Library/LaunchAgents/<label>.plist` | `~/.config/systemd/user/<label>.service` |
| Logs | `~/Library/Logs/fleet/` | `~/.local/state/fleet/` |
| Data folder | `~/Library/Application Support/fleet/` | `~/.local/share/fleet/` |
| State | `launchctl print gui/$(id -u)/<label>` | `systemctl --user status <label>` |
| Start again after an exit | `KeepAlive` | `Restart=always`, 10 s later |
| Time to stop | `ExitTimeOut` | `TimeoutStopSec` |
| Build cache | `~/Library/Caches/fleet/` | `${XDG_CACHE_HOME:-~/.cache}/fleet/` |

Four things differ on Linux:

- **Lingering.** Without `loginctl enable-linger`, systemd stops the daemon when your last session closes ([Install](install.md#on-linux-first)).
- **What outlives a stop.** The unit stops the daemon alone (`KillMode=process`), so the panes keep running. A pane killed for lack of memory does not stop the daemon (`OOMPolicy=continue`).
- **One folder for units.** Setup writes in `~/.config/systemd/user`, and refuses before any write when your systemd does not read that folder, as with another `XDG_CONFIG_HOME`. It also refuses, and changes nothing, when either unit is a link, for example into your dotfiles, or when a service of that name is not Fleet's: stop that service and move its file away first.
- **Your own drop-ins** (`systemctl --user edit <label>`) are kept, `remove` included.

On SIGTERM the daemon stops its parts one after another within 12 s in total. A part still running at the deadline is logged and abandoned (`stop: step <name> still running after <n> ms, abandoned at the 12000 ms deadline`), the run is closed `clean`, and the last line names what was abandoned (`stop: done in <n> ms, abandoned <names>`). Each part gets at least 50 ms even past the deadline, so only parts that are really stuck are named. Steps over 0.5 s are logged too, so a slow stop can be traced to its step. The clean marker and the storage close follow the steps, within the plist's 20 s `ExitTimeOut`.

### What setup does

1. When `fleet.toml` is missing, it writes a starter one:
   - `timezone` from the machine;
   - `runtime = "hc"` when herdr is not found;
   - `[binaries]`: `herdr`, `hc`, `herdr-app`, `git`, `gh`, `claude`, `codex` and `pi` when found, and `node` when a valid one is found, on `PATH`, `~/.local/bin`, `~/bin`, `/opt/homebrew/bin`, `/usr/local/bin` or fnm's default alias;
   - `[homes]` from `CLAUDE_CONFIG_DIR`, `CODEX_HOME` and `PI_CODING_AGENT_DIR` when set;
   - a commented `[host] idle` example.
2. When no agent exists and `claude` is configured, it writes `chief-of-staff` and `pr-shepherd` on Claude Code (`model: sonnet`, `--effort medium`, `--permission-mode default`). `pr-shepherd` gets `allow: ["Bash(fleet:*)"]`, and `chief-of-staff` the list in [Configuration](configuration.md#the-interlocutors-harness).
3. It loads the configuration, and stops on its errors.
4. It writes the plist: `<checkout>/bin/fleet-daemon`, `RunAtLoad`, `KeepAlive`, `ExitTimeOut` of 20 s, the log as stdout and stderr, a `PATH` made of the configured binaries' folders then the system ones, and `FLEET_CONFIG_DIR` and `FLEET_DATA_DIR`.
5. It unloads the old agent if loaded, and bootstraps the new one (`launchctl bootstrap gui/$UID`). On Linux it reloads systemd, enables the unit and restarts it.
6. It waits up to 15 s for the daemon to answer `status`. Otherwise it puts the previous plist back and fails with `fleet setup: the daemon did not answer status on <socket> within 15000 ms; <outcome>; see <log>`.

Setup keeps existing configuration and agent files, so an upgrade leaves your `chief-of-staff.md` as it is ([Configuration](configuration.md#the-interlocutors-harness) shows how to update it). It refreshes the skill links and plist. Run it again when the plugin moves to a new folder or when you change `[binaries]` by hand, since the plist pins both.

It refuses before any write when a daemon outside the service serves the socket (`fleet setup: a fleet daemon outside launchd already serves <socket> (pid <n>); stop it first`), or when it cannot tell what serves it.

### The watchdog job

When `[superagent.watchdog] enabled` is true, setup and every `activate` (so each `update`) also manage the job `com.tonours.fleet.watchdog`, once the daemon answers. Its plist runs `<checkout>/bin/fleet watchdog` with `RunAtLoad`, `KeepAlive`, the daemon's `FLEET_CONFIG_DIR` and `FLEET_DATA_DIR`, and a `PATH` made of the configured binaries' folders and the system ones. It logs to `~/Library/Logs/fleet/watchdog.log`.

- **Restart**: `setup` always restarts it. `activate` does only when the plist changed, which a new installed copy does. On a linked checkout the plist path never changes, so `activate` leaves a running watchdog on the old build: run `setup`.
- **Turn it off**: `enabled = false` takes effect at the next setup or activate, which unloads the job and deletes its plist. Until then the disabled watchdog exits and launchd restarts it about every 10 s. `fleet: remove service` removes it too, and a later `activate` does not bring it back while the daemon's plist is absent.
- **A failed start** is rolled back on its own, and the command fails with `<launchctl error>; the watchdog job did not start; <outcome>`. The daemon keeps running and the next activation retries. A job you loaded by hand from another plist is not restarted.
- **A job you loaded by hand** under the same label is replaced on macOS while the watchdog is enabled. Remove its own plist copy so it does not return at login. On Linux setup refuses a unit of that name that Fleet did not write.
- Under a `FLEET_SERVICE_LABEL` override, launchd gets no such job. systemd gets `<label>.watchdog.service`, which watches the daemon of that label only.

### The daily improvement job

`com.tonours.fleet-improvement` is not managed by `fleet-service`: it is installed and updated by `scripts/daily-improvement/install.mjs` (`stage`, `npm ci --ignore-scripts`, `activate`), and removed with its `rollback` command. See [Daily improvement](daily-improvement.md).

### Delays

On macOS the agent runs with launchd's `Interactive` process type. `fleet metrics` reports event-loop scheduling delays under `health.runtime.loop_delay`, and the daemon logs delays of at least one second. Each slow probe, at most one per second, also says what held the thread when one poll lasted at least half the delay:

- `health: loop stalled <ms> ms; socket call <method> held one poll for <ms> ms`
- `health: loop stalled <ms> ms; loop <name> held one poll for <ms> ms`, the name being a daemon timer or sweep (such as `prs`, `ticks` or `slack_writer`)

Otherwise the line says no socket call or named loop poll accounts for it: an unnamed task (one per connection, pane observation or one-shot) or a blocking call outside any poll held the thread.

A request that needs the caller's identity waits up to 7 seconds for a pending process scan, and starts none. `fleet metrics` reports that wait, usually near zero, under `health.runtime.caller_scan`, `failed` counting read failures and `timeouts` expired waits. It leaves out the lookup of the caller's parent processes, which runs after the wait. After a timeout the caller stays unverified. If a scan fails while Fleet tracks processes, verification stays unavailable until a full scan succeeds or tracking ends. Calls that require it, `context` included, return `unavailable` so the client can retry.

A configuration that breaks later makes launchd or systemd restart the daemon every 10 s. The log says why.

### Open-file limit

Before initializing its runtime or daemon state, `fleet-daemon` reads its inherited `RLIMIT_NOFILE` and raises the soft limit toward 4096, capped by the hard limit. It preserves a soft limit already at or above 4096 and never changes the hard limit. This applies to direct launches as well as launchd; it changes only the daemon's own limit, not launchd or the shell that started it.

Startup rereads the effective values and logs `open files limit: soft=<n> hard=<n>` to `daemon.log` (stderr for a direct launch). A hard limit below 4096 caps the soft limit at that value. If the OS refuses the raise, the daemon logs `warning: cannot raise open files limit to <n>: <error>`, reports the actual values from the reread, and continues startup. A failed read is logged as a warning instead of claiming an effective value. The target 4096 is not a measurement of the running daemon.

### Database upgrades and rollback

For the optional Fleet Desktop window, follow the [recovery sequence](desktop-rehearsal.md#return-to-the-previous-controls). Closing the window alone leaves the daemon, watches and already confirmed delegations running.

**The automatic copy.** When the daemon opens a database older than its schema, it first writes a consistent copy (`VACUUM INTO`) to `backups/fleet.sqlite.pre-<ms>-v<from>` in the data directory, `<from>` being the schema version it had. It keeps the newest copy of each version, at most five, and never removes the one it just wrote. If the copy fails, the migration does not run. A fresh or current database gets no copy.

**After a failed activation.** A previous version refuses a database this one migrated. When `fleet setup` or an activation rolls back and the previous daemon does not answer `status`, the message points at that directory: stop the service and restore the `backups/fleet.sqlite.pre-*-v<from>` copy whose version the previous binaries support.

**A planned rollback.** The copy is a safety net, not the rollback. Before installing a version with a new schema, keep an SQLite online backup and the matching previous binaries. To roll back, stop the service and restore both together. The daemon, CLI, watchdog and plugin move together, since an older one refuses a newer database. Do not lower `user_version` by hand. Restoring only the main database file can lose committed WAL rows even when `user_version` matches.

**The watchdog reads the database too**, and accepts only its own schema version. If you update only the daemon, an older enabled watchdog logs the refusal to its `watchdog.log` (`~/Library/Logs/fleet` on macOS, `~/.local/state/fleet` on Linux) and exits with code 3, and the service manager relaunches it (every 10 s by default) until the installed binary matches. A transient open failure is retried in place.

**Orders across versions.** The daemon judges an order by its own rules, from the same record. A version from before [ADR 0068](adr/0068-an-objection-that-only-its-author-answered-waits-for-the-owner.md) takes the word of an agent for an answer to the last round of a review, except of a Threat review in a project with `threatAlways`: an order that waited for you to arbitrate becomes `ready`, its PR leaves draft and you are told to merge it. Put these orders aside first with [`fleet order suspend`](cli.md#fleet-order-suspend-and-fleet-order-resume). Updating does the reverse: an order that was `ready` that way is held for you, and its PR stays out of draft. A version from before [ADR 0072](adr/0072-a-review-blocks-by-what-it-found.md) also holds an order for a review that said `BLOCK` over `medium` and `low` remarks. Updating lets such an order go on. One whose `BLOCK` names nothing stays held.

**Factory feedback across versions.** Schema 109 adds `factory_learning`.
Keep the daemon and watchdog together. Existing orders and studies keep their
evidence. A delivery without a recorded assessment has an unknown outcome.
Orders admitted before schema 109 lack a verified checkout identity. They
remain in studies but cannot establish a restart, suggest a follow-up PR,
or serve as comparison or verdict evidence. A path can change hands.
An earlier open proposal named only a project. The owner can still read
or dismiss it. To launch the original brief, [confirm the current checkout
and route](cli.md#launch-an-older-proposal) in the owner terminal. The
migration never assigns a pending proposal to a checkout on its own.
A restore from a pre-upgrade backup loses later decisions with the other
post-backup work.

Update the Etabli checkout linked to the installed workflow to read attributed
sessions. An older reader gets order facts alone. A new Desktop falls back to
the old actions when the daemon lacks the capability. The experiment runner
and Fleet must agree on the suite digest before preparation, trials and import. When they differ,
use a matching reviewed checkout and export a fresh case. Keep the existing
report for comparison. No study, paid comparison or rollout is required at
upgrade. The separately installed daily job picks up its weekly counts on
its next staged version and the next unfrozen week.

Inventory and retain these as one rollback generation, recording the resolved paths, hashes or commit and which jobs were enabled:

| Artifact | Locate and retain |
| --- | --- |
| Database | The effective `FLEET_DATA_DIR`, `fleet.sqlite`, and any `fleet.sqlite-wal` and `fleet.sqlite-shm`. Take a consistent SQLite online backup that contains the committed WAL frames. |
| Daemon and service | `~/Library/LaunchAgents/com.tonours.fleet.plist` (on Linux `~/.config/systemd/user/com.tonours.fleet.service`), its effective `ProgramArguments` or `ExecStart`, environment and data directory, and its enabled state. Resolve the installed root rather than assuming the source checkout. |
| CLI | The effective `fleet`, `fleet-daemon`, `fleet-service`, `fleet-context-size` and `fleet-smoke-herdr` under the installed root's `bin/`, plus any other enabled reader. |
| Watchdog | The launchd job `com.tonours.fleet.watchdog` and its plist, or the systemd unit of that name, which `setup` and `activate` install while the watchdog is enabled, plus any manually loaded watchdog job and its binary or script. |
| Plugin and mod | The resolved `~/.local/state/herdr/plugins/fleet/fleet.sh`, the plugin installation root and commit, `herdr-plugin.toml` and the installed app mod, `main.js` included. Old windows keep old code until reloaded. |

Rehearse on a populated scratch copy of the previous schema, with the previous generation's binaries and plugin, its enabled watchdog included:

1. Stop the relevant jobs and readers, and make the online backup.
2. Activate the complete new generation. Verify `status`, the board, metrics, session and wake continuity, and the new watchdog.
3. Stop the new jobs. Move the failed database and its sidecars aside together, and never replay a failed generation's WAL over the restored main file.
4. Restore the backup with its matching previous binaries, plugin and plists, then restart the previously enabled jobs.
5. Verify the same sessions and wakes with the old readers.

Repeat the procedure in production only after the rehearsal succeeds, and record the actual backup paths.

### Remove

`fleet: remove service` (or `bin/fleet-service remove`) unloads the agent and the watchdog job, and deletes their plists. The watchdog is `<label>.watchdog`, with its plist of the same name in `~/Library/LaunchAgents`: one you installed there by hand goes too. Only a watchdog with its own label and its own file name is left alone. On Linux it deletes both units, and refuses, removing nothing, when one of them is not Fleet's. Configuration and data stay. It does not touch the daily improvement job; remove that one with `node scripts/daily-improvement/install.mjs rollback --home <home>` ([Daily improvement](daily-improvement.md)).

`FLEET_SERVICE_LABEL` replaces the label `com.tonours.fleet`, for tests and rehearsals only.

## The herdr plugin

The plugin is the checkout itself (`herdr-plugin.toml`). Every action goes through `plugin/fleet.sh`, which finds the checkout, adds `/opt/homebrew/bin` and `/usr/local/bin` to herdr's minimal `PATH`, runs the binaries in `<checkout>/bin/`, and unsets `FLEET_SESSION_ID` so its owner actions are not refused.

| Action | Does |
| --- | --- |
| `fleet-setup` | Activates the plugin, then sets the service up. |
| `fleet-update` | Updates and activates the new version. |
| `fleet-remove-service` | Removes the service and the watchdog job. |
| `fleet-jump`, `fleet-pause`, `fleet-resume`, `fleet-fresh`, `fleet-restart` | Run the CLI command of the same name. |

An action shows its last line as a herdr notification, with a sound only on failure.

At each herdr start, the `[[startup]]` hook links `plugin/fleet.sh` into the plugin's state folder (`~/.local/state/herdr/plugins/fleet/fleet.sh` by default). Herdr's own configuration can then run it without knowing where the checkout is. The hook then runs `activate`.

## Binaries

`sh plugin/fleet.sh build` puts five binaries in `<root>/bin/`: `fleet`, `fleet-daemon`, `fleet-service`, `fleet-context-size` and `fleet-smoke-herdr`. Every copy is made before any binary is replaced, so a failed build never leaves a mixed set. After a successful install it removes the binary of an older release that is no longer built from `<root>/bin/`.

### Prebuilt, from the dist branch

> [!NOTE]
> GitHub Releases offer [archives for Apple silicon and Linux x86-64](development.md#release) for manual download. `dist` holds macOS binaries only, so Linux always builds from source. The plugin's automatic build lookup still uses `dist`. Publish that branch with `sh scripts/publish-dist.sh <commit>` when an exact-checkout prebuilt plugin install is needed. A cold source build can exceed the 600 s `fleet: update` allows.

The script publishes only a commit whose push CI on `main` is green ([Release](development.md#release)). It works in its own clone under `~/Library/Caches/fleet/`, which it cleans first, and builds with `$HOME` remapped to `/build`. It then force-pushes `dist` as one commit without a parent, under the author and committer of the published commit.

Before it pushes, it reads each binary with `strings` and refuses one that still holds `$HOME`, `/<user>/` or `/Users/`, a line of the deny file, or an email address it does not know. The refusal prints the text it found in your terminal:

| File in `~/Library/Caches/fleet/` | Variable | Content |
| --- | --- | --- |
| `deny`, required | `FLEET_DIST_DENY` | Private terms: one extended regular expression per line, matched without case, blank lines ignored. The script refuses to build without one. |
| `allow` | `FLEET_DIST_ALLOW` | Exact text removed before the deny check only. Each line is a count, a tab and the text: at most that many occurrences are removed per binary, in file order, so list a longer text before a shorter one it contains. A malformed line stops the script. |
| `email` | `FLEET_DIST_EMAIL` | Addresses the binaries may hold, such as the owner's public one: one extended regular expression per line, matched without case. `@example.invalid`, `@example.com`, `@example.org` and `git@github.com` are built in. |

Any token with an `@` between other characters counts as an address, quoted, bracketed and non-ASCII ones included. The path and address checks read the raw strings. Keep any private term, including one that only an old commit still holds, in the deny file, never in the repository.

The build fetches `dist` from `origin`. It never waits on a prompt: ssh runs in batch mode with a 20 s connect timeout, and a stalled transfer is abandoned after 30 s. It installs those binaries when:

- the root is a git checkout with no local changes to tracked files;
- `COMMIT` is its `HEAD`;
- the machine is a Mac, and `bin/fleet` runs on it.

### From source

In every other case, or with `FLEET_BUILD=source`, it runs `cargo build --release --locked`, with its target folder outside the root: herdr's plugin state folder when herdr gives one, else `~/Library/Caches/fleet/target`, else (no `HOME`) `$TMPDIR/fleet-target`. Not `$TMPDIR` by default: macOS deletes old files there, and cargo copies some files with their old dates, so the next build fails on a missing file. With no cargo, it fails with:

```
fleet build: no published binaries (<why>) and cargo not found; retry once dist is published for this commit, or install Rust (https://rustup.rs)
```

| `<why>` | Meaning |
| --- | --- |
| `FLEET_BUILD=source` | You asked for a source build. |
| `<root> is not a git checkout` | No git metadata to compare with `dist`. |
| `<root> has local changes` | The binaries would not match the tree. |
| `cannot fetch dist from origin` | No network, or origin has no `dist` branch. |
| `dist holds <commit>, not <commit>; it is not published for this commit yet` | `dist` does not match this checkout. Build from source or publish `dist` for this checkout. Only `scripts/publish-dist.sh` publishes `dist`, by hand. |
| `dist holds macOS binaries only` | This is Linux. |
| `dist lacks <binary>`, `the dist binaries do not run here` | A broken publication. |
| `cannot create a temporary folder`, `cannot extract dist` | A local disk problem. |

A failed build leaves herdr on the installed version. A build error on a missing file under the target (`couldn't read …/out/…`) means the build cache lost files: delete the target folder (`~/Library/Caches/fleet/target`, or `target` in herdr's plugin state folder) and run `fleet: update` again.

## Installed copies and activation

herdr puts each installed version in a new folder and deletes the old one once no herdr process uses it. So the daemon never runs from herdr's folder. `bin/fleet-service activate` makes that work, one activation at a time (`<data dir>/.activate.lock`):

1. For an installed root, it copies the root without `.git` into `<data dir>/app/<commit>` and points `<data dir>/app/current` at it. It removes older copies, except the previous one and the one the service runs. A linked root is used as it is.
2. It points the state link and the skill links at the active copy.
3. It sets the service up again on the copy, only when its plist or unit names another daemon or it is not loaded.

`fleet: update` runs `herdr plugin update fleet --yes`, reads the new root from `herdr plugin list`, and activates it (`fleet update: <root> is active`). A linked plugin is refused: `fleet update: the plugin is linked from <root>; pull that checkout, build it with sh plugin/fleet.sh build, then run fleet: restart`.

## The fleet skill

`skills/fleet/` teaches Claude Code and Pi sessions the CLI. `SKILL.md` says who may call what. `references/` holds every field of `fleet context` (`state.md`), step-by-step tasks (`recipes.md`) and diagnosis (`troubleshooting.md`).

Setup, the startup hook and `fleet: update` link it as `skills/fleet` into the Claude Code and Pi homes: those of `[homes]`, else `~/.claude` and `~/.pi/agent`. A home that does not exist is skipped. They replace only a symbolic link whose target ends in `/skills/fleet` and leave anything else alone (`left <path>: not a fleet skill link`). To link another home, do it by hand:

```sh
ln -s <checkout>/skills/fleet <home>/skills/fleet
```

## Context size

The daemon reads a pane session's context size from its harness's own transcript, the most recent one in the session's folder since the session started:

| Harness | Transcript | Size |
| --- | --- | --- |
| Claude Code | `<home>/projects/<folder, non-alphanumerics as ->/*.jsonl` | Last main-thread `assistant` usage: input + cache creation + cache read + output tokens. |
| Codex | `<home>/sessions/<YYYY>/<MM>/<DD>/rollout-*.jsonl` naming the folder | Last `token_count`, `last_token_usage.total_tokens`. |
| Pi | `<home>/sessions/--<folder>--/*.jsonl` naming the folder | Last good `assistant` message, `totalTokens`. |

For rotations, a transcript counts only when its opening user message is the session's own handoff. Other agents in the same folder are never read as the session.

No size is found in three cases: a Claude Code folder path long enough for Claude Code to shorten its name, a Pi session folder moved by `PI_CODING_AGENT_SESSION_DIR` or `--session-dir`, and a transcript format that changed. The exchange can still rotate when cold. A thread or discussion has no cold rotation, so its automatic context rotation waits for a readable size. When the size reader itself fails (a harness file reader task, not a missing transcript), the log says `thread <id>: context size unreadable: <error>`. A repeated cause is logged once until another rotation log line for that thread or a successful size read. Only the runtime task id is ignored when comparing causes, so messages that differ in any other number are logged separately.

Check each harness on the daemon's Mac, from a folder with a recent session:

```sh
bin/fleet-context-size --harness claude|codex|pi --cwd <dir> [--home <dir>] [--since <iso>]
```

It prints `{"tokens","transcript","at"}` and exits 0. It exits 1 when no size is found, 2 on a usage error.

## Housekeeping

### herdr workspaces

After a reboot or a herdr restart, herdr restores its workspaces and restarts their agents with its own arguments, outside fleet. Every 60 s, the daemon closes each `fleet:` workspace whose last session has ended. It keeps the workspace when an open session uses it, when a pane start is in flight, or when it holds a pane other than that session's or idle shells. It logs `pane session <id>: closed workspace <workspace>, which herdr kept or restored after the session ended`.

In the same pass, in each `fleet:` workspace with an open session, it closes the tabs whose panes were all idle shells at two passes in a row, such as a tab a thread opened for a command and left behind. A suspended job keeps its tab.

When a session ends, the daemon closes its workspace. If the workspace holds another pane than idle shells, such as one you split there, it closes only the session's pane: `pane session <id>: closed its pane <pane>, leaving workspace <workspace> to its other panes`.

A session's processes can outlive that close, such as a script cleaning up on SIGHUP or a detached child. They get SIGTERM and 30 s to exit, then SIGKILL. A daemon stop sends SIGKILL at once, and so does a daemon start that finds a session's pane taken by another shell. The session stays open until they are gone: a call from one of them still counts as the session's, and a resolve or a handover waits for them. A process still there 2 s after SIGKILL is logged: `pane session <id>: [<pids>] outlive SIGKILL`.

### Database

At start and every 24 hours, the daemon deletes what ended over 30 days ago: resolved threads not kept and their wakes, answered or expired questions and asks, settled proposals, old ticks (the last 10 per trigger stay), old reviews and briefs (the latest stay), ended sessions nothing names, and old daemon runs. [Orders](#what-is-kept-of-an-order) and their studies stay. It logs `storage: pruned <table> <n>, …`. A prune that fails, such as on a busy database, is logged as `storage: prune failed, retry next period: <cause>` and the daemon keeps running; the next period prunes again. Most other storage calls stop the daemon on a failure. The follow-up of orders does not: it logs `orders: <cause>` and looks again.

### What is kept of an order

The tables are in `fleet.sqlite`. The folders `orders/` and `jobs/` are beside it, in the data folder.

| What | Where | Until |
| --- | --- | --- |
| The order and its steps, including the project, branch, PR, handover, review findings, archived plan, your reasons, tokens and number of questions you answered | `factory_orders`, `factory_facts` | You delete the database |
| The studies, with quotes from the work of the agents | `factory_studies`, `factory_improvements` | You delete the database |
| Each outcome, cause, follow-up, dismissal, launch, work receipt, activation, finding and imported experiment record, including corrected versions | `factory_learning` | You delete the database |
| Your request, the questions of the agent and your answers | `threads`, `questions` | The prune above, 30 days after the [thread is resolved](threads.md#resolve) with nothing kept |
| The same words in a Linear ticket, or in a message sent from the window | `tickets`, `desktop_turns`, `desktop_agent_messages` | You delete the database |
| The reports of the reviewers, with their whole answers | `orders/<order id>/` | You delete them |
| The output of the project's setup, and of your `fleet run` | `jobs/` | You delete it |
| The handoff note, and copies of the plans and reports | Beside the worktree, and in `docs/plan/` of the repository | You delete them |
| The transcripts of the agent, and those Codex keeps of a review or a study | The home of each harness | The harness decides. Fleet deletes none |

The [copies made before an upgrade](#database-upgrades-and-rollback), in `backups/`, hold the whole database of that day. The newest of each version stays, five at most, whatever its age. So a copy can still hold a request that the prune deleted since.

**One order cannot be deleted.** No command does it, and the database refuses to delete a step. What you can remove today:

- **Requests, before the 30 days.** [`fleet thread prune`](cli.md#fleet-thread-prune---older-than-1d---dry-run---force---after-) takes 50 resolved threads at a time, forgets those resolved over a day ago, and says which ones it keeps and why. You cannot name one, and their questions stay until they are 30 days old. After an abandoned order, end its thread first with `fleet thread resolve`.
- **The reports of the reviewers.** Delete those in `orders/<order id>/` once the order is closed and none of its reviews runs. What they found stays in the database.
- **All orders at once.** With no agent at work, [remove the service](#remove) and its watchdog, delete `fleet.sqlite` with its `-wal` and `-shm` files, `backups/`, `orders/` and `jobs/`, then set the service up again. The threads, the questions, the tickets and the memory go too. The notes, the plans and the transcripts are elsewhere, as the table says.

### What an order sends to model providers

| When | What is sent | To the provider of |
| --- | --- | --- |
| A Linear ticket is [rated](linear.md), before it can become an order | Its text, its comments and your clarification, with the goal of the project and the paths of its repositories | The triage agent's model |
| Its agent works | The session: the request, and what the agent reads, runs and writes | The agent's model |
| A review runs | The request, the questions of its agent with what was answered, the change, any file of the checkout that the reviewer opens and, after a review that blocked, its objections | Each reviewer asked, whose model family did not write the change |
| A study runs | The order request, recorded evidence, outcomes and condensed parts of available Claude Code, Codex and Pi sessions. Also project names, recent commit titles and relevant past proposals, decisions, measures and findings | The model that Etabli names for it, and a fallback if needed |
| You opt into a paid [factory experiment](cli.md#test-a-proposal) | Synthetic tasks and controls, selected instructions, rules and tool use. The exported case excludes the private request, transcripts, project and paths. Review the selected rules separately | The provider for the Claude Code variants you chose |
| The Chief or the [decider](interlocutor.md#the-decider) answers about it | The questions of the agent, and what either reads to answer, such as the PR. The Chief can read `fleet order show` | The Chief's model |

Only a study is cleaned first, on this machine. It loses home folders, e-mail addresses, secrets of a known shape, and your login name when it is longer than three characters. The names of other people, of hosts and of projects can stay, and so can a secret of another shape ([ADR 0058](adr/0058-a-model-reads-the-traces-of-orders-and-its-owner-picks.md)).
