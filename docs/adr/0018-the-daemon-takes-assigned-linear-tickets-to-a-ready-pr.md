---
date: 2026-12-01
date_source: first git publication
status: accepted
---

# The daemon takes the owner's assigned Linear tickets to a ready PR

The owner started each ticket's thread and drove its four steps (plan, Pi security pass, review, PR) by hand, so fleet waited on the owner for work already decided in Linear. With `[linear]` set, the daemon now polls Linear every 5 minutes with the owner's personal API key from the Keychain, records each ticket assigned to the owner in a Todo state of a mapped team, and has a triage one-shot rate it: Etabli tier, security, and three confidence axes. In shadow mode it only notifies what it would do. In live mode the owner must approve the exact ticket and routing context before a ticket in folders Claude trusts gets a coordinator thread in a repo-less intake project; that coordinator starts one worker on the ticket's branch and hands it over between Claude and Pi, and the worker ends on a ready PR, never merged. This is a wake rule built into the daemon and switched per project (ADR 0003): a Linear poll result wakes the triage model, never the interlocutor.

## Considered Options

- A Linear webhook: needs an HTTP listener reachable from Linear, and the daemon only listens on its unix socket.
- A tick agent reading Linear through MCP: a model woken every 5 minutes to find nothing, against ADR 0003, and a tick cannot start a thread.
- Ask the owner before every start: originally rejected for an out-of-the-loop flow, then adopted by the authorization amendment below.
- A new `folder` start parameter for coordinators: a repo-less project gives the same folder with no new parameter, and ADR 0017 already lets a coordinator start workers in another project.

## Consequences

- The daemon writes Linear without a proposal, an exception to ADR 0004: only the ticket's state, to the team's first `started` state, once per ticket (ADR 0005: the attempt is recorded before it is sent). It posts no comment and changes nothing else.
- Amended 2026-12-09: a failed move is retried at later polls, up to three attempts in all, and only while the issue is still unstarted.
- ADR 0004's push exception grows: a worker may open its own branch's PR as a draft, edit its body and mark it ready. It never merges, approves, requests reviewers or posts a review. Only instructions and branch protection hold it there, since sessions still reach GitHub with the owner's `gh` login.
- The triage one-shot runs with no tool and no MCP server: the ticket text is untrusted data. The coordinator and the worker are ordinary threads that read it too, under the threat model of ADR 0004.
- The key lives in the Keychain and in daemon memory until a failed request or restart; curl reads it from stdin with `.curlrc` off and a bare environment. Any process of the owner's user can still read the Keychain item.
- At most 2 triages run at once and 4 tickets live at once. These are concurrency caps, not budgets (ADR 0006): spend stays recorded, and the existing breakers stop a looping thread.
- An owner question with no session, a ticket's trust question as well as a thread or tick breaker, now notifies like a pane question.

## Amendment: owner-origin start authorization (2026-11-22)

Assignment to the API viewer does not identify who assigned the ticket, so it is intake, not authorization. Every live start now requires an owner-only `go` answer whose digest binds the ticket ID and content, team, project, repository, branch, the specialist or coordinator it goes to, start number and ticket revision. A content or routing change invalidates that answer. The former `ask: false` bypass is rejected, and model confidence controls only the uncertainty details shown with the mandatory approval.

## Amendment: review feedback on the worker's own PR (2026-11-09)

The owner authorized automatic repair only for PRs attached to a live Fleet code
thread. Its existing worker may reply in existing review threads using
write-direct and resolve a thread after checking the finding, running the
relevant checks and pushing its fix. It leaves disagreements open. This exception
does not permit submitting a review, approval or merge. The existing wake policy,
pause and review breaker still apply; feedback never starts a second worker.
