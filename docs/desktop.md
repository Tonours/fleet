# Fleet desktop

Use **Fil** to see the oldest outstanding question and catch up by mission. **En parler** opens the mission context in **Avec Fleet**. At L1 this is a read-only view. Answer in Herdr or the CLI. A choice stays selected until you choose another one or the daemon stops listing it. Desktop orders individual questions by creation time and id. Neither deadlines nor dependencies are present in this contract. The other spaces keep the daemon's facts and counts, while the CLI and Herdr can order topics differently.

| Keys | Action |
| --- | --- |
| 1, 2, 3, 4, P | Fil, Avec Fleet, Flotte, Reviews, Mes PR |
| J, K, Enter | Move through items, open details |
| /, Escape | Discuss the current subject, return or close |
| Ctrl or Command K, ? | Search spaces and loaded missions, open help |

**Flotte** shows mission members, unmatched panes and configured agents. Estimates appear only when the daemon has a sample. A live pane and its workflow stage are separate observations. **Mes PR** groups personal PRs by next action. The hour filter uses GitHub's last update relative to the snapshot, keeping undated rows visible. GitHub returns up to the oldest 50 requested reviews before organization and parsing filters. Even a zero in this sample cannot prove an empty queue.

**Reviews** groups incoming requests, watcher observations and stored attempts by repository and number. A new head keeps old approvals in the history. An agent's exit and a native report never prove publication. An approval belongs only to the head that passed the daemon's GitHub verification and publication gate. Other outcomes remain reported. Slack publication and reaction delivery are separate. A local request may have no Slack destination. Native retries update one row per head with a counter and latest note. Earlier notes cannot be reconstructed. Older retained request rows remain available with **Anciens essais**.

## Run

The window uses React and TypeScript. Vite compiles the TSX and embeds the resulting assets through Tauri. Use Node 24, npm and stable Rust. On macOS install the Xcode command line tools. On Linux use a graphical session with WebKitGTK 4.1, GTK 3 and their development files. The [desktop CI job](../.github/workflows/desktop.yml) lists the Ubuntu packages. The desktop has its own Cargo workspace and lockfile, leaving the Fleet CLI build independent of the windowing stack.

From the repo root, start with the synthetic demo.

```sh
cd app/desktop
npm ci
npm run demo
```

Leave **Ce poste** selected. The synthetic peer serves 1,200 events, eight decisions on five projects, 30 agents and two different PRs numbered 42. Open an older event, switch spaces and come back. Press Enter in the launching terminal. Wait for **Connexion interrompue** and verify that the dated reading remains. Press Enter again. After refresh, an external answer advances the question. Select **47 événements plus récents** to reveal the new results. Close the window to end the demo. This uses a temporary socket and does not start real workers.

To read a real daemon, run the following from the same directory.

```sh
npm run desktop
```

- **Ce poste** connects to the local Unix socket. A nonempty `FLEET_SOCKET` wins, then `FLEET_DATA_DIR/fleet.sock`, then `~/Library/Application Support/fleet/fleet.sock`. The current Fleet daemon needs macOS for its peer identity check. A Linux client can use the demo locally and read the real daemon on the Mac.
- **macbook-work** explicitly selects the SSH host alias. The OS SSH client must already know the host and be able to connect without a prompt. The remote shell needs the system `/usr/bin/nc -U` and access to the Fleet socket. Socket overrides are resolved in the remote noninteractive environment. No socket is published over TCP, no remote installation is needed, and switching hosts clears the displayed snapshot.
- **Actualiser** tries again immediately and resets the retry delay. A normal read repeats five seconds after completion. A lost connection backs off to 10, 20 and then 30 seconds. When the daemon answers but cannot provide the snapshot, the first retry comes after one second and the delay doubles up to 30 seconds. Switching between those two failures restarts the delay for the new condition. Refusal or incompatible discovery clears the view and stops retries until the user acts. A lost connection preserves the previous snapshot in memory with its date. Closing the window discards it. A paused daemon remains readable.

For a text-only check, run `npm run probe -- local` or `npm run probe -- macbook-work`. The probe prints a timestamp, pause status and counts. It exits unsuccessfully on connection or protocol failure. It does not print question, repository or thread text. Neither target falls back to the other.

## Transport and scope

The Tauri window passes a two-value target and typed paging inputs to Rust. The Rust client resolves the socket or starts SSH with a fixed command. It sends exactly three sequential reads on a successful connection, with a 25-second overall deadline. This covers SSH setup and two caller scans of up to seven seconds each. The protocol limits each outgoing request to one MiB excluding the line feed. Incoming boards may be larger. A separate 16 MiB client limit per reply bounds memory use. A larger reply keeps the last snapshot on screen and shows **Relevé trop volumineux**. Use `fleet topo` for that board.

