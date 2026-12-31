# Speed

The timings the owner waits for and two steady costs, how to replay them, and the values frozen before any optimization.

| Timing | What it measures | Command |
| --- | --- | --- |
| P1 | GitHub commands per hour for the PRs of 30 threads, and seconds until a new review decision or a finished check is stored | `cargo bench --bench speed -- p1` |
| P2 | `thread-start` on a named branch, from the request until the agent has read its task | `cargo bench --bench speed -- p2` |
| P3 | One message to an agent, from the request until the agent has read it | `cargo bench --bench speed -- p3` |
| P4 | `board` and `desktop-snapshot` over the socket, on a database of the owner's size, with one write every three reads and the last write in every answer | `cargo bench --bench speed -- p4` |
| P5 | First macOS job start to last macOS job end, on green first attempts of CI | `sh scripts/ci-duration.sh [branch] [runs] [push or pull_request]` |
| P6 | Desktop interface in Chromium: opening until the list can be clicked, and changing space | `cd app/desktop && npm run build && npx playwright test --grep P6` |
| P7 | CPU of the scan that follows the trees of the open sessions, beside a read of every process, and the orphans each one misses | `cargo bench --bench speed -- p7` |
| P8 | `desktop-agent-stream`, which the app reads every 2 s while the dialogue of an agent is open: 1 or 5 dialogues read at the same moment, on transcripts of 1, 10 and 43 MB that rest, gain a line, or gain 1 MB before each read, with the CPU of the daemon per round | `cargo bench --bench speed -- p8` |
| P9 | `thread-steer` to a thread at rest, at moments spread over the 10 s between two passes, from the request until the agent has read it | `cargo bench --bench speed -- p9` |
| P11 | Desktop interface in Chromium, the engine of the Android phone, beside 0 messages, 20 of 4 KB and 20 uneven ones: first opening, one key, the way back to Fleet, a change of width, and, beside messages, what the main thread does for a new one and a tick of its answer. `SPEED_PHONE=1` gives it the window of the phone, `SPEED_CPU=4` slows the processor 4 times, `SPEED_DELAY=500` holds each answer of the daemon, `SPEED_ROUNDS` says how many times each build opens | `cd app/desktop && npm run build && npx playwright test --workers=1 --grep P11` |
| P13 | First read of the PRs of 30 threads after the daemon starts again, and until a PR approved meanwhile is stored | `cargo bench --bench speed -- p13` |
| P14 | Read of 30 threads without a PR, made every minute, and until a PR opened meanwhile is stored | `cargo bench --bench speed -- p14` |
| P16 | `thread-steer` to a thread whose agent works, with turns that end at moments spread over the 10 s between two passes, from the end of the turn until the agent has read it | `cargo bench --bench speed -- p16` |

P2 and P3 stop when the call has answered and the agent has read its message, whichever comes last.

P12, the starts of a queue, runs only by name: `cargo bench --bench speed -- p12`. It queues `QUEUE_SIZE` starts together, 4 without the variable, and stops when the last agent has read its task, five times. The cases that leave work behind run once: a hung agent, 100 items, and a freed slot, on 9 items. The other `QUEUE_*` variables are in `queue.rs` and `doubles.rs`, in `crates/fleet/benches/speed/`: a freed slot, a pause, a stop, a slow or failing `git fetch`.

Each command prints the number of trials, the p50 and the p95. A trial that loses a message, a review decision or a write stops the run. P5 reads GitHub through `gh`, and fails when it finds fewer than 30 runs. The others run offline, on Linux or macOS, in temporary folders and with synthetic data.

## Frozen reference

Commit `a312657`, 2026-12-22, AMD Ryzen 7 2700 (16 threads), Linux 7.3, Rust 1.100.1, Node 26.14. The machine was busy with other work: load average 10 to 36.

| Measure | n | p50 | p95 |
| --- | --- | --- | --- |
| P1 gh commands per hour, online | 30 | 568 | 568 |
| P1 gh commands per hour, offline | 30 | 1,800 | 1,800 |
| P1 time until a review decision is seen | 150 | 150 s | 270 s |
| P1 time until a check result is seen | 150 | 30 s | 30 s |
| P2 thread start, named branch | 30 | 7,846 ms | 7,963 ms |
| P3 message to a terminal that just printed | 30 | 980 ms | 981 ms |
| P3 message to a quiet terminal | 30 | 221 ms | 224 ms |
| P3 three messages to three quiet terminals | 30 | 625 ms | 627 ms |
| P4 board | 200 | 21 ms | 46 ms |
| P4 desktop snapshot | 200 | 33 ms | 56 ms |
| P5 macOS checks on a push | 40 | 1,728 s | 1,984 s |
| P6 open to usable list | 40 | 402 ms | 447 ms |
| P6 change space, all three | 120 | 36 ms | 47 ms |
| P6 change to Mes PR | 40 | 40 ms | 53 ms |
| P6 change to Reviews | 40 | 24 ms | 29 ms |
| P6 change to Fleet | 40 | 39 ms | 46 ms |

