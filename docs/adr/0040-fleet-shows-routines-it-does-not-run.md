---
date: 2026-11-18
status: accepted
---

# 40. Fleet shows routines it does not run

Status: accepted, 2026-11-18. Renumbered from 0029 on 2026-12-02; another ADR had the same number.

Scheduled routines on the owner's Mac (a nightly brain job, a cleanup) fail or stop running without anyone seeing it. Each run of a wrapped routine now leaves a small run record (etabli ADR 0048, `docs/routines.md` there). Fleet reads these records, shows the routines, and tells the owner when one fails, stops running or recovers. The board observes these routines. The owner can also open a registered routine and ask its producer to edit its calendar or description.

## Decisions

- **Amendment, 2026-11-19.** Explicit owner edits use a versioned producer interface. The daemon derives the executable from the registered source, passes the observed registry directory and the selected routine name, and verifies the producer capability. The installed producer checks the manifest revision, controls any launchd reload and settles interrupted changes. A description-only edit leaves the service loaded. An unavailable writer leaves the history accessible.

- **The records are read, never written.** `[sources] routines` names the records folder. The reader (`sources/routines.rs`) takes at most 50 routines, 8 KiB per manifest and 4 KiB per `last.json`, opens files as the review-watch reader does, and confines periodic reads to those records. Opening the detail of one registered routine reads up to 64 KiB from each retained journal plus one boundary byte, and the producer’s busy-skip files. The detail joins runs by identity, shows the newest 20, distinguishes skips and marks partial history. Without the key Fleet skips the machine routine source.
- **A run is alive by the kernel's birth second of its process, not by its pid.** A `running` record whose wrapper and command are both gone, by pid and recorded birth, is `interrupted`. A record that changes while Fleet judges it is judged again, three times at most, then the previous row stays and the incident rule skips it for that sweep.
- **Lateness comes from the manifest's schedule.** A routine is late when two slots passed since its last run ended (or since it was adopted). A routine whose time zone differs from Fleet's shows `schedule unknown` and is never late; one that is `off` is never late.
- **The view is one field of the snapshot.** The board, `fleet context` (`routines`), the native board's Routines page and the sidebar read the same rows. The chief's prompt carries only the rows that need attention.
- **An alert is an existing `report` event, one incident at a time per routine.** The first failed or interrupted run opens an incident, two missed slots seen for ten minutes open one, and the next successful run closes it. Nothing is sent while it is open. The state is the latest stored report of the routine, read by insertion order, so it survives a restart and no clock can move it.
- **No new event kind, no new table, no migration.** The schema stays 60. Going back to the earlier Fleet copy therefore needs no database restore.
- **A routine alert is its own Slack message.** It is never muted and never put in a digest, and `[sources] routines` is refused at load while `report` is in `[slack] mute` or `digest`. Quiet hours hold it. It stays selected for Slack whatever its age, one per routine at a time, in the order it was recorded.
- **Its retention is its own.** A routine report goes 30 days after it closed, with its Slack post, except the latest report of each routine, which is kept. The post is the proof of delivery, so it never goes before its report.
- **The check of a send with no known result changes for every message, with or without the key.** It waits two monotonic minutes after the attempt, reads the channel between times Slack gave (the last post Fleet kept, and the last message it read), and resumes across sweeps instead of starting again. The old check read from one minute before the attempt, with no upper bound, from the first page each time, and gave up at ten pages: a busy channel could leave a report unsettled for ever.

## Considered Options

- **A table for incidents.** Cleaner to query, but it needs a migration, and an older daemon refuses a newer database: a rollback would become a database restore for a read-only view. Rejected.
- **A new `routine` event kind.** Same migration. Rejected.
- **The wrapper alerts by itself.** It cannot report a routine that never starts. Rejected: Fleet notifies.
- **Reading `launchctl print`.** It gives a run count and an exit code, no time, so lateness cannot be read. Rejected.
- **Let a digest carry routine alerts.** A digest shows 40 lines and marks the whole batch delivered, so an alert could be reduced to `1 more`. Rejected.

## Consequences

- Fleet reasons on the latest run only. A failure repaired by the next run before Fleet looked sends nothing.
- A run that hangs is not detected by its duration. The lock makes the next runs skip, so it is reported as late after two missed slots.
- One report row per routine and label is kept for ever, with its Slack post. A routine released then adopted again under the same name keeps its incident.
- Going back to the earlier Fleet copy is outside the delivery guarantees: that copy prunes routine reports its own way and may digest them. Once this version is active again, an incident open for more than 30 days is recorded and sent once more, a recovery that had waited for Slack for more than 30 days is lost, and a report the earlier copy digested is sent again as its own message. Each happens once. See [Operations](../operations.md#the-routines-view).
- The earlier copy does not know `[sources] routines` and refuses a `fleet.toml` that has it.
