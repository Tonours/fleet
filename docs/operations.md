# Operations

fleet runs on each Mac as a launchd service. The herdr plugin installs its binaries (published or built from source) and keeps an installed copy outside herdr's folders. For the first setup, see [Install](install.md). For the usual failures, see [troubleshooting.md](../skills/fleet/references/troubleshooting.md). The optional [daily improvement job](daily-improvement.md) runs independently of the daemon.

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

The daemon logs to `~/Library/Logs/fleet/daemon.log`. Start there. It says why a configuration does not load, why a thread stays awake, why a wake failed. A failure that repeats is logged once in a row, not at every sweep.

Each refusal also leaves one line `friction <source> rule=<rule> [method=<m> | tool=<t>] caller=<kind> [session=<id>]` in `daemon.log`, so you can count refusals by rule and caller kind (`grep -E '^[^ ]+ fleet: friction (socket|hook) rule=' ~/Library/Logs/fleet/daemon.log`; `fleet logs daemon` shows only the last 50 lines). `source` is `socket` (a method refused: `rule` is `owner`, `owner-terminal`, `session`, `claim`, `bad-claim` or `handler`) or `hook` (`fleet hook` denied a tool: `rule` is `anti-poll` or `allow`). `caller` is `session`, `owner`, `unknown` or `unclassified` (the refusal came before the caller was classified). A line never holds a command, a path or a caller's text. A hook's report is self-reported: a hook that cannot reach the daemon within half a second is not counted, and a local process can send one no hook denied. A `tool` outside Claude's built-in tool names is counted as `other`. `ask` and `answer` authorization refusals (an agent that may not ask the callee, a session that is not the callee) are `refused` and counted; bad input stays `invalid` (or `error` for a missing or mistyped field) and is not counted.

Each entry fits on one line: a newline shows as ` ⏎ `, and an entry past 2000 characters is cut with `… (<n> more chars)`. A pane that fails to start names its subject: `pane session <id> for thread <thread> failed to start: <error>`, or `for agent <name>`.

When `gh` answers with the GitHub API rate limit, the log says once `gh: GitHub API rate limit reached; background reads pause until <time>`. For 15 minutes, the thread PR reads, your own PRs' pass and the PR reviews make no `gh` call. Commands you run still call `gh`.

## Health counters

`fleet metrics --since 24h` flushes and reads the daemon's health counters.
The log also reports calls taking at least 1000 ms, at most once per bounded
key per 60 seconds. These lines contain the key, duration and outcome only.

One recorder belongs to each daemon and is cloned explicitly into its call
paths. No global or thread-local recorder is used. The instrumentation is:

| Layer | Recorded paths |
| --- | --- |
| `host` | hc JSON-RPC calls (`terminal.*`, `server.status`, `agent.focus`); unknown methods become `other`. |
| `command` | Complete `exec_file` one-shots through hc, legacy Herdr, host idle commands, daemon Git/GitHub reads in threads/prune, asks, PRs and reviews, Linear curl/Keychain and Slack curl/Keychain/response URLs; persistent hc creation uses `.spawn`. |
| `socket` | dispatch of every registered daemon method, refusals and failed/unknown/malformed requests; unknown keys become `other`. |
| `board` | snapshot stages: `sessions`, `pane_states`, `threads`, `activity_signals` and `rest`; these measure board work, not additional host calls. |

These are layered observations, so a single hc request can produce a host
observation and a command observation. No args, output, environment values,
URLs, tokens or request IDs are used as keys. A recorder admits at most 32
binary basenames and 256 named keys overall; excess or invalid keys use the
category's `other`. The reserved `.spawn` suffix adds at most one process-spawn
key per admitted binary (plus `other.spawn`), sharing the same basename admission.
Each daemon has independent counters and reloads the retained admitted keys on
restart, so restarting does not bypass the key caps.
Standalone setup/service/CLI/watchdog processes have no daemon recorder.
Long harness one-shots and the separate bounded process-group GitHub
comparison used by `metrics` are outside `exec_file` and outside command
coverage. Persistent hc reads use a Send `CommandSpawnSink`:
it records only the real `Command::spawn()` duration and outcome under
`command.<basename>.spawn`, never the lifetime of the process. The sink holds
only bounded hour aggregates and its already admitted key; query, periodic
flush and close merge it even after the last caller was cancelled. One-shot
`exec_file` commands retain their complete-command duration.

