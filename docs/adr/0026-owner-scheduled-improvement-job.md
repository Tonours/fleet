---
date: 2026-12-01
date_source: first git publication
status: accepted
---

# 26. An owner-scheduled job prepares bounded improvement drafts

Status: accepted

The owner requested a daily analysis of Fleet usage and PR-review evidence on
the owner's Mac, at 09:00 Europe/Paris, with up to three proposed actions and draft
PR preparation. Merges remain a human decision.

This is an explicit, narrow exception to [model wake policy](0003-models-woken-only-by-owner-tick-or-own-work.md)
and [proposal-gated effects](0004-effects-gated-by-proposals-credentials-in-daemon.md).
It does not add an actor to the daemon or widen an existing actor's permissions.
The external job uses native Pi and GitHub authentication; credentials never
enter its configuration, evidence, reports or PRs.

A deterministic LaunchAgent collects bounded evidence before deciding whether
to invoke Pi. Pi Durable checkpoints the phases. External effects still need
separate intent/result receipts, consistent with [at-most-once effects](0005-effects-run-at-most-once.md):
an uncertain paid call is never resubmitted, and uncertain publication requires
remote reconciliation. Durable itself does not provide external exactly-once.

The owner authorization supplies the publication decision required by
[shadow candidate policy](0022-native-shadow-candidates-require-explicit-owner-publication.md)
only for one verified broken relative Markdown link in the documented allowlist.
The host offers replacement IDs and applies one href change; Pi cannot write
arbitrary patches or run tools. Other improvements remain proposed tasks.
At most one generated PR may be open globally; the job never merges.

Private Fleet review text and bounded document context may reach the configured
judge. Raw conversation text, commands and private work-project evidence do not.
Reports distinguish sampled flags, opinions and operator-verified findings.
Neither a judge score nor token volume establishes correctness or savings.

See [daily improvement](../daily-improvement.md) for installation, coverage,
recovery and the remaining limits.
