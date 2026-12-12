---
date: 2026-11-14
status: accepted
---

# 28. Specialists are consultants, not owners of a repo

Status: accepted, 2026-11-14. Supersedes the ownership part of [ADR 0024](0024-specialists-own-domains-and-dispatch-threads.md).

ADR 0024 made the chief delegate first: `fleet thread start` from the chief on a repo a specialist lists was refused (`thread start refused: <owner/name> belongs to specialist <name>; ...`). Measured on the work Mac, the owner hit 33 refusals (this one, steer, ask thread, Slack one-shot), while the specialists' asks were answered in about a minute. The cost was the refusal, not the specialist. The owner wants one main interlocutor who acts freely, and specialists kept as optional consultants.

## Decisions

- **The chief starts threads on any repo.** The refusal in `daemon/threads.rs` is removed. A discussion, a repo whose origin does not read as GitHub, the owner and a specialist's own start were already allowed and stay so.
- **Specialist routing is a hint.** `fleet context` carries `consultants`: for each specialist, its `agent`, `repos`, `routing` and an `advice` line. The chief reads it and chooses; nothing is blocked.
- **Specialists keep their roles that are not exclusion.** They still own the events on their repos (feedback, red CI, failed threads), start and follow their own threads, answer asks and their threads' questions, and `ops` and `generalist` are unchanged.
- **The five guardrails stay**, none is lifted here: a worker never acts as the owner, merge is by the owner or `generalist`, the plan question is the owner's, asks have no cycle and at most 3 levels, and the same-cause wake breaker (ADR 0006).

## Considered Options

- **Keep the refusal and add an override flag.** Rejected: the flag is a refusal the chief learns to bypass, with the same friction.
- **Remove the specialists.** Rejected by the owner: their asks are fast and useful.

## Consequences

- A chief thread and a specialist's event wake may now work the same repo. The PR events of a chief thread (feedback, red CI) follow that thread, not the repo's specialist: the specialist gets an event only when no thread owns it, so it does not supervise the chief's threads automatically.
- Per-specialist caps (ADR 0024 guardrails) are untouched here; a later slice decides them.
