---
date: 2026-11-26
status: accepted
---

# 37. An approval survives a push

Date: 2026-11-26

Status: accepted

## Context

Fleet previously kept a human `APPROVED` review only when its `/commit/oid`
matched the PR's current `/headRefOid`. On repositories that do not dismiss
stale pull request approvals on push, GitHub still reports `reviewDecision:
APPROVED` and keeps the reviewer's latest opinion as `APPROVED`, while Fleet's
owner PR state, morning recap, board approval age and `PR approved` notices
dropped the approval as soon as a follow-up commit landed.

## Decision

Human approval signals follow GitHub's latest opinionated reviews rather than
requiring the approval to match the current head commit:

- `review_approvals` keeps every `APPROVED` entry in
  `latestOpinionatedReviews` authored by a trusted `User` other than the viewer,
  regardless of `/commit/oid`.
- `approvals` (the `PR approved` notification list) is built from those same
  `latestOpinionatedReviews` entries (carrying each review's URL and reviewed
  commit OID), so an approval replaced by a change request or dismissed by
  GitHub is not announced, notifications name the commit actually reviewed, and
  an older active approval is never hidden past `reviews(last: 30)`.
- The head-bound checks that prove a review run published its own review on a
  requested commit (`reviewed_at_head`, `posted_review`, `Approval::Moved`,
  watcher completion) remain tied to the exact head SHA so an older review
  cannot close or block a run on a newer commit.

## Consequences

- Owner PR state, morning recap classification, board approval age and `PR
  approved` notices agree with GitHub after a push on repositories that keep
  approvals across pushes.
- Repositories configured to dismiss stale approvals on push still clear the
  approval because GitHub transitions the review out of `APPROVED` in
  `latestOpinionatedReviews`.
- On first deployment, tracked PRs already approved on an older commit receive
  one late `PR approved` notice per unseen active approval id.
