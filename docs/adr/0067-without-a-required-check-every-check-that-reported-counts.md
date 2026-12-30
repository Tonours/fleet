---
status: accepted
date: 2026-12-30
tags: [factory, github, etabli]
affected_components: [crates/fleet/src/daemon/orders/look.rs, crates/fleet/src/daemon/orders/judge.rs, app/desktop/src/OrderFlow.tsx]
---

# Without a required check, every check that reported counts

[ADR 0055](0055-an-order-carries-one-change-to-its-merge-on-recorded-evidence.md) takes as evidence the checks that the base branch requires, and held every order of a branch that requires none. Only an administrator can add that rule. An owner who may only write saw their order stop on a green CI, once the change was built.

**When the base requires no check, every check and status that reported on the last commit of the PR counts.** All of them must be over, with one passed at least and none failed. A failed one goes back to the agent. A skipped or neutral one proves nothing and blocks nothing. A branch that requires checks keeps the rule of ADR 0055, unchanged.

**The order says from its start that this proves less.** Fleet cannot tell what should have run: a workflow that the PR removes or turns off is not missed. When the PR changes files of the CI, the order names them to the reviewer and to the owner.

**Fleet does not conclude early.** GitHub lists a job when its turn comes, and never says how many will follow. A workflow run that is not over counts as running, even when each job it lists has passed. A job counts by its last run when the same change ran again, as when the title of the PR is corrected. A later run that skips the job leaves the last result. A run started by hand can have other inputs: a failed one keeps counting, and only a cancelled one gives way to the next. The checks have passed when nothing changed among them for one minute, on a commit known for three. No check at all takes ten minutes to conclude.

**An order without any check is held, with what write access allows.** Its owner takes the PR out of draft when its CI skips drafts, starts a workflow on the branch, or adds one to the base. The order goes on by itself once a check reports. Fleet changes no rule and no protection of a repository.

## Considered options

- **Keep the hold.** Rejected: it asks the owner for a right they do not have, and the green CI in front of them already proves something.
- **Follow the rollup state of GitHub.** Rejected: a cancelled run leaves it failed for good after a newer one passed, and it can pass before the next job is listed.
- **Compare with the checks of the base.** It would notice one that disappears. Left out: a PR and its base seldom run the same jobs, so the order could wait for one that never comes.
- **Let the project's file list the checks to expect.** Left out: a second list to keep up to date, away from the CI it describes.

## Consequences

- Good: an order goes on in a repository that its owner does not administer. One that was held for this goes on too, without a new build.
- Bad: a single check of little worth is enough. The order shows each one that counted.
- Bad: a CI that reports for the first time more than three minutes after the others is seen late, sometimes during the review. It still counts until the merge.
- Such an order costs one more request to GitHub each time its PR is read. Every start costs one.
- Fleet proposes nothing for the line of the project from these checks: their names are not the owner's choice ([ADR 0057](0057-a-line-learns-only-by-its-owner.md)).
- A required check stays the better proof. Once the rule exists, the next reading follows it.
