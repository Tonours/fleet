# Linear intake

With `[linear]` set, the daemon takes the Linear tickets assigned to you to a ready PR. Every 5 minutes, and again as soon as a triage ends, it reads your tickets in a Todo state of the mapped teams and rates each one. In live mode it starts a thread that plans, implements, reviews and opens the PR. It never merges. See [ADR 0018](adr/0018-the-daemon-takes-assigned-linear-tickets-to-a-ready-pr.md) for the reasons and limits.

## Set it up

1. Create a personal API key in Linear (Settings, Security & access, Personal API keys), then store it in the Keychain of the daemon's Mac. Only `/usr/bin/security` may read it:

   ```sh
   security add-generic-password -s fleet-linear -a fleet -w '<key>' -T /usr/bin/security
   ```

   On Linux the item goes to your keyring, through the Secret Service (`secret-tool`, from libsecret). It prompts for the value:

   ```sh
   secret-tool store --label='Fleet Linear' service fleet-linear
   ```

   The keyring must be unlocked when the daemon reads the key. Any of your processes can read an unlocked keyring.

2. Add the triage agent, a Claude or Pi agent (Codex is refused). Its role leads the triage prompt, and its model rates the tickets. Its own `args` are dropped: the triage runs with no tool, no MCP server and no extension, in a fresh empty folder, so it reads no project file. To move it to Pi, set `kind: pi` and a Pi model.

   ```markdown
   ---
   harness: { kind: claude, model: sonnet }
   ---
   You triage the owner's Linear tickets for fleet.
   ```

3. Add the intake project, with no repos. The coordinator threads live there. Like every project, it needs a body. A coordinator always runs Claude `claude-sonnet-5-5` at effort `medium`, over the project's model and effort.

   ```markdown
   ---
   goal: Take the owner's Linear tickets to ready PRs.
   dir: /opt/me/work/.fleet/linear
   repos: []
   threadHarness: { kind: claude, model: claude-sonnet-5-5, args: ["--effort", "medium"] }
   ---
   Coordinator threads of the owner's Linear tickets live here.
   ```

4. Map a team on each project whose repos take its tickets, in shadow mode first:

   ```markdown
   ---
   goal: Ship the gateway.
   dir: /opt/me/work/.fleet/gateway
   repos: [/opt/me/work/gateway]
   linear: { team: ENG, mode: shadow }
   threadHarness: { kind: claude, model: opus }
   ---
   The gateway service.
   ```

5. Turn it on in `fleet.toml`, then `fleet restart`:

   ```toml
   [linear]
   agent = "triage"
   project = "linear"
   ```

6. In shadow mode, each triaged ticket is noted as waiting for the approval that live mode would require. Once the ratings look right, set `mode: live` and restart.

Open Claude once in the intake project's folder and once in each ticket repo, so it trusts them. A live project needs `binaries.claude`, `binaries.pi` and `binaries.gh`, and the Claude home must hold the `plan-loop`, `plan-implement` and `implement` skills the workers run, else the configuration is refused ([Harness homes](configuration.md#harness-homes)).

## What happens

![Animated diagram: a ticket assigned to you is triaged, and shadow mode stops there; in live mode you say go, a coordinator starts a worker, the PR is ready when CI is green and no review thread is left open, and your merge closes the ticket.](../assets/docs/linear.gif)

