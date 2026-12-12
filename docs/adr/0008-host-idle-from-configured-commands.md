---
date: 2026-12-01
date_source: first git publication
status: accepted
---

# The owner's idle time comes from configured commands

The brief and the exchange's rotation guard need to know when the owner last typed. On the work laptop, macOS's `HIDIdleTime` says it. On a Mac the owner drives remotely through `herdr --remote` (a mac mini driven from the laptop), the host sees no input at all. `[host] idle` in `fleet.toml` lists the commands whose output gives `HIDIdleTime`: by default the local `ioreg`, and on the mini also `ioreg` on the laptop over `ssh`. The daemon keeps the smallest idle time it can read, so a source that is down never hides one that is up.

We chose it because it is the only option that reads the owner's real input time on the machine they type on, so the brief and the guard keep their meaning on either host.

## Considered Options

- Signals from fleet only (owner commands, board keys, turns in the exchange): needs no network, but a return spent working outside fleet is seen only at the first fleet action, and the guard would rest on the input box alone.
- No idle time on the mini: no automatic brief and no cold rotation there; `fleet fresh` and the rotation over the limit stay.
- herdr: its API (0.9.0) reports focus changes, which fleet makes itself with `jump`, and no client input time.

## Consequences

- The mini needs ssh to the laptop without a prompt, and ssh's own timeout under the 5 s cut.
- While the laptop is unreachable the guard falls back to the mini's own idle time, and the brief sees no return until the laptop answers again. It then counts the outage as an absence.
- The exchange's rotation guard later stopped reading this idle time: it rotates only once the exchange itself has been idle for 30 minutes with an empty input box. Only the brief uses the owner's idle time now.
