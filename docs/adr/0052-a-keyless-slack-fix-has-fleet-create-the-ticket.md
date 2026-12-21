---
status: accepted
date: 2026-12-21
tags: [slack, linear, authority]
affected_components: [crates/fleet/src/daemon/slack/router.rs, crates/fleet/src/daemon/slack/tickets.rs, crates/fleet/src/daemon/slack/chief.rs, crates/fleet/src/daemon/linear.rs, crates/fleet/src/daemon/linear/fix.rs, crates/fleet/src/daemon/threads.rs, crates/fleet/src/storage/db/slack_tickets.rs]
---

# A keyless Slack fix has fleet create the ticket

The owner wanted `@fleet fix` in a thread with no ticket yet to write the ticket and then fix it, instead of `@fleet ticket`, waiting for the link, then `@fleet fix <KEY>`. A fix that names no ticket now starts a discussion whose only output is a draft line: team, title and description. fleet creates the issue itself, takes it through the [ADR 0051](0051-a-slack-fix-is-the-owners-go-for-a-linear-ticket.md) path, and posts the usual public link ([ADR 0050](0050-a-ticket-result-is-posted-from-linear.md)).

The agent cannot write to Linear: the discussion has a reserved slug (`ticket-fix-`), runs on Claude, and every launch path denies it the Linear MCP servers. fleet stores a random issue id before `issueCreate` and sends it as the issue id, so the issue is fleet's by construction, not by a marker the agent could copy. Only Linear's explicit success with that id settles the create; a lost answer is recovered by reading that id, and two misses 10 minutes apart settle it as absent. An issue found only by recovery gets its link and no take, since fleet lacks the values Linear returned.

Before any grant, fleet reads the issue back and compares its team, title and description with the values Linear returned at creation, and requires no priority, comment, label, parent, child or foreign assignee. So an edit between the create and the take refuses, even one made before fleet's first read.

The go stays the owner's only for what the owner alone wrote. When the fix is at top level or every message of the thread is the owner's, read in full from Slack with every subtype counted as someone else, fleet grants as in ADR 0051 (direct). Any other author, fleet's own posts included since they can carry colleague text, makes it a take: fleet moves the issue to Todo and the intake asks the owner go or skip. The thread is read again right before the grant, so a reply that lands during the create also turns it into a take.

One ticket is written per thread at a time, for `@fleet ticket` and keyless fixes alike: an in-process claim with no await between check and insert, plus the pending row, which is written in the thread's own insert transaction. A fix row whose create is still open never expires, so Linear down delays the answer rather than admitting a duplicate. Every outcome but the link is a private reply. The whole flow must finish within 2 hours of the owner's message, the grant's lifetime, checked again right before each Linear write.

## Considered options

- Let the agent create the ticket and prove it with an operation id in the issue: a correlation the agent writes is not a receipt, and the Linear MCP would stay reachable.
- Check Linear's history for who edited the issue: Linear omits early edits, so an edit before the first read would pass.
- Read the issue once and compare later reads with it: an edit before that first read would become the reference.
- Grant whatever the thread holds: a colleague's message would choose what the owner approves.
- Retry a create Linear did not confirm: a create that landed late would become a second ticket.
