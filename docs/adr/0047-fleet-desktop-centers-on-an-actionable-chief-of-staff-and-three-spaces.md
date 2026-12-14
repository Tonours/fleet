---
status: accepted
date: 2026-12-14
tags: [desktop, chief-of-staff, autonomy, ux]
affected_components: [app/desktop, crates/fleet/src/daemon]
---

# Fleet Desktop centers on an actionable Chief of Staff and three spaces

Exposing dozens of internal missions and agents across Fil, Avec Fleet, and Flotte forced the owner to triage noise manually, while the Desktop chat ran the chief of staff with tools disabled and could not unblock anything. Fleet Desktop becomes the owner's primary channel with three top-level spaces — Fleet (pinned inline AskUserQuestion-style decisions, collapsed return recap of autonomous fixes, and one persistent Chief of Staff conversation), Mes PR, and Reviews — retiring Flotte and per-mission rails from daily navigation. Owner-submitted Desktop chat turns run the configured Chief of Staff one-shot with a verified `desktop:<operation>` chain so `owner_triggered_chief` grants full technical coordination (inspecting all live threads, steering, handing over, starting fixes, pushing to existing branches, and agent GitHub comments as needed) while keeping PR merges, `fleet.toml`/agent-permission edits, Slack posts, and human review requests gated; proactively, watchdog and grouped failed-start incidents route through the decider with transient retry before escalating to the owner.

## Considered Options

- Keep the five-space mission cockpit and add more filters: filtering still leaves the owner acting as the dispatcher across 50+ missions.
- Route Desktop chat directly into the terminal `fleet:chief-of-staff` pane: conflicts with interactive terminal typing, `/clear` rotations, and broader pane-only rights (ADR 0003, ADR 0019).
- Keep Desktop chat tool-less and require manual approval for every technical recovery: preserves isolation from prompt injection in external data, but defeats autonomous unblocking.

## Consequences

- Amends ADR 0019 (`owner_triggered_chief` accepts a verified pending `desktop:<operation>` turn, matching owner Slack one-shots), ADR 0039 (watchdog and grouped failed-start incidents enter the decider with bounded transient retry before owner escalation), and ADR 0046 (keeps all Tailwind/shadcn/Safari 16.4 design-system rules while simplifying Desktop to three spaces and inline AskUserQuestion-style decision cards).
- Good, because Desktop scales calmly from 5 to 500 missions: the owner talks to one actionable Chief of Staff and only sees irreducible choices plus a collapsed return summary of autonomous fixes.
- Accepted risk, because giving Desktop chat one-shots configured Chief tools exposes them to prompt injection from read GitHub/Linear/thread data within the existing daemon guards (`fleet merge`, `fleet.toml`, agent definitions, and human Slack/review gates remain enforced outside the prompt).
