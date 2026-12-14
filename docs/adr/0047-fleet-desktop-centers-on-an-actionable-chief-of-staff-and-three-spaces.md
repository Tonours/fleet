---
status: accepted
date: 2026-12-14
tags: [desktop, chief-of-staff, autonomy, ux]
affected_components: [app/desktop, crates/fleet/src/daemon]
---

# Fleet Desktop centers on an actionable Chief of Staff and three spaces

Exposing dozens of internal missions and agents across Fil, Avec Fleet, and Flotte forced the owner to triage noise manually, while the Desktop chat ran the chief of staff with tools disabled and could not unblock anything. Fleet Desktop becomes the owner's primary channel with three top-level spaces — Fleet (pinned inline AskUserQuestion-style decisions, collapsed return recap of autonomous fixes, and one persistent Chief of Staff conversation), Mes PR, and Reviews — retiring Flotte and per-mission rails from daily navigation. An owner-submitted Desktop chat turn may run the configured Chief of Staff one-shot only when Fleet can enforce process and descendant isolation and bind the live session to the pending `desktop:<operation>` turn. That grant covers technical coordination such as inspecting threads, steering, handing over, starting fixes, pushing to existing branches and agent GitHub comments. PR merges, configuration and permission edits, Slack posts and human review requests remain gated. Watchdog and grouped failed-start incidents route through the decider with transient retry before owner escalation.

This v92 update refuses new Desktop Chief messages for Codex, Claude and Pi. Codex previously bypassed its approval and sandbox checks. Claude's tool options and Pi's command guard limit particular tool calls. The Fleet socket gate restricts authenticated RPCs, while process isolation must also cover the provider and its descendants. New messages fail with `invalid` before a turn is written. The Desktop catalog, conversation and snapshot expose the temporary lack of availability. Only the explicit advice route can request Desktop advice under its existing policy.

An authorized retry can recover a v92 receipt even while paused or after restart and profile removal. The stored conversation, predecessor and message must match the request in the same journal epoch. v92 receipts cannot attest to the profile or provider used.

## Considered Options

- Keep the five-space mission cockpit and add more filters: filtering still leaves the owner acting as the dispatcher across 50+ missions.
- Route Desktop chat directly into the terminal `fleet:chief-of-staff` pane: conflicts with interactive terminal typing, `/clear` rotations, and broader pane-only rights (ADR 0003, ADR 0019).
- Keep Desktop chat tool-less and require manual approval for every technical recovery: preserves isolation from prompt injection in external data, but defeats autonomous unblocking.

## Consequences

- Amends ADR 0019 (`owner_triggered_chief` requires a verified pending `desktop:<operation>` turn for Desktop coordination), ADR 0039 (watchdog and grouped failed-start incidents enter the decider with bounded transient retry before owner escalation), and ADR 0046 (keeps all Tailwind/shadcn/Safari 16.4 design-system rules while simplifying Desktop to three spaces and inline AskUserQuestion-style decision cards).
- The owner sees one Chief conversation, decisions and a collapsed return summary. Conversation history, operation receipts and owner decisions remain available while new Chief messages are disabled.
- Treat GitHub, Linear, thread and attachment data as untrusted. Enabling a profile requires evidence that process and descendant isolation and the pending-turn authority check constrain the effects of a prompt injection.