1. `hello` must advertise protocol 1 and the expected access classes for `status` and `board`. A missing method or unknown protocol stops the read.
2. `status` supplies the process ID and pause status. The native adapter requires the same daemon PID on the board and uses the board's later pause state.
3. The selected read uses the daemon's existing caller verification. The local process or the remote socket peer must be accepted by the daemon. A successful read establishes permission for this operation only. No Fleet session is asserted. The client never tests permission by attempting a write.

The [protocol](protocol.md) lists three optional internal reads. A desktop window requires all three with access class `any`. The same owner or open-session gate as `board` runs for each. If a capability disappears at negotiation, the window clears the feed and shows the limited L0 board. Refusal or incompatible replies after negotiation stop the read. No fallback after denial.

### Projection v1

- `desktop-snapshot` returns the board plus the first journal and review pages, mission membership and omission counts. Pass the previous cursor and up to 300 thread ids to refresh historical mission links. The journal watermark covers the SQLite read transaction. Panes, watchers and the PR slot were observed separately. Check their own timestamps and stale flags. The window uses one shared snapshot across spaces.
- `desktop-feed` accepts an optional cursor (`epoch`, `seq`, `witness`), a limit (default 50, maximum 100) and at most one exclusive bound, `before` or `after`. Bounds require a cursor. Events are ascending. The older direction reads the closest preceding page. Forward recovery starts at the first retained unread row. If retention has overtaken the window, the client replaces it at the retained boundary with an expiry notice. A truncated journal shows no exact newer count. The UI reverses one page at a time and keeps up to 200 events visible. Reach the bottom or use **Afficher la suite**. Updates for a mission within each interval of ten journal sequence numbers share a summary, including interleaved updates. Open the summary for individual observations. For live members the CLI work identity takes precedence over historical links. The active board can cover fewer tickets than the journal. Newer pages wait for explicit reveal. A failed page leaves the previous window in place.
- A changed epoch, a cursor ahead of the journal or a mismatched fingerprint at the previous head causes a visible reset. The witness hashes immutable journal fields. A backup with a byte-identical boundary can still differ earlier in history. A pruned prefix has an explicit retention boundary. Journal sequence identifies a row within its epoch. Identical messages from separate writes remain distinct. A deleted thread keeps its original id and an incomplete label. A reusable slug or session never supplies identity.
- `desktop-reviews` returns retained attempts in descending observation time and id order with a total and an exclusive continuation key (`epoch`, `at`, `id`). Same page limits as the journal. This extends the recent board window without changing its cutoffs. External watchers provide their current observations only. State transitions do not date a push. When an undated observation differs from the dated revision, both are shown with unknown ordering. Each approval belongs only to its own SHA. The expanded detail includes all loaded attempts for each displayed revision, with its full SHA. While older pages remain, each summary is marked partial. An earlier approval on the same revision can still be on an unloaded page. Native launch counts include a running or successful attempt. While Reviews is visible, the client refreshes one loaded archive page per snapshot in rotation. A changed continuation invalidates its suffix so no page gets skipped.

## Verify R01 through R04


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
| [Journal and history](../crates/fleet/tests/desktop.rs) | SQLite window, late links, orphaned workers, retained attempts and Herdr parity over the Mac socket. |
| [Workspace flows](../app/desktop/tests/feed.spec.ts) | R02 to R04 with simulated IPC, duplicates, replacement, interrupted paging, explicit reveal, keyboard and narrow text. |
| [Native contract tests](../app/desktop/src-tauri/tests/connection.rs) | Socket selection, method order, refusal at each step, unavailable or old peers, malformed frames, deadline and mismatched daemon. |
| [Window tests](../app/desktop/tests/window.spec.ts) | Built React assets with simulated IPC. Keyboard access, dated outage, scroll recovery, stale sources, late response after switching hosts and retry after refusal. |
| [Restart check](../app/desktop/tests/restart.mjs) | Real Mac daemon, native probe, stopped socket and populated database after restart. |
| [Demo](../app/desktop/tests/demo.mjs) | Native window and real local transport against a controlled peer. |

During L0 validation, the local Mac probe and Linux SSH probe both read a live macOS daemon using the hc runtime. The Linux native window displayed two consecutive remote readings. The isolated Mac restart check returned a snapshot, then `Offline`, then a later snapshot. The synthetic window check kept the old result during disconnection and replaced it on recovery. A separate Linux window check used a temporary Unix socket relayed over SSH to an isolated Mac daemon. The window retained the earlier timestamp during the outage and showed **Fleet en pause** after the test CLI paused the restarted daemon. No live service was stopped for these checks.

To roll back, close the desktop and remove the standalone build if desired. The client creates no daemon migration or service registration. Existing Herdr and terminal clients keep their usual paths.
