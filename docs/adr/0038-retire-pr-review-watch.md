---
date: 2026-11-26
status: accepted
---

# 38. Retire pr-review-watch and own-PR dry-run autofix

Date: 2026-11-26

Status: accepted. Amends [ADR 0032](0032-fleet-follows-two-review-watchers-and-requests-the-owner-as-reviewer.md).

## Context

Under ADR 0032, Fleet followed two external review watchers: `review-watch`
for other authors' pull requests, and `pr-review-watch` (from Etabli, in `own-only`
mode) solely for private dry-run council reviews of the owner's own PRs and their
two-pass `pr_autofix` loop. Running `pr-review-watch` added a second launchd job,
daily launch-cap congestion, macOS lock-recovery bugs, and a live-Linear config
requirement for `[sources] pr-review-watch`. Meanwhile, automatic fixing of GitHub
review feedback on the owner's own PRs is already handled independently by Fleet's
GraphQL feedback pipeline (`EventKind::Feedback` -> `threads.admit_pr_feedback`,
plus Slack `Handle feedback` and `on = "feedback"` automations for untracked PRs).

## Decision

Retire `pr-review-watch` and its own-PR dry-run autofix loop completely:

- Remove `[sources] pr-review-watch` from `fleet.toml` schema and lift the
  live-Linear config requirement for `[sources] pr-review-watch` and `[slack]`.
  Keep `[reviews] agent` mutually exclusive with `[sources] review-watch`.
- Keep `[sources] review-watch` as the sole external review watcher for
  other authors' PRs (GitHub reviewer request via `request_watcher_review`,
  working with or without `[slack]`; worker fallback remains for foreign PRs
  when `review-watch` is unset and `[slack]` is configured).
- Remove the Etabli watcher reader, `requests/` mailbox, `pr_autofix` runtime
  (`storage/db/autofix.rs`, `first_reviews`, `delta_reviews`, `admit_autofix`),
  dry-run gating on `pr_ready`, dry-run labels in `recap`, and dry-run
  instructions in Linear worker/coordinator/specialist prompts.
- Refuse `fleet review <own-pr>` cleanly before `pending_slack_review_for`
  deduplication so no posting worker is ever started on the owner's own PR.
- Keep `SCHEMA_VERSION` at 69 so existing `fleet.sqlite` databases upgrade
  without a destructive migration and historical `metrics()` reads remain intact.
  Filter `pending_slack_review_for` to `executor = 'thread'` so any legacy
  pending `executor = 'watcher'` row settles once as `inconclusive` (or delivers
  its already-persisted verdict) without blocking a new worker request.
- Keep automatic fixing of GitHub review feedback on the owner's own PRs intact
  through `EventKind::Feedback` -> `threads.admit_pr_feedback` (tracked PRs) and
  Slack `Handle feedback` / `on = "feedback"` automation (untracked PRs).

## Consequences

- Only one external review watcher (`review-watch`) remains in Fleet's
  configuration, health tracking, board, exchange context, and Slack topo.
- Own same-repository PRs become `Ready` as soon as CI is green and no review
  thread opened by someone else is unresolved, without waiting on a private
  dry-run review.
- Linear workers and coordinators no longer wait for a dry-run verdict after
  pushing a green non-draft PR; they continue waking automatically on CI
  failures and GitHub review feedback.
