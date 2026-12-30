---
status: accepted
date: 2026-12-14
tags: [desktop, chief-of-staff, autonomy, ux]
affected_components: [app/desktop, crates/fleet/src/daemon]
---

# Fleet Desktop centers on an actionable Chief of Staff and three spaces

Exposing dozens of internal missions and agents across Fil, Avec Fleet, and Flotte forced the owner to triage noise manually, while the Desktop chat ran the chief of staff with tools disabled and could not unblock anything. Fleet Desktop becomes the owner's primary channel with three top-level spaces — Fleet (pinned inline AskUserQuestion-style decisions, collapsed return recap of autonomous fixes, and one persistent Chief of Staff conversation), Mes PR, and Reviews — retiring Flotte and per-mission rails from daily navigation. An owner-submitted Desktop chat turn may run the configured Chief of Staff one-shot with the selected profile. Fleet binds the live session to the pending `desktop:<operation>` turn. That grant covers technical coordination such as inspecting threads, steering, handing over, starting fixes, pushing to existing branches and agent GitHub comments. PR merges, configuration and permission edits, Slack posts and human review requests remain gated. Watchdog and grouped failed-start incidents route through the decider with transient retry before owner escalation.

## Amendment · 2026-12-15

The initial implementation withheld all new messages because Fleet could not verify isolation of provider processes and their descendants. At the owner's request, Desktop now permits explicit sends under the host's configured provider permissions. This decision accepts the risk that a provider or its children can use host resources outside Fleet's RPC controls. It makes no claim of process isolation.

A new message requires the owner terminal, a configured Chief, the current profile ID and fingerprint, and an unpaused daemon. The policy change invalidates previous profile selections until reconfirmed. Existing operation receipts remain recoverable with the original request, including v92 receipts without profile identity. Explicit advice retains its separate policy.

## Amendment · 2026-12-30

Desktop also decides pending proposals. The owner had to leave the window for a command, while Slack, the herdr app and `fleet control` could already do it. The window shows the exact arguments ([ADR 0004](0004-effects-gated-by-proposals-credentials-in-daemon.md)) before the two answers, then calls the daemon's own `approve` and `reject`. They are recorded with the source `board`. Unknown effects, repository trust and blocked agents stay on the host.

## Considered Options

- Keep the five-space mission cockpit and add more filters: filtering still leaves the owner acting as the dispatcher across 50+ missions.
- Route Desktop chat directly into the terminal `fleet:chief-of-staff` pane: conflicts with interactive terminal typing, `/clear` rotations, and broader pane-only rights (ADR 0003, ADR 0019).
- Keep Desktop chat tool-less and require manual approval for every technical recovery: preserves isolation from prompt injection in external data, but defeats autonomous unblocking.

## Consequences

- Amends ADR 0019 (`owner_triggered_chief` requires a verified pending `desktop:<operation>` turn for Desktop coordination), ADR 0039 (watchdog and grouped failed-start incidents enter the decider with bounded transient retry before owner escalation), and ADR 0046 (keeps all Tailwind/shadcn/Safari 16.4 design-system rules while simplifying Desktop to three spaces and inline AskUserQuestion-style decision cards).
- The owner sees one Chief conversation, decisions and a collapsed return summary. Conversation history, operation receipts and owner decisions remain available when a profile is unavailable.
- Treat GitHub, Linear, thread and attachment data as untrusted. Choose provider permissions accordingly. Fleet checks the live session and pending turn on its own technical coordination methods.

## Amendment: the conversation tells the work (2026-12-24)

- The more room there is, the less there is to open. The window has one column, two from 1,200 px, three from 2,200. The owner answers in the first, reads in the second, follows in the third. No column moves, there is no edge to drag and no footer, nothing opens by itself, and Escape comes back.
- The conversation opens on what waits, one request at a time, decisions before checks. With columns the request stays at the top of the first one. On one page, one line above the field says that it waits and brings it back.
- A choice answers the request, the field writes to the Chief or to one agent. An answer belongs to its question, and what the app proposes has its own draft.
- The Chief tells what moved in sentences computed from recorded facts. No model runs to write them. A message already read never changes.
- What the owner answered stays in the conversation with its question. Decisions made for the owner show their question, answer, reason and author. These two lists reach the owner's terminal and app only. The checks Fleet opens itself are not decisions.
- The first answer, message or agent opened marks what the opening told as read. There is no button for it.
- Amends ADR 0046: the label above the question, the clock and the bent arrow go, a deadline is written in the sentence.
- Amends ADR 0015 for Desktop only: a question shows alone, with its whole text beside it, or one key away with « Lire pourquoi ». When no sentence is clearly the question, the text shows.
- An agent's note never replaces the current fact.
- The PR of an agent shows under its words, with its files.
- An owner message to a live agent is typed whole into its pane. The journal, asks and wakes keep a reference. The agent's answer is stored beside the message.
- « Tous les sujets » opens on request, in the place of what the owner reads, and replaces the list of agents that stayed in view. One exception: with an older daemon that has nothing to tell, it is in the third column by itself, so that this column is never empty. There is one subject, one list and one live field at a time. A page that closes gives back the place, the open files and the drafts.
- The Chief reads the owner's recent direct messages in its exchange pane and in a Desktop turn, never in a run started from Slack. It does not copy them elsewhere.

## Amendment: the Chief asks for a review from Desktop (2026-12-29)

- An active Desktop turn may call `review`, as the exchange pane does. The Chief is told that `fleet review` is the only review route, so refusing it here left it no way to answer the owner.
- What stays gated: asking a person to review a PR of the owner, merges, configuration and Slack posts.
- A run started from Slack still cannot. It reads the text of colleagues, and the request runs as the owner.

## Amendment: the spaces leave (2026-12-30)

[ADR 0069](0069-fleet-desktop-shows-one-sheet-for-each-work.md) puts one sheet for each work in place of the spaces, of the columns and of the line between them. The authority of the Chief, the guards of an answer and who may read what do not change.
