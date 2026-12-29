---
status: accepted
date: 2026-12-17
tags: [reviews, slack, github]
affected_components: [crates/fleet/src/daemon/prs.rs, crates/fleet/src/daemon/slack]
---

# A Slack review only comments on the PR

A review requested from Slack could approve another person's PR when the council and its validator reported nothing. On nine labelled PRs, the single-command review that replaces the council still missed 4 of 15 known defects, so the absence of a finding is not enough to approve with the owner's account. The review now posts its findings as one GitHub comment review, never approves and never requests changes.

A review with no finding gets its own `clean` verdict instead of `approved`: :ok_hand: on the request, `rien à signaler, pas d'approval` in the thread, and the end of the follow-up once the PR is seen at the reviewed head. The owner's own approval of the current head ends it too. Reusing `commented` would have kept a clean PR under follow-up and reviewed it again at every push.

`approved` stays readable for reviews already stored or running at the upgrade, always with GitHub's confirmation. `[council] marker` no longer does anything; the key is still accepted so a host that sets it keeps starting.

Amended 2026-12-22: with `[council] auto-verdict = true`, off by default, the owner lets a requested review approve or request changes with their account, and accepts the misses above. On their host 19 of 44 requested reviews had ended without a clear answer. Without the option, a review still only comments. Either way the verdict in Slack is the one GitHub holds for the reviewed commit, not the one the report words: an approval the owner gives by hand during the review counts too. A run that ends without a verdict starts again by itself, four times at most, instead of asking the owner to restart it: each attempt first reads whether GitHub already holds one, so a verdict is never posted twice.

Amended 2026-12-29: a verdict no longer ends the follow-up. An approval says that one commit was right, and an author who pushed after it got no second look while GitHub kept the approval. The follow-up now ends when the PR is merged or closed, or after 5 runs in a row without a commit that passes. A commit that passed starts no run by itself, whatever its author replies. Requests made in Fleet Desktop or a terminal are followed the same way, one at a time for a PR. The cost is one review for each push that is followed by 5 quiet minutes, a rebase included.

## Considered options

- Keep approving when nothing is found: the reviewer's misses would become approvals.
- Map a clean review to `commented`: it reads as remaining feedback and restarts the review.
