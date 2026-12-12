---
date: 2026-12-09
status: accepted
---

# 43. A thread's daily spend may alert the owner

Date: 2026-12-09

Status: accepted

## Context

[ADR 0006](0006-no-token-budget-breaker-instead.md) records spend and shows it
but never enforces it. One thread in a loop can still spend a large share of a
day's tokens before anyone looks at `fleet thread-cost`. The time budget
(`budget` event) measures pane time, not tokens, and its `Extend` resets that
clock.

## Decision

Spend may alert; it is never enforced. Once per local day, each active thread
whose fresh tokens since local midnight pass `[alerts] thread_tokens_per_day`
raises one `spend` owner event: a herdr notification and a Slack message. The
default is 5 000 000, a round number that comes from no measurement; `0` turns
the alert off. Nothing is stopped, paused or throttled.

- **Measure.** Fresh tokens: input without cache reads, plus output, summed
  over the pane sessions of the thread, from the harness transcripts that
  `thread-cost` reads. Claude and Pi `input` and Codex `input_tokens` all
  include cache reads, and `cached` is the cache reads, so each entry counts
  `input - cached + output`. Cache writes count as fresh. Plan adversary
  sessions are not counted: their tokens are stored per session, not read from a
  transcript.
- **Day.** The local day of `fleet.toml` `timezone`, from `start_of_day()`, so a
  day with a DST change is 23 or 25 hours long. Each session is read from its
  real start and only entries at or after local midnight count.
- **Cadence.** At most every 10 minutes, and only for threads with a pane
  session overlapping the current local day. Transcript reads run off the
  daemon's runtime thread, under the lock `thread-cost` uses.
- **Once a day.** The event's subject is `<thread id>:<YYYY-MM-DD>`, and no
  second event is raised for a subject that has any row, open or closed.
  Closed events are kept 30 days, so a dismissal or a restart does not re-alert.
  A change of `timezone` during a day may alert the same thread again.
- **Close.** The event closes when the thread resolves, fails or is gone, and
  when its day ends. Slack offers only `Dismiss`, which closes the event and
  leaves the thread working; `spend` never offers `Resolve`.
- **Partial reads.** A read that hit a size cap marks the event `partial`; one
  under the threshold only logs.

## Consequences

- Amends ADR 0006 as far as an alert: spend is recorded, shown and may alert;
  it is never enforced.
- Migration 79 adds `spend` to the `owner_events` kind list and to its
  one-open index.
- A thread over the threshold costs a transcript read every 10 minutes while it
  is active; the read caps of `thread-cost` bound it.
- A sweep waits for one transcript read per folder that still has a thread not
  yet alerted today; `thread-cost` waits for at most one such read.
- A transcript past the per-file read cap is read only up to the cap, so the
  tail of today can be missed. The daemon log names such partial reads once per
  thread and day.