P5 covers the 40 green first attempts on `main` that end with run 50884941842.

These values stay as they are. A change that misses its target is reported as a miss.

Two rows were added on the same commit after the freeze, which they do not change:

| Measure | n | p50 | p95 |
| --- | --- | --- | --- |
| P4 board, alone | 30 | 37 ms | 49 ms |
| P4 desktop snapshot, alone | 30 | 45 ms | 66 ms |

## Compare two versions

P4 and P6 move with the load of the machine: runs of the same commit gave 21 to 33 ms for the board and 402 to 670 ms for the opening. Compare versions in one sitting, never against the table alone.

- P7 holds both reads in one run, and takes them in turn.
- P1 to P4, P8, P13 and P14: `cargo bench --bench speed --no-run` prints the path of the binary. Keep the one of each version and run them in turn: `<binary> --bench p4`.
- P6 and P11: `SPEED_BUILDS="base=<dist>,head=<dist>" npx playwright test --workers=1 --grep @speed` alternates two builds trial by trial.
- P9 and P16: as P1 to P4, with one binary per version, run in turn.

## What the doubles stand for

`gh`, `git fetch`, `claude`, `hc` and the startup of the shell are replaced; Fleet, SQLite and the other `git` commands are real. The latencies come from the owner's Mac.

| Double | Behavior |
| --- | --- |
| `gh` | Answers after 1,300 ms in P2. In P1 only the number of commands counts, so it answers at once. It also answers one GraphQL query that names several PRs, so a batched read is measured by the same run. In P13 and P14 it answers after 1,300 ms, and 75 ms more for each further PR of one query, as GitHub did on 2026-12-30 (1.0 s for one PR, 4.0 s for 40). It refuses a command or a field it does not know, and the run stops. Offline, it fails as `gh` does without a network. |
| `git fetch` | Takes 2,600 ms, then runs the real fetch. The base branch moves before every start. |
| the shell | Takes 200 ms to start and reads no file of the machine. |
| `claude` | Reports itself ready after 1,500 ms and records each message it reads. |
| `codex` | The same, in P16. `Work for <ms> ms.` keeps it working for that long. |
| `hc` | A message takes 200 ms, and waits until the terminal has printed nothing for 1 s, for 5 s at most. |

The `hc` double was checked against `hc` 0.1.23: 227 ms against 202 ms for a quiet terminal, 1,001 ms against 1,017 ms for one that just printed.

## What the timings leave out

- P1 covers the sweep of the threads' PRs, about 85% of the GitHub commands on the owner's Mac when online. The PR list and the reviews are not in it. The clock is simulated and advances by `PR_SWEEP_MS`, the timer of the daemon. The bench calls the sweep itself, so the timer loop is not exercised.
- P16 counts 1 s that the `hc` double adds: it holds each message until the terminal was quiet for that long. `hc` 0.1.23 does so only in the first 10 s of a terminal. Later it types about 200 ms after the agent rests, or 500 ms if the agent redraws its screen meanwhile.
- P13 and P14 have no frozen value: they came after the freeze. `SPEED_P13` sets, for both, another number of threads, latency, number of repositories or failure (`benches/speed/first_sweep.rs`). The temporary folder is often in memory, where a write costs less than on a disk.
- P4 reads follow each other by 20 ms, so most reuse the terminals the daemon observed less than a second ago. The two "alone" rows leave 1.1 s between reads, like a lone app that polls, and pay for a new observation.
- P6 runs the built interface with a Tauri bridge that answers from a fixture. The native window and the socket are not in it. The opening stops its clock when the list can be clicked, up to a frame before it is painted, for both builds alike.
- P7 leaves out the 0.1 s timer and the fold of the snapshot into the trees. On macOS both columns are the same read. For exact numbers of processes on Linux, run the binary in a namespace of its own: `unshare -Urpf --mount-proc <binary> --bench p7`.
- P11 stops its clock once no message in view is a blank. It says nothing of the Linux and macOS windows: WebKit draws every message there. With `SPEED_DELAY` it reports no tick of the answer: the page asks for it every 350 ms, and a held read can end in the next tick.
- The `bench` profile has no link-time optimization, unlike a release.
- P17 has no frozen value and runs only by name: `cargo bench --bench speed -- p17 [threads] [condition] [rounds]`, by default 10 threads that sleep and wake together, 5 times, from the start of Fleet until each agent has read its wake. `benches/speed/wakes.rs` lists the conditions, such as an agent that never comes up or a slow `hc`.

The numbers prove a ratio between two versions of Fleet. They do not predict a time on the owner's Mac: `fleet metrics` reports means there, and `health: slow` lines only cover calls over one second.