The daemon stores the counters as UTC hour buckets with summed duration and maximum.
The daemon flushes them transactionally every 60 s, before a metrics query,
and before closing storage. It removes a pending batch only after commit;
a failed transaction retains it for retry without double counting. A flush
failure is returned by a query/close and logged by the periodic timer; it is
not a successful empty sample. A failed close leaves the connection open.
Buckets wholly older than 30 days are pruned; an intersecting hour remains.
Pending observations older than retention are discarded as well.

An abrupt daemon death can lose the unflushed last minute under normal
successful flushing. An ongoing storage failure or stalled daemon can extend
that gap; retained counters resume flushing after recovery. Graceful shutdown
flushes even before the first minute. The aligned `health.since`/`until`
coverage may include time outside the exact requested metrics window and
periods when the daemon was stopped. It is not proof of uninterrupted uptime.

## The service

The daemon runs as the launchd agent `com.tonours.fleet`. `fleet: setup` (or `bin/fleet-service setup`) installs it.

On SIGTERM the daemon stops its parts one after another within 12 s in total. A part still running at the deadline is logged and abandoned (`stop: step <name> still running after <n> ms, abandoned at the 12000 ms deadline`), the run is closed `clean`, and the last line names what was abandoned (`stop: done in <n> ms, abandoned <names>`). Each part gets at least 50 ms even past the deadline, so only parts that are really stuck are named. Steps over 0.5 s are logged too, so a slow stop can be traced to its step. The clean marker and the storage close follow the steps, within the plist's 20 s `ExitTimeOut`.

### What setup does

1. When `fleet.toml` is missing, it writes a starter one:
   - `timezone` from the Mac;
   - `runtime = "hc"` when herdr is not found;
   - `[binaries]`: `herdr`, `hc`, `herdr-app`, `git`, `gh`, `claude`, `codex` and `pi` when found, and `node` when a valid one is found, on `PATH`, `~/.local/bin`, `~/bin`, `/opt/homebrew/bin`, `/usr/local/bin` or fnm's default alias;
   - `[homes]` from `CLAUDE_CONFIG_DIR`, `CODEX_HOME` and `PI_CODING_AGENT_DIR` when set;
   - a commented `[host] idle` example.
