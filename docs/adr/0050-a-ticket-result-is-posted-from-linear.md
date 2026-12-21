---
status: accepted
date: 2026-12-19
tags: [slack, linear, authority]
affected_components: [crates/fleet/src/daemon/slack/tickets.rs, crates/fleet/src/daemon/linear.rs, crates/fleet/src/daemon/daemon.rs, crates/fleet/src/storage/db/slack_tickets.rs]
---

# A ticket result is posted from Linear

A `@fleet ticket` discussion ([ADR 0049](0049-a-slack-mention-delegates-a-ticket.md)) put the ticket's link only in its report, so the people in the Slack thread never saw which ticket came out of it. Fleet now posts one line in the mention's thread when the discussion resolves: `Ticket Linear : <https://linear.app/<workspace>/issue/KEY|KEY>`, with no title, no found-or-created label and no unfurl.

The discussion only names the ticket: the last non-empty line of its report, or of its body when the `## Remember` section the discussion preamble asks for closes the report, is `fleet-ticket-result: <KEY>`. Fleet reads that issue from Linear with its own key and builds the line from Linear's answer, posting only when the identifier is the key, the URL is a plain `linear.app` issue URL of that key, and the issue's team is one a fleet project maps. A steered discussion can at worst point at another ticket of a mapped team; it cannot put its own text, a foreign link or a mention in the channel. A title was left out because it is written from colleagues' messages and may carry what they would not want repeated in public; for the same reason the link is rebuilt from the workspace and the key, dropping the title slug Linear puts in its URLs. The key alone still tells the channel that the ticket exists, including one the discussion was steered to reuse.

The request is recorded when the discussion starts (`slack_tickets`), and the reply goes through the notice writer: a send line before the post, the history check before any second send, and an `attempted_at` mark so a restart never posts it twice. A reply not settled within a day is dropped with its send line, token or not, and the writer checks the row is still open right before each send. A crash between the discussion's start and the record, or between the mark and the send, loses the reply silently: the owner still has the report.

## Considered options

- Post the discussion's own summary: it is written from untrusted thread text and needs no Linear check, so a steered run could post anything.
- Post the title too: more useful at a glance, but it repeats thread content in public, against the two-sentence, nothing-sensitive rule for public posts.
- Post into the thread from the discussion itself with a Slack tool: it would need Slack write access for every discussion.
