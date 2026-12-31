# Development

fleet is one Rust crate, `crates/fleet` ([ADR 0012](adr/0012-fleet-is-one-rust-build.md)). It builds five installed binaries (`fleet`, `fleet-daemon`, `fleet-service`, `fleet-context-size`, `fleet-smoke-herdr`) and `fleet-watchdog`, the independent observer ([superagent.md](superagent.md)), which `fleet-service setup` runs as `fleet watchdog` when it is enabled. The desktop window is a separate build in `app/desktop` ([Fleet Desktop](desktop.md)).

Work on a linked checkout ([Install](install.md#1-install-the-plugin)), so the daemon runs what you build.

## Requirements

- macOS 14 or later, the oldest that Playwright's Chromium supports, with the Command Line Tools (`xcode-select --install`). Fleet itself runs from macOS 11.
- A stable Rust toolchain with `rustfmt` and `clippy`. macOS builds also use `xcrun swiftc`, `sips`, `iconutil` and `codesign`, supplied by macOS and its Command Line Tools.
- node 24 with its npm: the fakes in `crates/fleet/tests/fixtures/*.cjs` run on it.
- [jq](https://jqlang.org/download), which macOS 15 and later include.
- [cargo-nextest](https://nexte.st), which runs the Rust suite: `sh scripts/install-nextest.sh` puts the version of CI next to `cargo`. It uses `curl` and `shasum`, which comes with Perl.
- On Linux, a C compiler, `pkg-config`, OpenSSL's development files and bubblewrap: `sudo apt install build-essential pkg-config libssl-dev bubblewrap` on Debian and Ubuntu. The suite also uses `/usr/bin/perl`, `python3` and `unshare`, and needs unprivileged user namespaces. Ubuntu blocks them since 24.04: `sudo sysctl -w kernel.apparmor_restrict_unprivileged_userns=0` allows them until the next boot.
- On a minimal Linux, the system libraries of Playwright's Chromium too. After `npm ci` in `app/desktop`, run `npx playwright install-deps chromium` there: it uses `sudo` and `apt`.

## Code map

You work in one crate, `crates/fleet`. The entrypoints are in `src/bin/`; the daemon owns state, and the CLI calls its Unix socket.

| Source under `crates/fleet/src/` | Owns |
| --- | --- |
| `daemon/daemon.rs`, `daemon/socket.rs` | Startup, service wiring, the socket server and the stop. |
| `daemon/methods.rs` | The socket methods: name, access and handler of each. |
| `peer/` | Native peer credentials, process ancestry and caller classification. |
| `storage/db.rs`, `storage/db/` | SQLite records and the `Storage` handle in `db.rs`; `db/migrations.rs` holds the migration list; the `Storage` methods sit in one `db/` file per area (sessions, asks, questions, proposals, ticks, threads, queue, Slack, events, reviews, wakes) beside the older per-feature files (journal, relays, series, and so on). |
| `config/` | TOML and Markdown loading, schema validation and startup checks. |
| `daemon/threads.rs`, `daemon/threads/` | The thread types, constants and parsers (`threads.rs`); the `Threads` methods by responsibility: worktrees and placement, worker starts and the queue, launch and wakes, PR sleep and sweeps, rotation, handovers, resolve and done, cleanup. |
| `daemon/exchange.rs`, `daemon/decider.rs`, `daemon/asks.rs` | The chief's pane, one-shot decisions, asks and questions. |
| `daemon/ticks.rs`, `daemon/callees.rs`, `daemon/effects.rs` | Scheduled runs, asked agents and proposal execution. |
| `daemon/jobs.rs` | Long commands and project setup outside pane turns, logs, completion wakes and cleanup. |
| `daemon/linear.rs` | Assigned-ticket intake, triage and coordinator tasks. |
| `daemon/prs.rs`, `daemon/pr_overview.rs`, `daemon/reviews.rs`, `sources/review_watch.rs`, `sources/watcher.rs` | Your PR poll and notices, the board's pull request groups, fleet's local review reports and the external review watch. These are separate paths. |
| `daemon/slack/` | Socket Mode, command routing, chief runs, notifications, redaction and delivery recovery. |
| `daemon/interruptions.rs`, `daemon/brief.rs` | herdr notifications, stuck-work events and return briefs. |
| `harness/`, `runtime/`, `host/` | Harness arguments, output and transcript parsing; the pane runtime adapters (`runtime/herdr.rs`, `runtime/hc.rs`); process liveness and machine idle time. |
| `board/`, `cli/` | The `fleet topo` text and JSON, and command parsing. |
| `control/` | The `fleet control` cockpit: tabs, journal, activity series and deciding with a `seen` token. |
| `service/`, `paths.rs` | Setup, activation, updates, the service on launchd or systemd, and default paths. |

`plugin/fleet.sh` and `herdr-plugin.toml` connect that build to herdr. `app/mods/fleet` is the herdr app mod, which draws the spaces list, a bar of what waits on you and the window that answers it.

### Enforcement boundaries

Fleet checks socket callers by process identity and ancestry. Model tools and direct GitHub commands have separate authority. The table covers native `[reviews]` observers, child code workers and live top-level coordinator panes. Worker and coordinator rows describe a code thread with a branch and a profile that supplies local tools. A coordinator running a discussion has no assigned branch. A project's profile can narrow the tools available to any pane.

| Role and harness | Read repository | Write worktree | Push own branch | Submit GitHub review | Answer plan | Merge |
| --- | --- | --- | --- | --- | --- | --- |
| Observer · Claude | Harness-enforced, checkout file tools | Harness-enforced deny | Harness-enforced deny | Harness-enforced deny | Daemon-enforced deny | Harness-enforced direct deny, daemon-enforced socket deny |
| Observer · Pi | Unavailable, diff on stdin | Harness-enforced deny | Harness-enforced deny | Harness-enforced deny | Daemon-enforced deny | Harness-enforced direct deny, daemon-enforced socket deny |
| Observer · Codex | Unavailable | Unavailable | Unavailable | Unavailable | Unavailable | Unavailable |
| Worker · Claude, Pi, Codex | Harness-enforced, profile permits | Harness-enforced, profile permits | Instruction, own branch | Instruction, no self-review | Daemon-enforced deny | Instruction, no direct merge, daemon-enforced socket deny |
| Coordinator · Claude, Pi, Codex | Harness-enforced, profile permits | Harness-enforced, profile permits | Instruction, own branch when assigned | Instruction, task-dependent | Daemon-enforced deny | Instruction, no direct merge, daemon-enforced socket deny |

How to read the table:

- *Harness-enforced*: the tools available to the model in that invocation.
- *Daemon-enforced*: a checked socket operation.
- *Instruction*: a session with suitable tools and the owner's credentials can perform the operation directly.
- *Unavailable*: the role cannot perform it. Pi can review the supplied diff without repository access. Fleet refuses to start a native Codex observer.

**Panes.** The plan gate asks workers to wait for the owner before editing, and only the owner's authenticated answer settles the plan. Coordinators can decide ordinary worker questions through the socket. The Claude hook and Pi guard cover particular commands in panes; Codex uses its configured sandbox. None of the three pane launchers issues branch-scoped GitHub credentials.

**Native reviews.** Fleet selects the tool set immediately before it spawns the configured binary:

| Harness | Tools of the observer |
| --- | --- |
| Claude | `Read,Glob,Grep`, restricted mode, safe mode, empty settings sources and strict empty MCP configuration. Restricted mode confines file tools to the working directory. It gets no file tools when a checkout is unavailable. |
| Pi | None: the diff comes on stdin, with all tools, extensions, MCP, skills, project-local configuration, context files and prompt templates disabled. Its standard file tools accept paths outside the worktree, so Fleet skips the checkout. Fleet checks the installed Pi's command-line capabilities in its own directory before supplying the PR. Pi keeps an explicitly configured provider, its model and its thinking level. |
| Codex | Refused, and the refusal is recorded: its shell sandbox alone leaves other tool and MCP configuration outside its boundary. |

- The observer runs as the daemon user. Fleet removes `GH_*`, `GITHUB_*` and `FLEET_*` from its environment and supplies no shell, command runner or publishing tool. Diff-only sessions start in a disposable empty directory.
- A macOS sandbox denies it outbound Unix socket connections, except the system name resolver socket (`/private/var/run/mDNSResponder`) so the provider's hostname lookups work. The rule covers descendants across daemon restarts, public Fleet status reads included. On Linux a seccomp filter refuses Unix sockets to the same processes, with no exception: names are resolved over the network. A provider that needs a Unix-socket proxy is incompatible with this observer.
- This is tool restriction, with no separate OS account or scoped GitHub token: provider authentication and the operating-system account still exist. Administrator-managed policy and installed harness binaries remain trusted.

**Requested reviews.** The owner, the live chief pane or the Desktop turn of the owner can invoke `fleet review`, and authenticated Slack review requests enter the same route. Workers, coordinators and native observers cannot use its owner authority.

- With the review watcher (`review-watch`, whose `owners` file lists the GitHub orgs it watches), `request_watcher_review` uses the daemon's GitHub login to request the owner as reviewer on another author's PR, after it verifies the head, the watcher state and existing requests. The external watcher may later publish its own verdict.
- The explicitly requested council discussion can publish through its own executor.
- The native observer only returns text, and Fleet writes its report locally.

Registered proposal effects, Linear state changes and requested reviews have distinct executors. See [Review routes](agents.md#fleets-own-reviews), [Plan gate](threads.md#the-plan-gate) and [Slack review requests](slack.md#commands-in-a-mention).

## Checks

From a new clone, once the [requirements](#requirements) are there:

```sh
git clone https://github.com/Tonours/fleet.git
cd fleet
sh scripts/check.sh
```

The script runs the commands of CI as CI writes them, cheapest first: the format, the helper scripts, clippy, the desktop interface, its native window and its package, then the whole Rust suite. It downloads the npm dependencies and Playwright's Chromium. It stops at the first failure and prints the command to run alone. The secret scan, the visual comparison and the Android package stay in CI.

Each system leaves the checks of the other to CI. On Linux it builds the native window when the packages that the [desktop CI job](../.github/workflows/desktop.yml) lists are installed, and reads the package when `dpkg-deb` is there. Its last lines say what it left out. CI runs the desktop checks for every pull request, and [on `main`](#ci).

While you work, run the test file of what you change: `cargo nextest run --test <file>` or `cargo test --test <file>`, or `npx playwright test tests/<name>.spec.ts` in `app/desktop` after `npm run build`.

`cargo run --bin fleet-daemon` runs the daemon in the foreground. `sh plugin/fleet.sh build` builds a checkout with local changes from source, then `fleet restart` runs it.

### CI

[`ci.yml`](../.github/workflows/ci.yml) runs on each pull request and each push to `main`:

| Job | Runner | Runs |
| --- | --- | --- |
| `node` | Ubuntu | `node --test scripts/*.test.mjs scripts/daily-improvement/*.test.mjs`, the helper scripts. |
| `format` | Ubuntu | `cargo fmt --check`. |
| `linux-lint` | Ubuntu | `cargo check --locked -p fleet --lib`, then clippy as on macOS. |
| `linux-tests` | Ubuntu, two machines | The Rust suite, half on each machine, and the doc tests. |
| `linux` | Ubuntu | Passes when the Linux lint and both halves passed. |
| `macos-lint` | Ubuntu | `cargo clippy --locked --all-targets -- -D warnings` for macOS. |
| `scope` | Ubuntu | `scripts/mac-scope.sh`: whether the change needs the Macs, as below. |
| `macos-build` | Ubuntu on ARM | Compiles and links the Rust suite for macOS. |
| `macos-tests` | macOS, three machines | The Rust suite, a third on each machine. |
| `macos` | Ubuntu | Passes when the macOS lint and the three thirds passed. |
| `gitleaks` | Ubuntu | A pinned secret scan of the checked-out history. |

How the suite runs there:

- [cargo-nextest](https://nexte.st) runs each test in a process of its own, twice as many at a time as the machine has cores. A test must not count on another one, on an idle machine, or on a `static` that another test filled. One that takes three minutes is stopped and named. A test file writes `#[path]` above each of its modules but `common`, and starts its own binary again with the arguments of `common/again.rs`.
- `scripts/test-crates.mjs` groups the files of `crates/fleet/tests` in one crate per core, which compile in half the time of one program per file. A new file joins a group without being declared. In a group `router::finds_a_channel` of `tests/slack.rs` is called `slack::router::finds_a_channel`: repeat it with `cargo nextest run --test slack router::finds_a_channel`.
- The compiled dependencies come from a cache. Fleet itself is always compiled from the checkout, and `release.yml` reads no cache. A run without the cache takes about half a minute more.
- GitHub gives the account five Macs at a time, so a Mac only runs the tests. `macos-build` compiles them on Linux with stable Rust and the linker that comes with it. `scripts/macos-from-linux.sh` stands in for Apple's tools with what a Mac recorded before (`scripts/apple-files.sh`): the notification app, SQLite, `ring`, and the names of the system libraries and symbols that Fleet uses.
- When there is no record, after a change of `build.rs`, of `app/notifications` or of the dependencies, or when the link meets a new system symbol, each Mac compiles the suite and the first one records again. The run takes about three minutes more, and the next one is fast. The verdict always comes from the Macs.

A pull request takes a Mac only for what it touches, and Linux runs everything for every change:

- When it changes nothing outside `app/desktop`, `docs` and the Markdown files at the root, no Mac runs the Rust suite.
- When it changes nothing outside `crates`, `plugin`, `skills`, the Cargo files at the root and those same words, no Mac runs the interface tests. `native` still builds the window there, and reads through a restart of the changed daemon.
- When it changes words only, no Mac runs at all.
- Any other path, such as a workflow or a script, needs both. `scripts/mac-scope.sh` holds these lists.

A run on `main` has everything on both systems. A fault that only a Mac shows, in a part that a pull request does not touch, thus appears on `main`.

Deliver a commit whose CI run passed, `macos` and `linux` jobs included. A new commit cancels the PR's earlier run.

On `main`, a run that has started goes to its end and the newest commit waits for its turn, in one queue for `ci.yml` and another for `desktop.yml`. When several pull requests are merged in a row, a commit between those two can thus miss one run or both, and its signed APK with the second. To check it, re-run all jobs of its cancelled run once nothing waits: it would take the place of what does. GitHub keeps the run that joined the queue last, and after two merges in the same moment that can be the older one: re-run the newest one the same way.

The other workflows:

| Workflow | When | Does |
| --- | --- | --- |
| [`desktop.yml`](../.github/workflows/desktop.yml) | Each pull request and each push to `main` | Runs two jobs on Ubuntu and two on macOS, where a pull request [skips what it does not touch](#ci). `interface` checks the types, the layout in WKWebView on macOS, and half of the Playwright tests. `native` runs the other half while it lints, tests and packages the desktop window, then reads through a daemon restart. `daemon` compiles on Linux the daemon that the macOS `native` restarts. `android` builds the APK of a release on Ubuntu, tests its Kotlin code, and checks its permissions and that nobody can debug it. `desktop` passes when `android` passed, and `interface` and `native` on both systems. On `main`, `android-signed` then [signs the APK](#sign-the-android-app). |
| [`android.yml`](../.github/workflows/android.yml) | A pull request or a push to `main` that changes how a phone reaches its host | Runs a release build of the Android app on emulators of Android 11 and 16, against the Fleet of the same commit. The phone pairs, reads, decides with a finger, and is revoked. |
| [`desktop-visual.yml`](../.github/workflows/desktop-visual.yml) | Each pull request | Compares screenshots of the desktop interface before and after the change, and uploads them as an artifact. |
| [`cli-contract.yml`](../.github/workflows/cli-contract.yml) | Daily and on demand | Checks the harness flags fleet passes, as below. |
| [`release.yml`](../.github/workflows/release.yml) | A pushed `v1.2.3` tag | Builds the binaries and Fleet Desktop for macOS and Linux, and its APK for Android, then publishes the GitHub release with them ([Release](#release)). |

The two desktop workflows follow the rule of `ci.yml`: a new commit replaces the runs of its pull request. On `main`, `desktop.yml` also replaces the one that waits.

`native` compiles without debug information, and its package without the optimizations of a release: CI reads what the package contains, it does not ship it. `release.yml` keeps the profiles of the manifests. The compiled dependencies come from a cache that only the runs of `main` write. A run without it takes longer and checks the same things, and `release.yml` never reads it.

`daemon` works like the `macos-build` of `ci.yml` and reads the same record of a Mac. Without that record, or if the job fails, the macOS `native` compiles the daemon itself.

When `desktop` is red, open the summary of the run:

- **A test is `flaky`**: it failed among the others, then passed when it was played again alone. The test counts on something it does not wait for, or the window does. Mend that one, not the timeout. The check stays red.
- **A test is `failed`**: it failed both times. Start with the change. The run stops at 30 failures, so the tests after them say nothing.
- **No test failed**: read the first step that did. It is a build, a lint, the restart of the daemon, or the machine itself.

A job that failed keeps the traces of these tests for 7 days, the first failure included, in the artifact `playwright-<job>-<system>-<attempt>`. Read one with `npx playwright show-trace <trace.zip>` in `app/desktop`. Running the failed jobs again is enough for a pull request: the jobs that passed keep their result for the same commit.

`desktop` can be required like the checks of `ci.yml`. It is there for each commit of a pull request, except one that skips CI (`[skip ci]`) and one that conflicts with the base: push one that does neither. A pull request can change the workflow that judges it, as it can for `ci.yml`, so read any change under `.github/` by hand. If you ever revert this verdict, drop the rule first: GitHub would wait for the check for ever.

`android.yml` is outside of `desktop`, and never a check to require: an emulator can fail by itself, and a pull request that leaves the link alone has no such run. Its scripts, in `app/desktop/tests/android`, call the native commands of the app through DevTools, which the APK of a phone keeps closed. Of the screens they only touch the pairing page, by the names that a screen reader finds there. A job that failed keeps the screen and the logs of the phone and of the daemon for 7 days, in the artifact `<image>-<attempt>`.

`cli-contract` installs the latest public release of `claude`, `codex` and `pi` from npm on an Ubuntu runner, with read-only `contents` permission, no checkout credentials, pinned actions and no secret. It checks that each flag and subcommand fleet passes still appears in that CLI's `--help` output (`codex exec --help` for Codex flags). It makes no API call. `hc` is not checked: it is not publicly installable.

The list is `crates/fleet/tests/fixtures/harness-cli-flags.txt`, one `<cli> <token>` per line. When fleet passes a new flag, add its line: `tests/harness_cli_contract.rs` fails when the argv builders (thread sessions and tool-less inspections included) pass a token missing from it.

### The notification helper

Cargo's macOS build script compiles the small UserNotifications helper in `app/notifications`, converts the selected `assets/brand/fleet-logo.png` to ICNS and signs its Fleet bundle ad hoc. Glass/Hero are copied from the build Mac's system sounds into the bundle because UserNotifications resolves bundled sound files. The signed bundle is embedded in the Rust binaries, so the existing source and dist build paths need no separate install step. Builds target the Cargo architecture explicitly. Linux sends through `notify-send` and has no helper to build. Non-macOS targets skip helper generation.

`cargo test --locked --test notifications --test interruptions --test herdr_cli --test runtime_contract` checks routing, safe fallback, deadlines, producer headings, acknowledgement, signed extraction and literal payloads. The native extraction test runs the helper's `--validate` mode, which neither registers the bundle nor requests notification permission. In-process daemon fixtures keep native delivery off by default. The production `fleet-daemon` entrypoint enables it; `fleet-smoke-herdr` still tests the legacy host contract.

A passing build or accepted notification request does not prove a visible banner or audible sound. For that, use an authorized GUI session, run a clearly labelled test notification, observe its icon/title/subtitle and sound, and repeat after an update. Permission continuity can vary with a changed ad-hoc signature; the pre-submit permission check keeps legacy delivery available.

### Test fixtures

Process cancellation tests wait for the fixture's readiness signal before
interrupting it. State-transition tests wait for the observed state within a
bounded deadline, so subprocess startup time is not mistaken for a failed
transition on a busy machine.

Integration fixtures pass `CARGO_BIN_EXE_fleet` as the daemon's CLI path. The daemon with a fake effect tool is the `effects` test binary itself, started again on its ignored test `serve`. Tests do not infer binary locations from their own executable directory, whose layout can change between Cargo versions.

What each test repeats decides how long the suite takes:

- `open_storage` (`tests/common/database.rs`) opens a copy of a database migrated once per build. Only a test of the migrations, or of a first start, calls `Storage::open` on a new path.
- `Stub` (`tests/common/stub.rs`) stands in for a program such as `gh` or `herdr`: a small Perl client passes the call to the test process, which answers in Rust. It starts no Node or Python, and `/usr/bin/perl` is all it needs.
- A test of a deadline waits with `skip_to_deadline` (`tests/common/clock.rs`), which moves the paused clock there once the call is under way.

## Docs stay in sync

`crates/fleet/tests/docs.rs` fails when a command of the CLI usage is missing from [docs/cli.md](cli.md) or from `skills/fleet/SKILL.md`, and when the method table of [docs/protocol.md](protocol.md) differs from the methods the daemon's `hello` reports. Document a new command in both files and a new socket method in the table.

Run it with `cargo test --locked --test docs`. It checks command names only. Compare options, caller restrictions and defaults with `src/cli/run.rs`, `src/config/schema.rs` and the daemon handlers when changing them. The [skill references](../skills/fleet/references/) need the same update.

The integration tests use fake harnesses, herdr, GitHub, Slack, launchd and systemd in temporary folders. Passing them verifies those contracts; real harness behavior needs the smoke test below, and Slack's agent container still needs its [throwaway-app probe](slack.md#agent-container).

Fake herdr's detached shells, agents and lingering children hold a connection to their Rust test runner. `cargo test --locked --test fixture_owner` checks this lifetime, and missing or invalid owner channels.

- They exit when that connection closes, including after the runner receives SIGKILL while its temporary directory remains. A normal CLI exit does not stop them, and they never reconnect to a replacement owner.
- Commands run asynchronously, so the fake agent can observe owner death and stop its process group, command descendants included. Inbox processing waits for each command to finish.
- Normal fixture drop closes ownership first and waits for the roles to exit, without signalling historical PIDs. Temporary accept errors keep existing connections alive and are retried.
- Keep `FLEET_TEST_TMP` short: macOS Unix socket paths have a 104-byte limit, nested fixture folders included.
- For older leftover fixtures, verify the installed fake, the recorded PID and start identity, and that no active test owner or open handle remains before cleanup. Leave active or ambiguous roots alone; never delete all `/tmp/fleet-*` directories by age.

## herdr smoke test

Before each release, run it by hand against a named herdr session.

> [!NOTE]
> It opens and closes workspaces, and runs a real harness, in the session it drives. So it refuses the session named `default`: `refusing to smoke the default herdr session`.

1. In another terminal, outside herdr: `herdr session attach fleet-smoke`.
2. Run `bin/fleet-smoke-herdr --session fleet-smoke --kind claude --cwd <dir>`, with a `<dir>` the harness already trusts. Otherwise a trust dialog fails the start.
3. Repeat with `--kind codex` and `--kind pi`.
4. On herdr-core: `bin/fleet-smoke-herdr --session fleet-smoke --hc <path to hc> [--herdr-app <path>] --kind claude --cwd <dir>`, watched with `hc attach` or the herdr app. Then `--kind codex` and `--kind pi`. It runs in your real `HC_SESSION=fleet-smoke` core. Terminals inherit the core's environment, so start that core yourself first, from a clean one, without launchd:

   ```sh
   env -i HOME="$HOME" USER="$USER" LOGNAME="$USER" SHELL=/bin/zsh TERM=xterm-256color LANG=en_US.UTF-8 \
     PATH=/usr/bin:/bin:/usr/sbin:/sbin HC_SESSION=fleet-smoke SSH_CONNECTION="127.0.0.1 0 127.0.0.1 0" \
     <path to hc> server start
   ```

   If a shell startup file of yours `exec`s a wrapper ([caveats](hc.md#caveats)), add its opt-out variable to that list, such as `CURSOR_RECORD_SESSION=1`.

   For focus, open a window of its own on that core: `HC_SESSION=fleet-smoke HERDR_APP_HOME=/tmp/fha-smoke HERDR_CORE_DIRS=<folder of hc> DO_NOT_TRACK=1 /Applications/Herdr.app/Contents/MacOS/Herdr &`, and run the smoke with the same `HERDR_APP_HOME`. On hc the environment scenario prints `SKIP`: macOS hides the environment of hc terminal processes from `ps`, and `hc_e2e` checks it from inside the pane. Afterwards, quit that window and run `HC_SESSION=fleet-smoke hc server stop`.

It prints one `PASS` or `FAIL` line per scenario and exits 0 only when all pass. It ends its session and reports any leftover workspace or process, even on failure.

`FAIL start: … the agent does not run inside the pane shell` means the harness stays in the pane shell's process group, which fleet refuses, or that a shell startup file replaced the shell with a wrapper ([herdr-core caveats](hc.md#caveats)). That harness is not supported in panes yet. It is not a fleet bug.

## Claude trust canary

The trust reader depends on `hasTrustDialogAccepted`, a per-project flag in `~/.claude.json` that Claude Code does not document.

- When the file parses but `projects` is missing, is not an object, or lists projects none of which carries the flag as a boolean, the reader fails closed: every repository reads as untrusted, the board asks for trust, and the daemon writes one line to stderr naming the file and the missing field (once per change of the file for each of the two readers the daemon runs).
- A missing or unparsable file still reads as unknown trust, with no prompt.

`cargo test --locked --test trust` pins that behavior. Run it after each Claude Code update with `FLEET_CLAUDE_JSON_CANARY=$HOME/.claude.json` (or the `.claude.json` in the directory `homes.claude` names): it then also fails when your real file lists projects and none carries the flag. Unset, that part does nothing.

## hc suites

`scripts/hc-e2e.sh` downloads the pinned herdr-core release for this system (Apple silicon or Linux x86-64) into `../.hc/<version>-<system>/` (or `$HC_CACHE`), checks its SHA-256, and runs three suites against a real `hc`:

- `runtime_contract`: one scenario list against the fake herdr and against `hc`, same assertions.
- `hc_isolation`: the guard below.
- `hc_e2e`: the daemon on `hc`, from start to end, with pause and the idle tab reaper.

Without `FLEET_TEST_HC=<path to hc>`, each hc case passes after printing `SKIP hc: FLEET_TEST_HC unset`, shown by `cargo test -- --nocapture`.

`cargo test --locked --test hc_connection` checks persistent connection ownership,
overlapping replies, cancellation, deadlines, output limits, health accounting
and shutdown with a fake JSON-lines host. Its resource probe runs in a separate
test process to keep descriptor counts independent of other tests.
Set `FLEET_HC_RESOURCE_LOG` to an absolute JSONL path to record the owned cores'
scratch roots and start/reap events for a scoped process post-check.

The explicit native soak runs both the pinned and installed binaries for at least
two hours, restarting only the cores it owns after two minutes. It writes raw
PID, descriptor and reconnect evidence to `FLEET_SOAK_LOG`:

```sh
FLEET_SOAK_HC_PINNED=/absolute/path/to/0.1.17/hc \
FLEET_SOAK_HC_INSTALLED=/absolute/path/to/installed/hc \
FLEET_SOAK_LOG=/absolute/path/to/soak.jsonl \
cargo test --locked --test hc_soak -- --ignored --nocapture
```

Verify each binary's version/hash and isolation settings before running this
test. It uses the scratch core rig below and never controls the default core.

Each case starts its own core under a scratch `/tmp/fh-*` root: its own `HOME`, `XDG_STATE_HOME`, `XDG_CONFIG_HOME`, `XDG_RUNTIME_DIR` (mode 700), `HC_SESSION` and `HC_SOCKET`. The core is the test's child (`HC_LAUNCHD_DIRECT`), never a launchd job. Two traps are closed on purpose:

- An `hc` client starts a missing core itself, through launchd on macOS, and that start boots out `dev.herdr.core.*` jobs it finds stale. The rig sets `SSH_CONNECTION`, which makes `hc` skip launchd, and waits for the core's socket without calling `hc`.
- macOS `path_helper` in the login shell's `/etc/zprofile` moves system folders before the pane's `PATH`, so a real `claude` in `/opt/homebrew/bin` would win over the fake. The scratch `.zshenv` and `.zprofile` restore the `PATH` the terminal was given.

`hc_isolation` asserts no `dev.herdr.core.*` job and no `/tmp/hc-launchd-*` folder appear, even after an accidental client call once the core stopped. It also asserts your `~/.local/state/herdr-core` and `~/.config/herdr-core` are untouched, that the pane sees only the scratch environment, and that the core and agent processes and the root are gone at the end.

## Release

Run the herdr smoke test before tagging the commit to release. Tag a commit that was the tip of a push to `main`, such as a merged pull request: GitHub starts `ci.yml` and `desktop.yml` for the tip of each push only, and neither when the push skips CI (`[skip ci]`). Merge nothing else until both of its runs have started: a newer commit would [take their place](#ci).

The release workflow builds in five jobs without write access: `macos` and `linux` for the binaries, `desktop-macos`, `desktop-linux` and `android` for the window. A sixth one, `android-signed`, [signs the APK](#sign-the-android-app). Once they pass, its `publish` job runs on a fresh runner, without the tagged commit's code: it waits until that commit's newest runs of `ci.yml` and `desktop.yml` on `main` have ended, then publishes the release only when the latest attempt of both succeeded, with the `linux` and `macos` jobs of the first and the `desktop` job of the second. Otherwise it publishes nothing and names the run at fault: re-run all jobs of that run (GitHub allows it for 30 days), then all jobs of the release workflow, or release a newer commit that has both runs.

`publish` takes each file from the job that builds it. It signs these files and `SHA256SUMS` with [`actions/attest`](https://github.com/actions/attest), checks each signature, then reads the tag and both runs once more. [Users check that signature](install.md#check-a-download): it says that a file came out of this workflow, at this tag and commit, not that the code is good. A signature cannot be taken back: when the last reading refuses the release, a public log keeps the digests of files that were never published.

GitHub runs the release workflow of the tagged commit, so the gate stops a release of a commit whose checks failed, not of a commit that changes its own release workflow. In the settings of the repository, a tag ruleset on `v*` that restricts updates and deletions keeps a tag on the commit it was built from.

The workflow of an older commit has no gate, or one that reads `ci.yml` alone. To release such a commit, check by hand that its last [desktop run](../.github/workflows/desktop.yml) on `main` passed, and run the native checks first:

```sh
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked --no-fail-fast
```

1. In a pull request, raise `version` in the root `Cargo.toml` and run `cargo check` to carry it into `Cargo.lock`. The desktop packages take this version too.
2. Once merged, tag that commit with the same version:

   ```sh
   git tag v<version> <commit>
   git push origin v<version>
   ```

The [release workflow](../.github/workflows/release.yml) runs for `v1.2.3` tags only, not for prereleases, and refuses a tag that does not match `Cargo.toml` or that moved during the build. It takes about 15 minutes, plus the wait for both runs, then publishes the release with generated notes and these files:

| File | Content |
| --- | --- |
| `fleet-macos-arm64.tar.gz` | The five executables in `bin/` and the source SHA in `COMMIT`. |
| `fleet-linux-x86_64.tar.gz` | The same for Linux x86-64, built on Ubuntu 24.04: it needs glibc 2.39 or later and OpenSSL 3. |
| `fleet-desktop-macos-arm64.zip` | `Fleet Desktop.app`, signed locally and not notarized. |
| `fleet-desktop-linux-amd64.deb` | The window for Ubuntu and Debian, built on Ubuntu 24.04. |
| `fleet-desktop-linux-amd64.tar.gz` | The content of that package, for the other distributions. |
| `fleet-android-arm64.apk` | The window for Android 11 or later. A release has none until the owner has made [its key](#sign-the-android-app). |
| `SHA256SUMS` | The digest of the other files. |

The names hold no version, so the [install links](install.md#fleet-desktop) to the latest release never change. The release becomes public once every file is on it: when an upload fails, `gh` deletes the draft, and you re-run the workflow. If its log says `cleaning up draft failed`, delete the draft by hand first. It never replaces a release already published for the tag.

```sh
gh release download <tag> --repo Tonours/fleet --pattern fleet-macos-arm64.tar.gz
tar -xzf fleet-macos-arm64.tar.gz
```

The manual `sh scripts/publish-dist.sh <commit>` command supplies the plugin's `dist` channel when needed. The plugin fetches that channel and requires a matching checkout SHA ([Operations](operations.md#prebuilt-from-the-dist-branch)).

It publishes only a commit whose newest push CI run on `main` succeeded with its `macos` job. `scripts/main-ci-green.sh` checks that before the build and again right before the push, waits for a run still in progress, and needs an authenticated `gh`. It refuses a cancelled run, and a run without a `macos` job that passed. To mend a red run, re-run its failed jobs: the new attempt keeps the result of the jobs that passed.

### Sign the Android app

Android installs an APK over another only when both have the same key, and that is what keeps a phone paired. So one key signs the APK of `main` and of each release. The owner makes it, once. Then only the job `android-signed` of `desktop.yml` and of `release.yml` reads it. That job runs nothing of this repository nor of its dependencies. It takes the unsigned APK of `android` once the commit has passed its checks, signs it, and fails when the certificate is not the one of `.github/android-certificate.sha256`.

This file turns the signature on, so it comes last. Without it, `main` signs with a key that it throws away and a release has no APK.

1. Make the key, out of the checkout. OpenSSL asks for the password that will protect it:

   ```sh
   umask 077
   openssl req -x509 -newkey rsa:4096 -sha256 -days 10950 -nodes -subj /CN=Fleet -keyout ~/fleet-android.pem -out ~/fleet-android.pem
   openssl pkcs12 -export -in ~/fleet-android.pem -name fleet -out ~/fleet-android.p12
   rm ~/fleet-android.pem
   ```

2. Copy `~/fleet-android.p12` and its password to a safe place outside of GitHub, which never gives them back.
3. Create the environment that `main` and the `v*` tags alone may use, then put the key in it:

   ```sh
   environment=repos/Tonours/fleet/environments/android-signing
   gh api -X PUT $environment -F 'deployment_branch_policy[protected_branches]=false' -F 'deployment_branch_policy[custom_branch_policies]=true'
   gh api $environment/deployment-branch-policies -f name=main -f type=branch
   gh api $environment/deployment-branch-policies -f name='v*' -f type=tag
   base64 < ~/fleet-android.p12 | gh secret set ANDROID_KEY --env android-signing --repo Tonours/fleet
   gh secret set ANDROID_KEY_PASSWORD --env android-signing --repo Tonours/fleet
   ```

4. Commit the fingerprint of the certificate, a public value, in a pull request:

   ```sh
   openssl pkcs12 -in ~/fleet-android.p12 -nokeys | openssl x509 -outform der | openssl dgst -sha256 -r | cut -c 1-64 > .github/android-certificate.sha256
   ```

5. Once `main` has signed an APK, delete `~/fleet-android.p12` from this computer.

**Who can reach the key.** Whoever can push to `main`, merge into it or push a `v*` tag, since GitHub runs the workflows of that commit, and the administrators of the repository. An agent that works with the GitHub account of the owner is one of them. A pull request is not, wherever it comes from: GitHub refuses it the environment.

**If you lose it,** nobody can make it again. Start over with another key, and [install the app anew](desktop.md#install-on-android) on each phone, which has to be paired again. Do the same if someone else may have the file and its password: they can sign an APK that a phone takes for an update.

### Runners

Every CI job runs on a GitHub-hosted runner, `ubuntu-latest`, `ubuntu-24.04-arm` for `macos-build` or `macos-15` for `macos-tests`, for every event, forks included. The workflow has read-only `contents` permission, keeps no checkout credentials and pins every action to a commit SHA, so a fork's pull request runs with no secret and no write access. The `gitleaks` job downloads a pinned gitleaks release, checks its SHA-256, and scans the checked-out history (`--log-opts=HEAD`, so another branch cannot fail it) with `.gitleaks.toml` and `--redact`, so a leaked token fails the check without being printed.

## Design records

- [`CONTEXT.md`](../CONTEXT.md): the glossary. Use its terms in code and docs.
- [`docs/adr/`](adr/): one file per decision.
- [`docs/spec/0001-fleet-kickoff.md`](spec/0001-fleet-kickoff.md): the original tech spec.

Read the ADRs before you change a behavior they cover.