2. When no agent exists and `claude` is configured, it writes `chief-of-staff` and `pr-shepherd` on Claude Code (`model: sonnet`, `--effort medium`, `--permission-mode default`). `pr-shepherd` gets `allow: ["Bash(fleet:*)"]`, and `chief-of-staff` the list in [Configuration](configuration.md#the-interlocutors-harness).
3. It loads the configuration, and stops on its errors.
4. It writes the plist: `<checkout>/bin/fleet-daemon`, `RunAtLoad`, `KeepAlive`, `ExitTimeOut` of 20 s, the log as stdout and stderr, a `PATH` made of the configured binaries' folders then the system ones, and `FLEET_CONFIG_DIR` and `FLEET_DATA_DIR`.
5. It unloads the old agent if loaded, and bootstraps the new one (`launchctl bootstrap gui/$UID`).
6. It waits up to 15 s for the daemon to answer `status`. Otherwise it puts the previous plist back and fails with `fleet setup: the daemon did not answer status on <socket> within 15000 ms; <outcome>; see <log>`.

Setup keeps existing configuration and agent files, so an upgrade leaves your `chief-of-staff.md` as it is ([Configuration](configuration.md#the-interlocutors-harness) shows how to update it). It refreshes the skill links and plist. It refuses before any write when a daemon outside launchd serves the socket (`fleet setup: a fleet daemon outside launchd already serves <socket> (pid <n>); stop it first`), or when it cannot tell what serves it.

When `[superagent.watchdog] enabled` is true, setup and every `activate` (so each `update`) then manage a second job, `com.tonours.fleet.watchdog`, after the daemon answers: its plist runs `<checkout>/bin/fleet watchdog` with `RunAtLoad`, `KeepAlive`, the same `FLEET_CONFIG_DIR` and `FLEET_DATA_DIR`, and its log in `~/Library/Logs/fleet/watchdog.log`. `setup` always restarts it, `activate` only when the plist changed, which a new snapshot does. When `enabled` is false, setup and activate unload the job and delete its plist when it exists, and `fleet: remove service` removes it too (a later `activate` does not bring it back while the daemon's plist is absent). Editing `enabled` in `fleet.toml` takes effect at the next setup or activate; until then a disabled watchdog exits and launchd restarts it about every 10 s. A job that fails to start is rolled back on its own (a job you loaded by hand from another plist is not restarted) and the command fails with `<launchctl error>; the watchdog job did not start; <outcome>`; the daemon keeps running and the next activation retries. A watchdog job you loaded by hand under the same label is replaced while it is enabled; remove its own plist copy so it does not return at login. The job is skipped under a `FLEET_SERVICE_LABEL` override. Its plist carries a `PATH` made of the configured binaries' folders and the system ones. On a linked checkout the plist path never changes, so `activate` leaves a running watchdog on the old build and only `setup` restarts it.

The daily improvement job (`com.tonours.fleet-improvement`) is not managed by `fleet-service`: it is installed and updated by `scripts/daily-improvement/install.mjs` (`stage`, `npm ci --ignore-scripts`, `activate`), and removed with its `rollback` command. See [Daily improvement](daily-improvement.md).

Run setup again when the plugin moves to a new folder or when you change `[binaries]` by hand. The plist pins both.

The launch agent runs with launchd's `Interactive` process type. `fleet metrics`
reports event-loop scheduling delays under `health.runtime.loop_delay` and the daemon
logs delays of at least one second. Every slow probe (at most one per second, so not rate limited like the first line) also logs `health: loop stalled <ms> ms; socket call <method> held one poll for <ms> ms` or `...; loop <name> held one poll for <ms> ms`, when the longest single poll since the previous probe lasted at least half the delay. The named loops are the daemon timers and sweeps (`prune`, `review_watch`, `ticks`, `tokens`, `exchange`, `threads`, `threads_prs`, `automations`, `briefs`, `ahead`, `ladder`, `decider`, `routines`, `interruptions`, `event_router`, `reviews`, `prs`, `linear`) and the Slack `slack_writer`, `slack_reader`, `slack_chief`, `slack_sessions` and `slack_sweep` loops, and the `pane_reaping` loop. Otherwise the line says no socket call or named loop poll accounts for it: an unnamed task (per-connection tasks, per-pane observation tasks, one-shot tasks) or a blocking call outside any poll held the thread.

A request that needs the caller's identity waits up to 7 seconds for any pending process scan to publish its discoveries. It starts no full scan. The daemon then reads the caller's parent and session ancestry synchronously. If the wait times out, the caller stays unverified. If a scan fails while Fleet tracks processes, verification stays unavailable between scans until a full scan succeeds or tracking ends. Calls that require verification, including `context`, return `unavailable` so the client can retry.

`fleet metrics` reports the wait under `health.runtime.caller_scan`. This is usually near zero when no scan is running. It excludes the ancestry walk. The `failed` and `timeouts` counters distinguish read failures from expired waits.

A configuration that breaks later makes launchd restart the daemon every 10 s. The log says why.

### Open-file limit

Before initializing its runtime or daemon state, `fleet-daemon` reads its inherited `RLIMIT_NOFILE` and raises the soft limit toward 4096, capped by the hard limit. It preserves a soft limit already at or above 4096 and never changes the hard limit. This applies to direct launches as well as launchd; it changes only the daemon's own limit, not launchd or the shell that started it.

Startup rereads the effective values and logs `open files limit: soft=<n> hard=<n>` to `daemon.log` (stderr for a direct launch). A hard limit below 4096 caps the soft limit at that value. If the OS refuses the raise, the daemon logs `warning: cannot raise open files limit to <n>: <error>`, reports the actual values from the reread, and continues startup. A failed read is logged as a warning instead of claiming an effective value. The target 4096 is not a measurement of the running daemon.

### Database upgrades and rollback

For the optional Fleet Desktop window, follow the [recovery sequence](desktop-rehearsal.md#return-to-the-previous-controls). Closing the window alone leaves the daemon, watches and already confirmed delegations running.

When it opens an existing database whose `user_version` is older than its schema, the daemon first writes a consistent copy (`VACUUM INTO`) to `backups/fleet.sqlite.pre-<ms>-v<from>` in the data directory and keeps the newest copy for each source version, at most five, never removing the copy it just wrote. If the copy fails, the migration does not run. A fresh or current database gets no copy. This is a safety net, not the rollback: the rollback below still needs the matching previous binaries. When `fleet setup` or an activation rolls back and the restarted previous daemon does not answer `status`, the message says so and points at this directory: a previous version refuses a database this one migrated, so stop the service and restore the matching `backups/fleet.sqlite.pre-*-v<from>` copy, where `<from>` is the schema version the previous binaries support.

Before installing a version with a new database schema, keep an SQLite online backup and the matching previous binaries. To roll back, stop the service and restore that database together with its matching binaries: an older daemon or watchdog refuses a database newer than its supported schema, so the daemon, CLI, watchdog and plugin move together. Do not lower `user_version` by hand.

The watchdog is also a database reader: `watchdog.rs::sweep_with_launchctl` opens through `storage/routing.rs::Storage::open_read_only`, which rejects any version other than its compiled schema. Updating only the daemon can strand an enabled older watchdog: on a schema mismatch the continuous watchdog logs the refusal and exits with code 3, so launchd's `KeepAlive` relaunches it on whatever binary is installed (launchd throttles the relaunches, 10 s by default, until that binary matches; the refusal is in `~/Library/Logs/fleet/watchdog.log` when the job comes from `fleet watchdog --print-plist`), while a transient open failure is retried in place. Restoring only a database main file can lose committed WAL rows even when `user_version` matches.

Inventory and retain these as one rollback generation, recording the resolved paths, hashes or commit and which jobs were enabled:

| Artifact | Locate and retain |
| --- | --- |
| Database | The effective `FLEET_DATA_DIR`, `fleet.sqlite`, and any `fleet.sqlite-wal` and `fleet.sqlite-shm`. Take a consistent SQLite online backup that contains the committed WAL frames. |
| Daemon and service | `~/Library/LaunchAgents/com.tonours.fleet.plist`, its effective `ProgramArguments`, environment and data directory, and its enabled state. Resolve the installed root rather than assuming the source checkout. |
| CLI | The effective `fleet`, `fleet-daemon`, `fleet-service`, `fleet-context-size` and `fleet-smoke-herdr` under the installed root's `bin/`, plus any other enabled reader. |
| Watchdog | The launchd job `com.tonours.fleet.watchdog` and its plist, which `setup` and `activate` install while the watchdog is enabled, plus any manually loaded watchdog job and its binary or script. |
| Plugin and mod | The resolved `~/.local/state/herdr/plugins/fleet/fleet.sh`, the plugin installation root and commit, `herdr-plugin.toml` and the installed app mod, `main.js` included. Old windows keep old code until reloaded. |

Rehearse on a populated scratch copy of the previous schema with the previous generation's binaries and plugin, its enabled watchdog included. Stop the relevant jobs and readers, make the online backup, activate the new complete generation, and verify `status`, the board, metrics, session and wake continuity and the new watchdog. Then stop the new jobs and restore the backup with its matching previous binaries, plugin and plists before restarting the previously enabled jobs. Move the failed database and its sidecars aside together before restoring, and never replay a failed generation's WAL over the restored main file. Verify the same sessions and wakes with the old readers. Repeat the paired procedure in production only after the rehearsal succeeds, and record the actual backup paths.

### Remove

`fleet: remove service` (or `bin/fleet-service remove`) unloads the agent and deletes the plist. Configuration and data stay. It does not touch the daily improvement job; remove that one with `node scripts/daily-improvement/install.mjs rollback --home <home>` ([Daily improvement](daily-improvement.md)).

`FLEET_SERVICE_LABEL` replaces the label `com.tonours.fleet`, for tests and rehearsals only.

## The herdr plugin

The plugin is the checkout itself (`herdr-plugin.toml`). Every action goes through `plugin/fleet.sh`, which finds the checkout, adds `/opt/homebrew/bin` and `/usr/local/bin` to herdr's minimal `PATH`, runs the binaries in `<checkout>/bin/`, and unsets `FLEET_SESSION_ID` so its owner actions are not refused.

| Action | Does |
| --- | --- |
| `fleet-setup` | Activates the plugin, then sets the launchd agent up. |
| `fleet-update` | Updates and activates the new version. |
| `fleet-remove-service` | Removes the launchd agent. |
| `fleet-jump`, `fleet-pause`, `fleet-resume`, `fleet-fresh`, `fleet-restart` | Run the CLI command of the same name. |

An action shows its last line as a herdr notification, with a sound only on failure.

At each herdr start, the `[[startup]]` hook links `plugin/fleet.sh` into the plugin's state folder (`~/.local/state/herdr/plugins/fleet/fleet.sh` by default). Herdr's own configuration can then run it without knowing where the checkout is. The hook then runs `activate`.

## Binaries

`sh plugin/fleet.sh build` puts five binaries in `<root>/bin/`: `fleet`, `fleet-daemon`, `fleet-service`, `fleet-context-size` and `fleet-smoke-herdr`. Every copy is made before any binary is replaced, so a failed build never leaves a mixed set. After a successful install it removes the binary of an older release that is no longer built from `<root>/bin/`.

### Prebuilt, from the dist branch

> [!NOTE]
> GitHub Releases offer [Apple silicon archives](development.md#release) for manual download. The plugin's automatic build lookup still uses `dist`. Publish that branch with `sh scripts/publish-dist.sh <commit>` when an exact-checkout prebuilt plugin install is needed. A cold source build can exceed the 600 s `fleet: update` allows.

The script builds with `$HOME` remapped to `/build`, so no local path reaches the binaries, and commits `dist` under the author and committer of the published commit. Before it pushes, it reads each binary with `strings` and refuses one that still holds `$HOME`, `/<user>/`, `/Users/` or a line of the deny file. The deny file is required: `FLEET_DIST_DENY`, `~/Library/Caches/fleet/deny` by default, one extended regular expression per line, matched without case, blank lines ignored. The script refuses to build without a term in it. The path check reads the raw strings. Before the deny check only, the optional allow file (`FLEET_DIST_ALLOW`, `~/Library/Caches/fleet/allow` by default) removes exact substrings: each line is a count, a tab and the text, and at most that many occurrences are removed per binary, in file order, so list a longer string before a shorter one it contains. A malformed line stops the script. The same pass lists every token that holds an `@` between other characters in the raw strings (quoted, bracketed and non-ASCII addresses included) and refuses any that the optional email file (`FLEET_DIST_EMAIL`, `~/Library/Caches/fleet/email` by default; one extended regular expression per line, matched without case) and the built-in `@example.invalid`, `@example.com`, `@example.org` and `git@github.com` do not allow. List the owner's public address there. Keep any private term, including one that only an old commit still holds, in the deny file, never in the repository.

The build fetches `dist` from `origin`. It never waits on a prompt: ssh runs in batch mode with a 20 s connect timeout, and a stalled transfer is abandoned after 30 s. It installs those binaries when:

- the root is a git checkout with no local changes to tracked files;
- `COMMIT` is its `HEAD`;
- `bin/fleet` runs on this Mac.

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
| `dist lacks <binary>`, `the dist binaries do not run here` | A broken publication. |
| `cannot create a temporary folder`, `cannot extract dist` | A local disk problem. |

A failed build leaves herdr on the installed version. A build error on a missing file under the target (`couldn't read …/out/…`) means the build cache lost files: delete the target folder (`~/Library/Caches/fleet/target`, or `target` in herdr's plugin state folder) and run `fleet: update` again.

## Installed copies and activation

herdr puts each installed version in a new folder and deletes the old one once no herdr process uses it. So the daemon never runs from herdr's folder. `bin/fleet-service activate` makes that work, one activation at a time (`<data dir>/.activate.lock`):

1. For an installed root, it copies the root without `.git` into `<data dir>/app/<commit>` and points `<data dir>/app/current` at it. It removes older copies, except the previous one and the one the plist runs. A linked root is used as it is.
2. It points the state link and the skill links at the active copy.
3. It sets the launchd agent up again on the copy, only when the plist names another daemon or the agent is not loaded.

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

In the same pass, in each `fleet:` workspace with an open session, it closes the tabs whose panes are all idle shells, such as a tab a thread opened for a command and left behind. A suspended job keeps its tab.

When a session ends, the daemon closes its workspace. If the workspace holds another pane than idle shells, such as one you split there, it closes only the session's pane: `pane session <id>: closed its pane <pane>, leaving workspace <workspace> to its other panes`.

A session's processes that outlive that close, such as a script cleaning up on SIGHUP or a detached child, get SIGTERM and 30 s to exit, then SIGKILL. A daemon stop sends SIGKILL at once, and so does a daemon start that finds a session's pane taken by another shell. The session stays open until they are gone, so a call from one of them still counts as the session's, and a resolve or a handover waits for them. A process still there 2 s after SIGKILL is logged: `pane session <id>: [<pids>] outlive SIGKILL`.

### Database

At start and every 24 hours, the daemon deletes what ended over 30 days ago: resolved threads not kept and their wakes, answered or expired questions and asks, settled proposals, old ticks (the last 10 per trigger stay), old reviews and briefs (the latest stay), ended sessions nothing names, and old daemon runs. It logs `storage: pruned <table> <n>, …`. A prune that fails, such as on a busy database, is logged as `storage: prune failed, retry next period: <cause>` and the daemon keeps running; the next period prunes again. Every other storage call still stops the daemon on a failure.
