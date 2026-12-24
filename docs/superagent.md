# Source routing, progress watchdog and Acting Ahead

Send source events to the right task thread, steer work from your terminal and
inspect a correction before you publish it. You choose which sources Fleet
observes and which ones may run work.

| You want to | Use |
| --- | --- |
| Send your Slack replies to a task thread | [Follow a source conversation](#follow-source-threads). |
| Change direction or stop a background command | [Steer and stop](#steer-and-stop). |
| Find where a message came from and who received it | [Inspect provenance](#inspect-provenance). |
| Route GitHub or Linear updates | [Choose a source policy](#opt-in-to-source-observations). |
| Check whether work is making progress | [Run an independent watchdog](#run-an-independent-watchdog). |
| Prepare and inspect a tested correction | [Configure Acting Ahead](#acting-ahead). |

The source router, watchdog and Acting Ahead executor are disabled by default. Their evaluations require a Claude `chief-of-staff`, or a Pi one with an
`allow` list. These evaluations have no tools, MCP servers or agent identity,
and the router and Acting Ahead evaluate in a fresh empty folder.
Your ordinary task threads can still use Claude Code, Codex or Pi.

Fleet validates source policy, recipients and process actions in code. A model returns data and cannot grant itself permission to start work or publish. Command syntax and caller permissions are in the [CLI reference](cli.md#source-routing-commands), and configuration changes follow the [configuration workflow](configuration.md#change-the-configuration).

## Follow source threads

```sh
fleet thread follow <thread> --source slack --key D012345678:1793560000.000001
fleet thread handback <thread> --source slack --key D012345678:1793560000.000001
fleet thread follow <thread> --source github --key owner/repo#42
fleet thread follow <thread> --source linear --key TEAM:TEAM-42
```

The key of a Slack conversation is its ID and the root message timestamp. A
Fleet thread can follow several conversations, and several threads can follow
the same conversation. Subscriptions belong to the thread and survive rotation
and daemon restarts. Only working, blocked or sleeping recipients get messages.

You and the chief can manage subscriptions. A coordinator controls its own
workers, a specialist the threads its sessions started, and a current worker
session controls itself. For Slack, a worker or
coordinator can only bind a root whose daemon-owned post belongs to the target
thread. Only you and the chief's exchange pane bind a chief conversation root. GitHub and Linear
subscriptions may carry context across projects within your source policy.
They grant no new permission to act on that context.

With an explicit Slack auto policy, the owner replying in a Slack root linked by
`slack_posts.thread` follows that Fleet thread implicitly. Without that opt-in,
legacy Ready-post replies continue to reach the chief. A handback persists a false subscription to
suppress that link. Explicit subscriptions, including a worker following its own post, override the
legacy chief route for that root even without an implicit-link policy. Existing
question posts retain answer precedence. Other members, shared channels and
channel context keep their existing admission rules.

Delivery records the source receipt and recipient asks in one transaction.
The recipient snapshot, keyed by source/root/message/thread, survives retries.
These owner inputs stay queued during pause and have no automatic deadline.
When no recipient remains before delivery, the message returns to the chief.

## Steer and stop

```sh
fleet thread steer <thread> --request 'Use the existing parser instead'
fleet thread steer <thread> --request-file /absolute/path/to/direction.txt
fleet job stop <job-id>
```

Run `steer` from your terminal outside Fleet panes or the chief's exchange pane, or ask the chief in a Slack DM or in Fleet Desktop. The specialist that started the thread, and a coordinator for its own workers, can steer it too, under their own name. Other Fleet sessions use
`fleet ask thread` instead.

An owner request can enter a working Claude thread after the input box
is verified empty. Blocked and unknown panes refuse input; Pi and Codex retain
idle delivery, as do chief, specialist and coordinator requests. The exchange pane is unaffected. Current-session and pause checks
run again after asynchronous inspection. A job stop checks thread authority,
kills its process group, and produces one `job-done` wake. Resolving the thread
takes precedence and suppresses its completion wake.

## Inspect provenance

```sh
fleet context --thread <thread>
fleet context --event <event-id>
```

The positional project selector still works. These selectors expose source identifiers, recipient asks and recent session identifiers to their
current recipients and controllers. Tainted one-shots cannot read owner input
through recall, ask-result or the context ask list. The owner and trusted chief
also see the latest 20 admitted receipts in `context.sourceEvents`. Event
summaries carry `fleet context --event` spill pointers. Existing PR/Linear owners
keep their built-in wakes; the optional router does not dispatch them again.

## Opt in to source observations

Add the following to `fleet.toml` through the usual configuration workflow:

```toml
[superagent]
version = 1
router = false

[superagent.sources.github]
mode = "observe"
admission = "candidate"
allow = ["owner/repo"]

[superagent.sources.linear]
mode = "observe"
admission = "candidate"
allow = ["TEAM"]
```

Merge these blocks into your `fleet.toml`, then reload through the [configuration workflow](configuration.md#change-the-configuration). Keep `router = false` while you inspect observation receipts. To deliver events, change the source to `mode = "auto"`. Set `router = true` only when unmatched events should be evaluated for delivery to an active thread.

GitHub and Linear are off when omitted. Existing Slack business routing is kept
when its policy is omitted, except that implicit pass-through needs an opt-in.
For explicit owner-message admission and implicit links, add:

```toml
[superagent.sources.slack]
mode = "auto"
admission = "explicit"
allow = ["D012345678"]
```

Question answers, existing pause/resume commands and topo retain their control
paths. Authentication stays at each source's code gate; source policy never
accepts non-owner Slack members. Slack `observe` records without delivering to a thread; chief, mentions and
owner commands keep their routing. Off or non-admitted keys retain the legacy
route. Observe receipts prevent replay from becoming pass-through after a policy
change, including a crash before the inbox receipt. `allow` is required for active sources and matches an
exact source key or its `:` / `#` child, never an arbitrary prefix. Admission
is `explicit`, `candidate`, or `ignore`; mode is `off`, `observe`, or `auto`.
Current proactive GitHub/Linear inputs are candidates; authenticated owner Slack
messages are explicit requests. Native PR wakes retain their existing contracts.

In the proactive pipeline, Observe records without delivering or running a
router model. Legacy Slack chief and command routes still run. Auto delivers
subscribed events directly. With `router = true`, unmatched auto events are evaluated in
batches of at most ten, every 30 seconds. The evaluator can suggest delivery to
an existing active thread or ignore an event. Code validates the complete batch,
checks policy and source liveness, and persists the resulting asks atomically.
Malformed results fail the batch; an interrupted evaluation is retained for
inspection and is not replayed automatically. Changing observe to auto does not
retroactively promote old observation receipts.

The opt-in pipeline revises ADR 0003 and keeps no long-lived global LLM session. The chief reads all admitted receipts by reference, pass-through deliveries included, without a prompt for each.

## Run an independent watchdog

```toml
[superagent.watchdog]
enabled = true
recover = false
restart_daemon = false
restart_stalled_daemon = false
interval_seconds = 60
stale_seconds = 600
confirmations = 2
max_recoveries = 3
```

```sh
fleet watchdog --once
fleet watchdog
fleet watchdog --print-plist
```

The standalone `fleet-watchdog` binary accepts the same options. The last
command, on macOS only, prints an optional launchd definition for the executable that was invoked
(`fleet watchdog` or the standalone binary); it installs nothing. `fleet-service
setup` and `activate` install the job themselves while `enabled = true` (see
[the service](operations.md#the-service)); print the definition only for a manual
install. Enable the watchdog before loading a definition, since launchd keeps the
job running. Keep it separate from the daemon's job and use the same config/data
directory variables.
The definition writes stdout and stderr to `~/Library/Logs/fleet/watchdog.log`
(the daemon's `daemon.log` folder), where a schema-skew exit or an open error is
visible (`~/.local/state/fleet/watchdog.log` for the systemd unit of Linux). Create that folder first if the daemon has not. A job installed from an
older definition has no log keys: print the definition again and reload the job.

The observer opens Fleet's SQLite database read-only with `query_only`, exact
schema-version equality and live WAL visibility. It never migrates Fleet state.
Its observations and claimed reports go to its private `watchdog.sqlite` file.
A missing or unopenable database (a WAL without its `-shm` file right after a
daemon stop, for instance) is retried at the next pass of a running continuous watchdog (`--once` and a missing data directory at startup exit with code 1). A database on another
schema version than the watchdog's build makes the continuous watchdog exit with
code 3 after a graceful stop, so its launchd job or systemd unit restarts it on
the binary now installed. Cleanly checkpointed
databases are readable without sidecars. Lost WAL frames are detectable only when
their absence changes the schema version; a main-file-only copy may pass that
check while missing recent committed rows. Preserve sidecars or use a backup
checkpointed by the producer. The observer does not checkpoint or use immutable
snapshots; SQLite may create coordination sidecars during a read-only open.

At least two time-separated observations and the configured evaluation interval
are required. A state or lifecycle timestamp change resets the confirmation
series, while the same session retains its unavailable-evaluation hold. A long
evaluation alone does not reset other threads' observations. The model sees bounded, redacted pane text, task metadata and tool
activity; changing tools still allows a judgment of repetitive work. `unknown`
and evaluator failures cause no recovery. Three unavailable evaluations hold that
session until inspection or a session change. Successful judgments keep observation
armed. Paused Fleet skips reporting and recovery. The daemon's
[idle ladder](threads.md#idle-ladder) skips its own handover for a thread the
watchdog recovered in the last 24 hours.

`watchdog-report` is a narrow socket method for an OS owner process. Chief,
worker and unknown sessions are refused explicitly, even though the chief acts
as the owner for other commands. The daemon checks the reported observation count and timestamps against its
configured interval, then re-reads the current lifecycle and rejects changed
sessions. Screens and the clock-derived stalled flag remain evidence for the
model; they are not staleness keys. Observation evidence comes from the trusted
owner process, not from model output, and is not an isolation boundary against a
compromised owner-UID process.

The default action is a question about the thread. It goes to the
`chief-of-staff` first when one is configured, and to you directly otherwise. With
`recover = true`, only failed or idle/gone threads can be handed over through
the existing guarded lifecycle. A working or blocked pane is escalated. Existing
breaker stop answers and open questions hold recovery; a persisted per-thread
daily recovery breaker adds a ceiling of at most five (three by default).
Repeated reports are deduplicated before any recovery call.

The watchdog probes daemon liveness on its own schedule. With
`restart_daemon = true`, it requests a launchd start when the recorded daemon is
dead. `restart_stalled_daemon = true` separately enables a managed restart for
a daemon that stays alive through repeated status timeouts. The continuous
watchdog verifies the socket peer, process birth, current database run, launchd
PID, and the config and data paths recorded in the launchd job. Run `fleet-service setup`
to refresh older daemon plists before enabling this option; it also installs the
watchdog job. The watchdog rechecks
liveness and authorization before asking launchd to replace the fixed Fleet job.

On Linux, systemd already starts a dead daemon again after 10 s, so
`restart_daemon = true` starts nothing there: the watchdog reports the dead
daemon, and says so when its unit is stopped, which only you undo.
`restart_stalled_daemon = true` makes the same checks against the systemd unit
of the daemon, then restarts it only if it still runs.

A healthy response clears the pending observations. The watchdog applies the configured
confirmation window, one forced restart per run, a ten-minute cooldown and the
configured daily recovery limit. It records failed actions for inspection.

## Acting Ahead

![Animated diagram: CI fails on main, fleet reproduces it in a sandbox, a model drafts a private fix, the same test must pass, you read the diff and publish a draft PR.](../assets/docs/acting-ahead.gif)

Acting Ahead prepares a correction without editing your source checkout or handing the task to an ordinary pane thread. It runs in its own native executor, disabled by default. The following configuration only records observations.

You need `sandbox-exec` on macOS or bubblewrap on Linux, GitHub CLI, a Claude `chief-of-staff` (or a Pi
one with `allow`) and an existing repository in a Fleet project's `repos`. Replace the earlier GitHub
source block with the one below; do not add a second table with the same name.

```toml
[superagent.sources.github]
mode = "observe"
admission = "candidate"
allow = ["owner/repo:ci", "owner/repo:issue"]

[superagent.ahead]
enabled = true
publish = false
daily_limit = 1

[[superagent.ahead.rules]]
repo = "owner/repo"
path = "/absolute/path/to/configured/repo"
mode = "observe"
ci = true
issue_label = "fleet-ahead"
command = ["/bin/sh", "tests/reproduce.sh"]
failure_contains = "expected result"
files = ["src/value.rs"]
read_paths = []
timeout_seconds = 600
```

The path must be one of the project's configured repositories and its origin
must name the exact GitHub repository. `ci` and `issue_label` are independent
triggers; at least one is required. CI must be a completed failed run on the
current default-branch head, from that same repository. An issue must still be
open with the configured label; pull requests are excluded. Source identifiers
use `owner/repo:ci:<sha>` and `owner/repo:issue:<number>`; these cannot overlap
ordinary PR identifiers. Both the source policy and the rule must be Auto to
execute. A scope with no potentially admitted trigger is not polled. Resolving an
exact CI-SHA allowlist may still require the default-head read; the CI list and
execution are skipped when that head is not admitted. Off does not poll or execute; Observe records without a model or tests.
Restarting with Auto does not promote an old observation automatically.

Start in Observe and inspect `fleet ahead list`. To run a candidate, set both
the GitHub source policy and its rule to Auto, reload the configuration, then
explicitly retry an observed job or wait for a new source generation. Keep
`publish = false` until you want to allow publication from your owner terminal.

In Auto, Fleet clones into a private bare Git directory under its data directory.
It exports the pinned tree to a temporary directory, runs the exact configured
command in a sandbox of the system, and requires a complete ordinary nonzero exit
with the configured failure marker. Spawn errors, signals, timeout, cancellation,
output overflow and an already passing baseline are not reproductions. One
attempt at a time and the rolling daily limit are enforced in SQLite, including
failed and cancelled attempts across daemon restarts.

An anonymous tool-less evaluation on the chief's model receives bounded source
and reproduction logs and returns closed JSON replacements for the exact configured tracked
regular UTF-8 files. Native code validates those paths and contents, constructs
a private immutable Git candidate without hooks, filters or repository config,
and runs the same command on a fresh export. Confirmation requires success,
unchanged tracked contents and executable bits, plus a still-current source,
head and policy. The source checkout and its untracked files are never a test
workspace. Source receipt recall includes its shadow job via `context --event`.

```sh
fleet ahead list
fleet ahead show <shadow-id>
```

`show` includes a bounded base-to-candidate diff/stat, its exact SHA and a
truncation flag; inspect the private Git directory for the full change when
truncated. Inspection works during pause and retains metadata if an artifact is
missing. Publishing the branch can trigger the repository's `on: push` CI on
model-authored code, so inspect the candidate before publishing.

| Command | Use it when |
| --- | --- |
| `fleet ahead cancel <shadow-id>` | Discard or interrupt unpublished candidate work before the publication claim. |
| `fleet ahead retry <shadow-id>` | Re-admit an observed, not-reproduced, failed, interrupted or cancelled job under current policy and source state. The daily counter stays. |
| `fleet ahead settle <shadow-id>` | Settle an `unknown` publication from GitHub (read only): `published` when exactly one PR exists, `failed` when neither PR nor branch exists. A branch without a PR or an ambiguous lookup stays `unknown`. |
| `fleet ahead publish <shadow-id> --head <confirmed-candidate-sha>` | Publish a confirmed candidate after inspection, with `publish = true` and the exact candidate SHA. |

Run all `ahead` commands from your owner terminal outside Fleet panes. The
daemon requires `Caller::Owner`, and refuses tracked Fleet sessions and
registered native shadow processes. An ordinary worker that escapes session
tracking with `setsid` can reach the existing Owner fallback. Processes with
your OS identity are trusted; this is not separate-account isolation.

Cancel can discard a confirmed unpublished candidate. It interrupts tracked
native roots/groups, observed descendants and the model session before the
publication claim. Once claimed, publication settles as published or unknown.
Cancel cannot undo a push or a draft request. Unobserved
double-fork/setsid descendants can escape process sampling and keep running until
they exit; they retain the sandbox and can write only their own phase's export
and runtime. Separate-account/container resource containment is not provided.
Retry explicitly re-admits an observed, not-reproduced, failed, interrupted or cancelled
job against current policy and source; it does not reset the daily counter.
Pause interrupts native commands and prevents confirmation/publication. A model
evaluation already in flight may finish or time out before the job settles;
its result still cannot confirm or publish while paused. A daemon crash
retains running jobs as interrupted and ambiguous publication as unknown;
neither is replayed automatically. Birth-matched native process records support
reaping on restart, and an unreaped process blocks new shadow execution.

Publication additionally requires `publish = true`, a confirmed immutable
candidate, the exact owner-supplied SHA and a current source/head/policy. Fleet
first records its publication claim, then uses a create-only Git ref lease to
push that exact candidate to its fixed `fleet-ahead/…` branch and requests one
draft PR with fixed repository/base/head. A preexisting branch is refused.
Repeated successful publication returns its receipt; an ambiguous failure is
`unknown`; the owner settles it with `fleet ahead settle`, which only reads
GitHub, and it is never retried blindly. A
renamed or transferred repository also settles as unknown when its returned PR
URL no longer matches the configured repository. There is no merge command or
automatic publication path. The ordinary event router's
schema still rejects `start`, `ahead`, `publish` and `merge` suggestions.

The sandbox denies network and IPC access, including Fleet's socket. It clears
inherited credentials and Fleet identity, permits writes only in the generated
export/runtime directories and keeps native Git metadata outside them. Optional
absolute `read_paths` allow toolchain reads; protected repository roots, Fleet
data and known credential/profile paths remain denied after those grants.
Configured harness homes and Fleet's log directory are protected too. The known
credential deny list is best-effort: a read grant can expose other unrecognized
private files. Use narrow toolchain/cache paths rather than broad home subtrees.
Metadata reads are scoped to the
granted roots, narrow OS bootstrap paths and ancestor metadata; temporary
ancestor directory contents are not admitted; the filesystem root and OS runtime
directories remain readable for bootstrap. Moving above the owned workspace
can make
`pwd` fail because the parent cannot be enumerated. This is not separate-account
isolation from a compromised owner process.

On Linux bubblewrap builds the sandbox from what it needs only: the system's
programs and libraries, the `read_paths`, the export and the runtime directory.
Nothing else of the host exists there, so `HOME` and `/run` are absent, `/etc`
holds only the loader cache, the alternatives, the time zone and what
`read_paths` grants, and it has its own `/tmp`, `/proc` and `/dev`. A
`read_paths` entry that is a
protected path, lies inside one, or overlaps `/tmp`, `/var/tmp`, `/proc`, `/dev`,
`/run`, `/sys` or the temporary directory fails the attempt. A protected file is
hidden as it is when the command starts: one that is replaced during the run,
inside a granted folder, can be read from then on.

Native Git/GitHub clients use the
owner's existing authentication outside the test sandbox, with native process
tracking; no credentials are installed or modified.

The executor requires `/usr/bin/sandbox-exec` on macOS or `/usr/bin/bwrap` on
Linux, with unprivileged user namespaces allowed, an existing Claude chief (or a Pi
one with `allow`) and GitHub CLI. There is no unsandboxed fallback. Commands must work offline with
explicit toolchain paths. Tracked files are bounded to 64 MiB each and 256 MiB
per tree; editable files to 512 KiB each, command output to 1 MiB. Gitlinks are
not initialized, non-UTF-8 paths are refused, and archive attributes that change
the exported tree fail preparation. Arbitrary project toolchains have not been
validated. Temporary export/runtime paths are retained in attempt receipts for
inspection; no automatic cleanup of user paths occurs. Source receipts, shadow
jobs and attempts are retained indefinitely for deduplication and provenance.
Each attempt also retains an independent bare clone, archives and exports, so
disk use grows with the repository and attempt count; cleanup is manual.
A still-open labelled issue can generate a new candidate on each default-head
change, including after an earlier candidate was published. Daily limits and
explicit owner publication still apply. CI admission accepts any failed
workflow on the current default head, including workflows triggered by outside
comments or issues. A label applied automatically by an issue template can also
let outside users trigger a run. Either path can spend your quota and supply
untrusted model input. Neither authorizes publication.

