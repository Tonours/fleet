---
status: accepted
date: 2026-12-19
tags: [slack, linear, authority]
affected_components: [crates/fleet/src/daemon/slack/intent.rs, crates/fleet/src/daemon/slack/router.rs, crates/fleet/src/daemon/linear.rs, crates/fleet/src/daemon/linear/fix.rs, crates/fleet/src/storage/db/fix_grants.rs]
---

# A Slack fix is the owner's go for a Linear ticket

The owner wanted to say `@fleet fix ENG-12` in a Slack thread and have fleet fix that ticket, without first assigning it in Linear, moving it to Todo and then clicking the intake's approval card. The owner's mention is now that go: fleet assigns the ticket to the owner when nobody holds it (a ticket assigned to someone else is refused), moves it to its team's first unstarted state when needed, and records a grant that answers `go`, as the owner, on the intake's own approval question for that ticket.

The grant does only what the owner's click would do. Triage, slots, missions, the PR flow and the lifecycle stay the intake's, and `check_trust` still re-derives the approval digest. The grant is bound to the ticket's project, its team and a hash of the intake's triage text with only the state name left out, so the move to Todo keeps it valid, and checked again when it answers (a reopen checks only project, team and freshness, since the stored snapshot is the old one until the new triage) and any edit of the title, description, priority, labels, sub-issues or comments voids it. It lasts 2 hours, applies only while the project is `live`, fleet is not paused and no Desktop mission holds the ticket, reopens a closed ticket at most once, and ends at queueing, at the owner's `skip` (which wins) or at expiry. A grant that does not apply leaves the usual question.

The ticket comes from the owner's text, else from the owner's own thread messages and fleet's own ticket-link replies; colleagues' and bots' text never names it, so a colleague cannot point the owner's go at another ticket. Several candidates, none, or a thread read only in part refuse instead of guessing.

The Linear write is the owner's command and limited to the assignee and the state; when it fails, the grant is dropped. Linear has no conditional update, so a change made during the round trip can be overwritten; a content edit after fleet's read changes the hash and the grant does not apply. A ticket edited or commented after the owner's Slack message is refused, so the grant binds only a version the owner could have read.

## Considered options

- Post the approval card anyway: a second round trip for a request the owner already typed.
- Start a worker thread directly from Slack: a second path beside the intake, with its own slots, missions and lifecycle to keep in step.
- Approve without a content binding: an edit by anyone between the command and the triage would be approved in the owner's name.
- Fix a ticket named only by colleagues' messages: their text would choose what the owner approves.
