# Fleet desktop · connection preview

Open a read-only window on one Fleet daemon. The first screen shows a question or other pending item, separate counts for your PRs and incoming GitHub review requests, and thread notes ordered by note time (creation time when no note exists). The window uses French labels. Continue to answer in Herdr or the CLI. This first increment has no write commands, feed pagination or conversation editor.

## Run

The window uses React and TypeScript. Vite compiles the TSX and embeds the resulting assets through Tauri. Use Node 24, npm and stable Rust. On macOS install the Xcode command line tools. On Linux use a graphical session with WebKitGTK 4.1, GTK 3 and their development files. The [desktop CI job](../.github/workflows/desktop.yml) lists the Ubuntu packages. The desktop has its own Cargo workspace and lockfile, leaving the Fleet CLI build independent of the windowing stack.

From the repo root, start with the synthetic demo.

```sh
cd app/desktop
npm ci
npm run demo
```

Leave **Ce poste** selected for the demo. The completed row and note illustrate formatting with synthetic data. A real daemon clears the note on completion. A temporary socket provides a fictional question, three personal PRs, one incoming review request and three thread notes. Press Enter in the launching terminal. Wait for **Connexion interrompue** and check that the last successful timestamp and the eight completed tests stay visible. Press Enter again. Fleet reconnects automatically, or click refresh. The next reading shows twelve completed tests. Close the window to end the demo. The demo does not need a Fleet installation.

To read a real daemon, run the following from the same directory.

```sh
npm run desktop
```

- **Ce poste** connects to the local Unix socket. A nonempty `FLEET_SOCKET` wins, then `FLEET_DATA_DIR/fleet.sock`, then `~/Library/Application Support/fleet/fleet.sock`. The current Fleet daemon needs macOS for its peer identity check. A Linux client can use the demo locally and read the real daemon on the Mac.
- **macbook-work** explicitly selects the SSH host alias. The OS SSH client must already know the host and be able to connect without a prompt. The remote shell needs the system `/usr/bin/nc -U` and access to the Fleet socket. Socket overrides are resolved in the remote noninteractive environment. No socket is published over TCP, no remote installation is needed, and switching hosts clears the displayed snapshot.
- **Actualiser** tries again immediately and resets the retry delay. A normal read repeats five seconds after completion. A lost connection backs off to 10, 20 and then 30 seconds. When the daemon answers but cannot provide the snapshot, the first retry comes after one second and the delay doubles up to 30 seconds. Switching between those two failures restarts the delay for the new condition. Refusal or incompatible discovery clears the view and stops retries until the user acts. A lost connection preserves the previous snapshot in memory with its date. Closing the window discards it. A paused daemon remains readable.

For a text-only check, run `npm run probe -- local` or `npm run probe -- macbook-work`. The probe prints a timestamp, pause status and counts. It exits unsuccessfully on connection or protocol failure. It does not print question, repository or thread text. Neither target falls back to the other.

## Transport and scope

The Tauri window passes a two-value target to one Rust command. The Rust client resolves the socket or starts SSH with a fixed command. It sends exactly three sequential reads on a successful connection, with a 25-second overall deadline. This covers SSH setup and two caller scans of up to seven seconds each. The protocol limits each outgoing request to one MiB excluding the line feed. Incoming boards may be larger. A separate 16 MiB client limit per reply bounds memory use. A larger reply keeps the last snapshot on screen and shows **Relevé trop volumineux**. Use `fleet topo` for that board.

1. `hello` must advertise protocol 1 and the expected access classes for `status` and `board`. A missing method or unknown protocol stops the read.
2. `status` supplies the process ID and pause status. The native adapter requires the same daemon PID on the board and uses the board's later pause state.
3. `board` uses the daemon's existing caller verification. The local process or the remote socket peer must be accepted by the daemon. A successful read establishes permission for this operation only. No Fleet session is asserted. The client never tests permission by attempting a write.

The [protocol](protocol.md) classifies `board` as internal. The desktop consumes a small typed projection, tested against the daemon and a [synthetic wire fixture](../app/desktop/tests/board.json). This differs from the CLI feed. The headline picks the first available question, unknown effect, proposal, blocked agent or trust request, in that order. The remaining count includes omitted rows from those categories. The daemon sends up to 100 live or kept threads, with live threads ordered oldest first before the cutoff. Finished work can disappear and newer threads may fall outside the snapshot. The PR count comes from `prs.total`, incoming requests from `prs.requests`. GitHub returns the 50 oldest requests. The daemon drops malformed rows and filters by the configured organizations after the search. Even zero describes only that sample. At the cap, the window shows 50+. Missing coverage is shown as unavailable. These counts do not certify review completion. A dated source can be stale even while the daemon is connected.

## Verify R01

From `app/desktop`, build the frontend before compiling the native shell. Use a matching Playwright browser or set `CHROMIUM_PATH` to an installed Chromium executable.

```sh
npx playwright install --only-shell chromium
npm run check             # React and TypeScript
npm run test:components   # data projection, priority, counts and narrow layout
npm run test:flows        # reconnect, source switch, refusal and recovery
cd src-tauri
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --locked --bins
cd ..
```

On macOS, exercise two real daemon starts with a disconnected read in between. This check creates a fresh configuration without projects, stops only its own child and requires a newer snapshot after recovery.

```sh
cargo build --locked --manifest-path ../../Cargo.toml --bin fleet-daemon
node tests/restart.mjs
```

| Evidence | What it establishes |
| --- | --- |
| [Native contract tests](../app/desktop/src-tauri/tests/connection.rs) | Socket selection, method order, refusal at each step, unavailable or old peers, malformed frames, deadline and mismatched daemon. |
| [Window tests](../app/desktop/tests/window.spec.ts) | Built React assets with simulated IPC. Keyboard access, dated outage, scroll recovery, stale sources, late response after switching hosts and retry after refusal. |
| [Restart check](../app/desktop/tests/restart.mjs) | Real Mac daemon, native probe, stopped socket and fresh timestamp. |
| [Demo](../app/desktop/tests/demo.mjs) | Native window and real local transport against a controlled peer. |

During L0 validation, the local Mac probe and Linux SSH probe both read a live macOS daemon using the hc runtime. The Linux native window displayed two consecutive remote readings. The isolated Mac restart check returned a snapshot, then `Offline`, then a later snapshot. The synthetic window check kept the old result during disconnection and replaced it on recovery. A separate Linux window check used a temporary Unix socket relayed over SSH to an isolated Mac daemon. The window retained the earlier timestamp during the outage and showed **Fleet en pause** after the test CLI paused the restarted daemon. No live service was stopped for these checks.

To roll back, close the desktop and remove the standalone build if desired. The client creates no daemon migration or service registration. Existing Herdr and terminal clients keep their usual paths.
