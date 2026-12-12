---
date: 2026-11-18
status: accepted
---

# 32. Fleet follows two review watchers and requests the owner as reviewer

Status: accepted, 2026-11-18. Amends [ADR 0004](0004-effects-gated-by-proposals-credentials-in-daemon.md) for one effect.

On the work Mac, the etabli watcher behind `[sources] pr-review-watch` was stopped, and a team plugin's review watcher took over other authors' PRs. Fleet read a watcher that no longer ticked and dropped review requests into a mailbox nothing read. The owner decided two things: a Fleet review request on another author's PR adds the owner as GitHub reviewer, and the owner's own PRs keep their dry-run review through an etabli watcher restricted to that job (its `own-only` mode).

## Decisions

- **Two watchers, one snapshot.** `[sources] review-watch` points at the team watcher's data folder. `fleet context` merges both sources into `reviews`: each PR carries its `source`, and `watchers` lists each watcher's name, health and last tick. An own PR shows its etabli row; the team watcher's `skipped own pull request` decisions are left out.
- **One effect, outside the proposal path of ADR 0004.** On an explicit owner request for another author's PR (`fleet review`, a Slack mention or shortcut), the daemon sends one GitHub review request under the owner's account (`requested_reviewers`). It does so only after read-only checks, each refusal answered with its reason and no write: PR open and not draft, repository owner watched, watcher healthy, no run of the watcher for this head, PR not set aside at this head, not already reviewed by the owner at this head, owner not already requested.
- **The watcher decides the review.** It takes the request at its next tick. Under its `auto` mode it may then approve; that approval belongs to the team watcher, not to Fleet.
- **No stored state for a team-watcher request.** No row, receipt, settlement or retry, and no migration. The verdict lives on GitHub and on the board. A failed request is reported with its status and the owner asks again; a failed watcher run is retried with the watcher's own `retry` command, which the reply names.
- **The native engine is excluded.** Config load refuses `[sources] review-watch` together with `[reviews] agent`: the engine would review the same request.
- **Own PRs stay on the etabli watcher**, in `own-only` mode, as a v2 `dry-run` that posts nothing. Once the `review-watch` key is set, a foreign request is never published to the etabli mailbox, and a foreign `watcher` row left by the previous build settles once as inconclusive ("watcher replaced: ask again"). The worker fallback also refuses a PR the team watcher's snapshot lists.

## Consequences

- Fleet's guarantee is on its own writes: asking twice, at once, or after a restart sends one request per head. One case stays outside its reach: the team watcher starts a run after Fleet's last read and before GitHub takes the request. If that run was a verify-fixes round that settled the findings at this head, the watcher can then start a validator there, and the owner's account posts two reviews on that head. This window is accepted.
- Fleet can no longer report the verdict in the request thread for a team-watcher request; it only links the follow-up (the DM, the board, the PR). The Slack shortcut's first reply no longer promises a published verdict.
- The owner's GitHub login, not a Fleet proposal, is what the request spends. The write is narrow (one reviewer on one PR) but not gated by approval, like the Slack-requested reviews of ADR 0020.

## Considered Options

- **A request entry in the team watcher.** Rejected by the owner: it needs a new entry point in a plugin Fleet does not own.
- **Tracking the run in Fleet's database** (intent, reconcile, verdict in the thread). Rejected: it added a state machine, a migration and many races for a run the watcher already records. Reading the watcher's state and GitHub is enough.