1. A poll reads your assigned issues in an `unstarted` state of the mapped teams, all pages. A ticket labelled `fleet:skip` is skipped.
2. The triage rates the ticket: Etabli tier (`small`, `standard`, `high-risk`), security, and three confidence axes from 0 to 1 (requirements, repo, scope). It picks the repo and the branch `<type>/<ticket>-<slug>`, the slug cut to its first 3 words. Three bad answers fail the ticket.
3. Shadow mode stops here. Live mode goes on:
   - Every ticket asks you before it can start, and only you can answer: the decider and other sessions may not authorize a start ([what the approval covers](#what-your-go-covers)). The question reads `<IDENT> "<title>": <triage question> Unsure about <axis> (<value>). go approves this exact ticket revision, repository <repo>, branch <branch>, and starts it as a coordinator thread …` (`hands it to specialist <name>` when one owns the repository, `starts it as an order of <project>`, without a branch, when [the factory takes it](#tickets-for-the-factory)), then what `go`, `skip` and a text alone do. It includes the triage question and any axis rated below 0.7.
   - Configuration rejects `ask: false`. `ask: true` is accepted and optional.
   - A folder Claude has not trusted holds the ticket until it does.
4. At most 4 tickets run at once. Each gets a coordinator thread in the intake project, on `claude-sonnet-5-5` at effort `medium`; the ticket moves to the team's first started state, retried at later polls after a failure, up to three attempts in all and only while the issue is still unstarted. A non-security ticket on a repo a specialist owns goes to that specialist instead, which starts the worker itself ([Agents](agents.md#its-tickets)).
5. The coordinator starts one worker on the ticket's branch:
   - An ordinary ticket: `/plan-implement` at its tier.
   - A security ticket (the `security` label, or the triage's flag): `/plan-loop` to a READY plan, then a Pi session (`zai/glm-5.3`, effort `xhigh`) writes the repro test and the fix and records it as an author in PLAN.md, then Claude implements the rest. Its code-diff adversary comes from neither author family (anthropic, zai). The model is Etabli's `glm` route in `workflow/runtime/model-routing.json`: change both together.
   - Then the worker opens a PR ready for review (not a draft) with the PR body contract and `fixes <ticket>`, runs no council and posts no validator review, ends its turn after each push (fleet wakes it on failed checks and on GitHub review feedback), and fixes CI. Fleet's readiness check marks a same-repository PR ready (drafts are not excluded) when CI is green and no review thread opened by someone else is unresolved.
6. You review and merge. The merge closes the ticket `done` and resolves its threads.

A ticket changed in Linear before it starts (its text, labels, comments, parent or sub-issues) is triaged again. One that Linear no longer lets fleet read, leaves the not-started states (such as `Todo`), is no longer yours, gets the `fleet:skip` label or moves to an unmapped team before it starts is `skipped`, with the reason in its note.

A started ticket unassigned from you, canceled, or moved back to backlog or triage stops its threads, coordinator first. A closed ticket (`skipped`, `failed`, `stopped`, `done`) is taken again, as a new triage, once it is back in your Todo and changed in Linear: removing `fleet:skip` is such a change. A ticket that already had a thread starts again on a new branch, ending in `-r2`, `-r3` and so on.

When a ticket's thread fails, the ticket stays `started` with a note. Retry the thread or resolve it.

A start fleet refuses is not retried at each poll. `ticket ENG-1 is already on thread <project>/<slug> (<id>)` links the ticket to that thread when it is live, top-level and names the ticket, whatever its project or age. Any other start failure (a refusal, an outage) fails the ticket with `start refused: <cause>`; a start cut by a pause or a stop waits in the queue. Relaunch it (`Relaunch` in Slack, or the ticket retry) once the cause is gone: a failed ticket with a triage goes back to the queue and starts without editing it in Linear.

### Tickets for the factory

With `orders: true` in the `linear` key of the team's project, a ticket that you approve starts as an [order](factory.md) and not as a coordinator thread ([ADR 0062](adr/0062-an-approved-ticket-can-become-an-order.md)). It must be rated `standard`, not be a security ticket and have no [desktop mission](#desktop-missions), and a project with [`orders: true`](configuration.md#projects) must hold its repository. Any other ticket goes on as above.

- The order takes the text of the ticket, with your clarification, as its request. Its name is the ticket's key in lower case, then `-r2`, `-r3` and so on when the ticket is taken again.
- It goes before a specialist that owns the repository.
- The merge closes the ticket `done`. Abandoning the order leaves its thread, and so the ticket, as they are: resolve the thread to close both.
- A started ticket that leaves you stops its thread and abandons its order.
- An order refused because a thread already works the ticket fails the ticket, and does not take that thread: resolve it, then relaunch.
- `@fleet fix` in Slack goes the same way, and stays your go.

### What your go covers

The approval is bound to the ticket ID and content, team, project, repository, branch, the specialist, the order's project or the coordinator it goes to, start number and ticket revision. A change to any of them, a specialist registered for the repository or `orders` turned on included, requires a new approval. `@fleet fix` names a ticket and no destination: during its 2 hours it gives that new approval too ([ADR 0051](adr/0051-a-slack-fix-is-the-owners-go-for-a-linear-ticket.md)). A Linear update that changes none of them only makes fleet read the ticket again.

Who may start a thread on a ticket's branch:

- A session's `fleet thread start` that names the branch is held to your approval. It needs the approved project, repository and branch, on a ticket fleet has read since Linear last changed it and that waits in the queue: approved, not skipped, stopped or waiting for folder trust. The start makes the ticket the thread's own, so one approval starts one thread.
- A ticket handed to a specialist is that specialist's own session's to start, on the approval that names it ([The decider](interlocutor.md#the-decider)).
- Your own request through the chief of staff carries your right: its exchange pane, or the one-shot of your own Slack message ([Slack](slack.md)), starts a ticket thread without the approval, as you do. That start adopts no ticket waiting in the queue, and a `--queue` start it recorded needs the approval once that session has ended.
- A `fleet thread start --pr` on an open PR resumes existing work and needs no approval, even when the PR's branch names a ticket. It is still refused while another live thread holds that ticket.

## Ticket states

| State | Meaning |
| --- | --- |
| `waiting` | Waits for a triage. |
| `triaging` | A triage runs. |
| `shadowed` | Triaged in shadow mode. |
| `asking` | Waits for an answer to its question. |
| `trust` | Waits for Claude to trust a folder. |
| `queued` | Waits for a free slot. |
| `starting`, `started` | Its coordinator thread, or a specialist's worker, starts or runs. |
| `stopping` | Its threads are being resolved. |
| `done` | Its PR merged. |
| `stopped`, `skipped`, `failed` | Closed; the note says why. |

`fleet context` lists the open tickets under `tickets`. A failed ticket, or one stuck `starting` for 10 minutes, raises a herdr notification and a Slack notice when Slack is configured. Slack offers `Relaunch`. Questions and PR changes use their own notices.

## What it may do

| Who | May | Never |
| --- | --- | --- |
| The daemon | Read your assigned issues; set a ticket's state to the first started state, up to three attempts, only while the ticket is still unstarted; on your `@fleet fix`, assign an unassigned ticket to you and move it to its team's first unstarted state | Comment, edit or close a ticket |
| The triage | Read the ticket text | Use a tool, an MCP server or a project file |
| The coordinator | Start one worker, hand it over, answer its questions, escalate to you what it cannot answer | Merge |
| The worker | Push its branch without asking, open its PR ready for review, edit its body | Merge, approve, request reviewers, post a review |

Approval previews reuse repository origins until the project catalog changes or dispatch checks the origin again. After changing a remote, reload the catalog to refresh previews. Dispatch always checks the live origin and may request a new approval.

The key stays in the Keychain and in daemon memory until a failed request or restart. When rotating the key, revoke the old key or restart the daemon. curl reads it on stdin, with no `.curlrc` and a bare environment. Threads run as you, so one can still read the key with `security` or `secret-tool`, like any of your processes. The ticket text reaches the coordinator and the worker as data, under the threat model of [ADR 0004](adr/0004-effects-gated-by-proposals-credentials-in-daemon.md).

## Fix from Slack

`@fleet fix ENG-12` in Slack ([commands in a mention](slack.md#commands-in-a-mention)) is your go for that ticket, given before the intake asks.

1. fleet reads the ticket and refuses, writing nothing, on the cases listed in Slack. A Linear error stays in the log; you get `Linear cannot be read now.`
2. It records a grant for the ticket, bound to its project, its team and a hash of its triage text with only the state name left out, so the move to `Todo` keeps it valid and a change of title, description, priority, labels, sub-issues or comments voids it. A new `fix` on the same ticket replaces the grant.
3. It assigns the ticket to you when it has no assignee and moves it to the lowest unstarted state of its team when needed, in one update, then wakes the intake. A ticket assigned to someone else is refused. When the update fails or fleet is paused meanwhile, the grant is dropped.
4. The intake triages the ticket as usual. When it asks for your approval and the grant is still valid, the grant answers `go` for you (`answered_by` `owner`), and the ticket goes on as if you had clicked. A grant also answers a question already open for that ticket, and reopens a closed ticket once even when Linear's `updatedAt` did not move.

A grant is valid for 2 hours, while its project is `live`, fleet is not paused, no mission holds the ticket and the triage text still matches. It ends when the ticket is queued or waits for Claude's trust, when you answer `skip`, which wins over it, and at expiry. A grant that does not apply leaves the usual question for you to answer.

Linear has no conditional update: a change made to the ticket during fleet's round trip can be overwritten by its assignment or state move. A content edit in that window changes the hash, so the grant does not apply. A ticket whose `updatedAt` or a comment is newer than your Slack message is refused (`ENG-12 changed after your message: read it, then send the fix again.`), so the grant binds only what you could have seen.

### A ticket Fleet writes for the fix

A `@fleet fix` that names no ticket starts a draft-only discussion ([Slack](slack.md#commands-in-a-mention), [ADR 0052](adr/0052-a-keyless-slack-fix-has-fleet-create-the-ticket.md)). The agent never writes to Linear: its report ends with a `fleet-ticket-draft:` line, and fleet creates the issue itself. Each sweep moves the fix one step:

1. When the discussion resolves, fleet takes the draft line, checks it (team a live project maps, title and description limits) and reads the team: `Linear has no team ENG.`, `team ENG has no Todo state.`, `Fleet is paused.` refuse; a Linear error waits for the next sweep. The pause, the deadline and the team's mapping are checked again after that read.
2. It stores a random issue id first, checks the pause, the deadline and the team's mapping again once it read the Linear key, then sends `issueCreate` with that id, the team, the title and the description, and no assignee, priority or label. Only Linear's explicit success with that id stores the key, the URL and the team, title and description Linear returned. An explicit rejection answers `Linear refused to create the ticket.`
3. A lost answer leaves the create open: each sweep reads the issue by its stored id. Found: fleet posts the link and asks you to fix it by hand (`Fleet created ENG-12 but lost Linear's answer: …`), with no take, since it has no values to compare. Not found twice, 10 minutes apart: `Linear did not create the ticket; send @fleet fix again.`
4. A created issue is taken, then gets its public link:
   - fleet reads the issue and refuses when its team, title or description differ from what Linear returned at creation, or it has a priority, a comment, a label, a parent, a child or an assignee other than you, plus the usual checks of `@fleet fix`.
   - It then reads the Slack thread again up to now. The pause and the deadline are checked again after that read, the team must still map the same live project, and a Desktop mission or Fleet's own work on the issue still refuses.
   - When the fix is at top level or every message is still yours, it records the grant, which runs from your fix message, and moves the issue as above (direct). A failed move withdraws only that grant, never a newer one.
   - Otherwise it only moves the issue, records no grant, and the intake asks you go or skip (take).

The deadline is 2 hours after your fix message, checked before the create, before the take and right before the grant or the move: past it, `the ticket came over 2 hours after your message`, and a created issue still gets its link. A restart after the take began answers `Not sure Fleet took ENG-12: a restart cut the fix. …` rather than taking twice. A fix whose create is still open keeps its thread's admission and never expires, so Linear down for hours delays the answer instead of letting a second ticket start. Once settled, the row expires like a ticket reply.

## Desktop missions

The current window has no screen to start or approve a mission; this part describes how the daemon treats the ones it holds.

A [desktop mission](desktop.md#missions-and-plans) is identified by its Linear UUID. A managed issue still goes through triage, trust and the ordinary start decision. While awaiting plan approval it stays outside the four live slots. The grant binds the ticket revision, input, destination, next start and clarification to one plan version and fingerprint. The technical work plan may refine the implementation. A change to the expected result, product rule or scope needs an owner decision. Questions on managed work go directly to the owner.

The two managed worker roles can [report checks](cli.md#report-a-check) against the implementation PR. A linked specialist already running can finish before the next poll. Fleet retains its binding when Linear moves directly to Completed. Before showing a queued plan after a restart Fleet reads its destination, including when returning a prior receipt.

The coordinator starts implementation first and may assign one independent verification worker on its own branch. It cannot count verification as implementation. The project queue limit still applies. With only one slot, checks may wait behind a blocked worker. A specialist runs a single implementation. A tick carrying a managed start runs in a one-shot session bound to that tick, even for an agent with an exchange pane. An approved PR branch can be taken up again when its previous holder has finished. The existing project and repository checks still apply. Work that has no stored binding, managed parent or identifiable ticket reference cannot be associated automatically.

A coordinator that ends without any implementation leaves the mission open and its slot taken. The current window has no control to [abandon it](desktop.md#missions-and-plans).

A mission pause holds new starts and dispatches. A command already sent can finish. Pending work resumes on the next sweep after the source and grant are checked again.

A running mission retains its approved scope. A later Linear comment or specialist roster change does not change the running grant. Queued work still uses the current roster. A queued verification waits for capacity and keeps a live coordinator open. Each subsequent start uses a new verification branch. Before the first start, changed inputs require renewed authorization and review. Deferred handovers retain their usual expiry.

Abandonment asks Fleet to stop the threads and retains the history. It cannot undo work already performed or delete an issue in Linear.

## Troubleshooting

- `linear: no API key in the Keychain (fleet-linear)`: the item is missing, or not a `lin_api_` key. On Linux, also when the keyring is locked.
- `linear: poll failed: …`: Linear did not answer; the next poll tries again with nothing changed.
- A ticket stays `trust`: open Claude in the folder its note names.
- A ticket stays `stopping`, note `waits on <thread> starting`: the thread is stuck starting; resolve it by hand.

## Delegated feedback after delivery

The approved plan marker, ticket revision, start number, project and branch must still match. An authorized PR worker may resume a Done ticket on its verified PR head after the original thread is gone. It retains the implementation role for checks and owner questions. This never changes the Linear state or consumes a new start. Changed mappings, pauses and abandoned missions hold dispatch. See [outgoing review follow-up](desktop.md#follow-an-outgoing-review).
