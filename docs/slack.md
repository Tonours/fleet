# Slack

With `[slack]` set, the daemon reaches you in a Slack DM, or in a channel you pick. It posts what needs you, your own PRs included, and takes your answers, approvals and rejections from its buttons. You start, pause, resolve and relaunch threads from there, read `topo`, and send anything else to the chief of staff.

Outside the DM, mention `@fleet` in any channel: the chief reads the conversation and answers in its thread, and a mention can start a PR review, a ticket or an investigation. Your :eyes: on a PR announcement starts its reviews too, reviews with findings follow the PR until a review is clean or you approve it, and a colleague whose feedback a thread fixed is told `Fixed`. The daemon connects out to Slack over Socket Mode, so the Mac needs no public URL. The reasons and limits are in [ADR 0020](adr/0020-the-owner-acts-from-a-slack-dm.md).

## Set it up

1. Create the app at [api.slack.com/apps](https://api.slack.com/apps): **Create New App**, **From a manifest**, in your workspace, with this manifest. A workspace that restricts apps may need an admin to approve it.

   For the optional `review_request_channel` only, add `channels:read` for a public channel or `groups:read` for a private channel to the bot scopes below. Reinstall after changing scopes. DM requests need neither addition.

   ```yaml
   display_information:
     name: fleet
   features:
     shortcuts:
       - name: fleet:review
         type: message
         callback_id: fleet_review
         description: Review the GitHub PR in this message
     bot_user:
       display_name: fleet
       always_online: false
     app_home:
       messages_tab_enabled: true
       messages_tab_read_only_enabled: false
       home_tab_enabled: true
   oauth_config:
     scopes:
       bot:
         - app_mentions:read
         - channels:history
         - chat:write
         - commands
         - groups:history
         - im:history
         - im:write
         - reactions:read
         - reactions:write
         - users:read
         - users:read.email
       user:
         - reactions:write
   settings:
     event_subscriptions:
       bot_events:
         - app_home_opened
         - app_mention
         - message.groups
         - message.im
         - reaction_added
     interactivity:
       is_enabled: true
     org_deploy_enabled: false
     socket_mode_enabled: true
     token_rotation_enabled: false
   ```

2. Install it to the workspace (**Install App**), then copy the **Bot User OAuth Token** (`xoxb-…`).
3. In **Basic Information**, **App-Level Tokens**, generate a token with the `connections:write` scope and copy it (`xapp-…`).
4. Store both tokens in the Keychain of the daemon's Mac. `-w` comes last with no value, so `security` prompts for the token and it never lands in your shell history:

   ```sh
   security add-generic-password -s fleet-slack-bot -a fleet -T /usr/bin/security -w
   security add-generic-password -s fleet-slack-app -a fleet -T /usr/bin/security -w
   ```

5. Copy your member ID in Slack (your profile, **⋯**, **Copy member ID**, `U…`), then turn it on in `fleet.toml` and `fleet restart`:

   ```toml
   [slack]
   owner = "U0123ABCD"
   ```

   To use a private channel instead of the DM, invite the bot there (`/invite @fleet` in the channel), copy the channel ID (channel name, **About**, at the bottom, `C…`) and add it:

   ```toml
   [slack]
   owner = "U0123ABCD"
   channel = "C0123WXYZ"
   ```

   The questions of a discussion you start with a `@fleet` ticket or investigation command still reach your DM.

   An app already installed needs its manifest updated and **Reinstall to Workspace** for each of these: `groups:history` with `message.groups`, `reactions:write` with the `app_home_opened` event and the Home tab, `app_mentions:read` and `channels:history` with the `app_mention` event, `users:read` with `users:read.email` for the [fixed notice](#review-fixed-notice) DM, and `reactions:read` with the `reaction_added` event and the `reactions:write` user scope for the [eyes trigger](#review-from-your-eyes-reaction). A workspace that restricts apps may need an admin to approve the new scopes. Without `reactions:write`, fleet logs `slack: reactions need the reactions:write scope; reinstall the app` once and stops reacting until the next restart; everything else works.

6. `fleet status` shows `slack: connected`. Send `topo` to check in the app's **Messages** tab, or `@fleet topo` in the channel.

### Review a PR shared in a human DM

The `fleet:review` message shortcut reviews the PR in a message of a human DM, where Fleet is not a participant. Open the message menu on a message with exactly one GitHub PR (repeated links to the same PR count once) and select `fleet:review`. Fleet reads that message for the URL, never the DM's history.

An existing app needs the message shortcut above and the `commands` bot scope, then **Reinstall to Workspace** if that scope was not granted yet. A workspace admin may need to approve it. Updating the Fleet binary alone does not add the menu action. Typing `fleet:review` in a human DM cannot reach a bot absent from it; use the action. In Fleet's DM or in a mention it receives, the text command uses the same review route.

The first acknowledgement is visible only to you, and Fleet keeps a durable anchor in your DM with the bot. On completion it posts one short public verdict in the selected conversation: status, reviewed commit and PR or review link. Choosing the action authorizes that result for the conversation's participants, a Slack Connect conversation included. The shared-channel mention restrictions still apply. Operational diagnostics and model report text are never published there.

Slack's return URL lasts 30 minutes, and Fleet keeps it only in memory. When it expires, the daemon restarts or Slack refuses the return, the result arrives in your Fleet DM. An action on a threaded reply may return to the parent conversation. An action inside your Fleet DM uses ordinary delivery without an extra return. When Slack refuses the anchor in your DM, the review still runs and the acknowledgement says so. Its result is then in Fleet, on the PR when the review has findings, and in the selected conversation as long as the return URL lasts. A review that never reaches a verdict shows only in Fleet then. A review already running is linked, not relaunched, and the linked request keeps its original result delivery.

On messages the bot can access, Fleet adds 👀 while the review is pending, then replaces it with the verdict reaction (👌 or 🏓, or an error status). Each selected message can follow the same review, a distinct message in your Fleet DM included, and Fleet keeps up to 64 source messages per review across restarts. Selecting the same message for a new review transfers its status and clears Fleet's previous verdict reactions; older runs keep their original result delivery. A message joining an active delivery may wait up to a minute for its status. A verdict already available is posted directly, without late eyes. Slack may refuse reactions where the bot lacks access, a DM between humans in particular; the result in your Fleet DM is still delivered.

One route serves every entry: this shortcut, the text command and mention, and
`fleet review <pr-url>` ([CLI](cli.md#fleet-review-pr-url)), which the chief also
runs. A PR with a review still running is linked, whichever entry asked first, even when
the author pushed since: a run that finds the PR moved posts nothing and restarts on the
current commit; one that already posted keeps its verdict, which names its commit. When you asked again after the push,
that push is [reviewed after 5 quiet minutes](#review-follow-up) whatever the verdict, and the new verdict goes to the Slack thread of the review that ran, or to yours when it had none. Once it ended, asking again starts a new review of the same commit. A request made with `fleet review` has no Slack channel: Fleet posts nothing for it, but a Slack message that joins it gets the status reactions and a shortcut return. When that review ended without a verdict, a Slack message that asks for it again gets its answer in its own thread.

Slack's [shortcut guide](https://docs.slack.dev/interactivity/implementing-shortcuts/) and [interaction responses](https://docs.slack.dev/interactivity/handling-user-interaction/) describe the mechanism.

> [!WARNING]
> Anyone who holds your Slack account, or its tokens, acts as you for what Slack can do: answer, approve and reject. Run `[slack]` on one Mac only: a second daemon with the same app would split the events between them. In a channel, every member reads what the bot posts, args included, though only you can act.

## PR announcement channel

Fleet reads an announcement channel to know which of your PRs are already announced. Invite the bot to the announcement channel and set its ID separately from the notification channel:

```toml
[slack]
owner = "U01ABC"
tech_pr_channel = "C01TECHPR"
```

Fleet reads recent human messages in that channel, including colleagues' announcements and Slack-formatted GitHub links. The links it finds feed the board's *To announce* group ([Pull requests](board.md#pull-requests)) and the [PR recap](#pr-recap). Fleet posts there only for you, in an announcement's thread: the [fixed notice](#review-fixed-notice), and for a review you ask for (`fleet:review`, a mention, `fleet review` or [your :eyes:](#review-from-your-eyes-reaction)) its 👀 then verdict reactions and its verdict reply. `Started` and `Not started` go to your DM. This setting alone never authorizes a top-level message or a GitHub approval.

Discovery starts with the last 30 days (with a one-hour safety margin before source retention), saves its page cursor across restarts, then reads only new messages every two minutes. Backfill processes one page per minute and yields on Slack rate limits. Mappings for older announcements remain while a linked PR is still open. Editing an older announcement is not tracked. Missing `channels:history` (public channels), `groups:history` (private channels), or channel membership leaves discovery pending and logs the cause.

## First review request

For a private message, list the colleague in `[slack.users]` by GitHub login. For a channel, explicitly enable an owner-confirmed top-level post and invite the bot.

```toml
[slack]
owner = "U01ABC"
review_request_channel = "C01TEAM"

[slack.users]
lea = "U01LEA"
```

The [desktop confirmation](desktop.md#first-review-request) shows the workspace, destination and message. The owner and ambiguous mappings are excluded. Channel inspection needs `channels:read` for public channels or `groups:read` for private channels. Add that scope and reinstall the Slack app if necessary. Keep `users:read` and `im:write` for colleagues, `chat:write` for posting and the history scope for the chosen conversation. Missing identity, membership or a changed audience stops the send. Fleet never falls back to another channel.

The bot posts once with an opaque marker. An unknown result has no automatic retry. History checks read at most three pages around dispatch, or the specified timestamp. A missing marker, a different sender or unavailable history leaves the result uncertain. Where the configured channel also matches `tech_pr_channel`, a delivered channel request counts as announced, including after withdrawal. DMs do not count. The scanner still uses human announcements for fixed-notice replies.

## Follow-up on your own PR

Set `review_followup = true` in the existing `[slack]` section and restart before the first confirmation. The preview names the scope. A confirmed first request on an approved managed branch can authorize technical corrections, renewed checks, GitHub replies and one reminder per completed round of new feedback. The original workspace, sender, channel, thread timestamp and audience must still match. Fleet never opens a new DM for a reminder. For DM follow-up, grant the bot `im:read` and reinstall the Slack app so [conversations.info](https://docs.slack.dev/reference/methods/conversations.info/) can verify the original recipient. A missing scope holds the round. A changed audience holds the round. The daemon only reads GitHub feedback and delivery receipts, never a product decision from Slack. Slack may deny a bot access to thread history. In that case a lost acknowledgement stays uncertain. The separate [Desktop controls](desktop.md#follow-an-outgoing-review) show that limit and allow withdrawal.

## Review from your eyes reaction

![Animated diagram: a message links two PRs and you react with eyes; fleet adds its own eyes before removing yours, so the message never shows no eyes; one review passes, one has feedback, and the message shows the ping-pong reaction.](../assets/docs/eyes-review.gif)

Adding :eyes: yourself to a message with GitHub PR links starts its reviews, exactly as an `@fleet review` mention on that message would (one review per PR, at most five, same refusals). It works in `tech_pr_channel` and in the channels of `review_reaction_channels`, e.g. a test channel the bot has joined:

```toml
[slack]
tech_pr_channel = "C01TECHPR"
review_reaction_channels = ["C02TEST"]
```

- **Owner only**: another person's :eyes:, or any other emoji, is ignored.
- **Live events only**: Fleet reacts to the `reaction_added` event of the socket connection (bot scope `reactions:read`). It never reads reactions from history, and the announcement channel scan never starts anything from a reaction. An event older than 10 minutes (a replay after an outage) or older than the moment the trigger was first enabled is ignored, and one reaction event triggers once even when Slack redelivers it.
- **Your :eyes: is swapped for Fleet's**: Fleet puts its own :eyes: first, then removes yours with an optional user token, so the message never shows no reviewer while the review starts. When the review is refused, Fleet takes its :eyes: back and marks the message :x:. Without that token it still starts the review, leaves your :eyes: and logs `slack: no valid user token in the Keychain (fleet-slack-user)` once.

To remove your :eyes:, install the `reactions:write` user scope (in the manifest above), **Reinstall to Workspace**, copy the **User OAuth Token** (`xoxp-…`) and store it in the Keychain next to the others (`slack.user_keychain` renames the service). Fleet never logs it:

```sh
security add-generic-password -s fleet-slack-user -a fleet -T /usr/bin/security -w
```

## PR recap

The recap lists the PRs you have not announced yet. At each `recap_at` slot, Fleet posts one message in `slack.channel` (or your DM) listing your PRs that are ready to announce:

```toml
[slack]
channel = "C01FLEET"
tech_pr_channel = "C01TECHPR"
recap_at = ["09:00", "14:00", "17:00"]
```

Only the repositories of your watched projects are searched, as for the other PR notices. A PR is listed when, and only when, it is yours, open, not a draft, has a `SUCCESS` check rollup, is `MERGEABLE`, and no stored message of the announcement channel links it. A PR whose mergeability GitHub has not computed (`UNKNOWN`) is waited for up to 10 minutes, then left out with a line saying so. Each entry is a link with its title in plain text. Fleet only knows the channel from 30 days before its first scan, so a PR opened more than 30 days ago carries a note that its announcement may predate that history.

- **Slots**: Monday to Friday in the fleet `timezone`, at most one recap per slot. A slot computes from its time (included) until 30 minutes before its delivery limit (excluded). The limit is the next slot of the day, or 3 hours after the last one. A Mac that wakes inside the window computes then, and one that wakes later waits for the next slot. Nothing is computed on Saturday or Sunday.
- **Freshness**: a recap is built only from a finished read of the announcement channel that reaches the slot time or later and started less than 5 minutes before, and from a PR search less than 2 minutes old. A PR announced more than 5 minutes before the computation is never listed, a sleeping Mac included; otherwise the pass waits for the next scan. The guarantee stops at the computation: a recap delivered later (after an outage or quiet hours) keeps its list, and its title carries the slot time.
- **Morning point**: the first recap delivered on a working day starts with what moved since the last slot of the previous working day: your PRs merged or closed (by GitHub's dates), then the open ones approved, with feedback to handle (changes requested, an unresolved review thread or an inline comment) or with red CI. It is read from GitHub at that pass alone; a general comment without a review is not counted. It is posted even when no PR is ready, and not at all when both parts are empty. A later recap the same day has none, unless the earlier one expired without being sent.
- **Limits**: a message lists at most 20 ready PRs and 10 morning-point lines, then says how many it left out, in one rich-text block. A line says when the merged and closed search failed, or when more PRs are open than Fleet read.
- **Expiry**: a recap not posted before its delivery limit is never posted, whatever the configuration becomes. A request that left without an answer is reconciled as for any other message. A recap never goes to the announcement channel.
- **Mute and digest**: a recap is a `report` event, held by `quiet` like any other, and posted after the window only if its limit has not passed. `report` in `mute` or `digest` would capture it as a stale line, so `recap_at` is refused with them.

No model is started and nothing is written on GitHub or in the announcement channel. Without `recap_at`, nothing changes.

## What you get

The daemon checks every minute, like the herdr notifications, and posts each item once.

| Item | Shows | Buttons |
| --- | --- | --- |
| A question escalated to you, or open for 15 min without an answer (a plan question still open after 2 h sends one reminder) | The question (cut at 4000 characters), the escalation and a free-text recommendation (each cut at 1000) and the numbered options. Slack refuses a message with too much text, so a cut adds a `Cut here` line that points to `fleet context --question <id>` for the whole question | One per option, the recommended one highlighted. Or reply in the message's thread to answer in your own words. The first answer wins. Free-text recommendations appear under `Recommended:`; reply with that text to accept them (a cut recommendation is only a preview: read it whole in `fleet context --question <id>` first), or answer from the CLI with `fleet answer-question <id> --key <key>` or `--text <text>`. |
| A proposal the decider left to you | Tool, summary and the full `args` as code | `Approve` (highlighted), `Reject` (red). A proposal too large to show in full gets only `Reject`: decide it in `fleet control`, or read it with `fleet context --proposal <id>` and decide with `fleet approve <id>` or `fleet reject <id> --reason <reason>`. |
| An effect whose outcome is unknown | Tool and summary | None: settle it in `fleet control`, or read it with `fleet context --proposal <id>` and settle it with `fleet settle <id> done` or `failed`. |
| `PR #<n> ready for review` | The PR link and title | `Mark ready for review` on a draft, which runs `gh pr ready`. None otherwise. |
| `Review feedback on PR #<n>` | Each new review, inline comment or PR comment: who, what, the text cut to 300 characters and a link, 20 at most | `Handle feedback`, or `Thread <slug> handles it.` |
| `CI failed on PR #<n>` | The failed checks and the head | `Fix CI`, or `Thread <slug> handles it.` |
| `Merge conflict on PR #<n>` | The PR link and title: GitHub reports it conflicting with its base branch | `Fix conflicts`, or `Thread <slug> handles it.` |
| `PR #<n> approved by <reviewer>` | The PR link and title, and the commit the reviewer approved | None. |
| `PR #<n> merged` or `closed` | The PR link and title | None. |
| `Pane blocked` | The pane and its thread: herdr reports it `blocked` for 5 min | `Resolve`. Answer it in its pane. A pane with no thread gets none. |
| `Thread idle` | The pane and its thread: herdr reports it idle for 30 min while its thread (not a discussion) is `working`, such as a thread that never pushed to a PR or a rotation that waits on a background shell | `Relaunch` (a [handover](threads.md#hand-a-worker-over)) and `Resolve`. A pane with no thread gets none. |
| `Thread failed` | The slug, the project and the error | `Relaunch`, `Resolve` |
| `Thread over budget` | The slug and the project: its panes ran for over 4 h since it started or since its last `Extend` ([Threads](threads.md#time-budget)) | `Extend`, `Resolve` |
| `Thread over its daily token threshold` | The slug and the project, the fresh tokens it spent since local midnight and the threshold ([Threads](threads.md#token-alert)) | `Dismiss`, which closes the event and leaves the thread working |
| `Report · <agent> · <trigger>` | The text of a tick of an agent with `slack: true` ([Agents](agents.md#ticks)) | None. |
| `Report · routines · <routine> failed`, `late` or `recovered` | What happened to a scheduled routine ([Routine alerts](#routine-alerts)) | None. |
| `Thread <slug>`, with `[slack] progress = true` | The thread's state, branch, PR and its wait, and the number of open questions | `Activity`, `Resolve`, and `Relaunch` when it failed. |
| `Ticket failed` or `Ticket stuck starting` | The Linear ticket and its note: failed, or `starting` for 10 min | `Relaunch` |

### Review watcher routing and progress

With `[sources] review-watch`, `fleet review <url>` and the Slack shortcut on another author's PR request you as reviewer on GitHub so the review watcher takes it at its next tick (see [review-watch](agents.md#review-watch)). The PR's org must be listed in the watcher's `owners` file, and the watcher must be `ok`; otherwise the reply says why and nothing is requested. The route stores no review row, so no verdict is posted back in the Slack thread; follow the run in `fleet topo` or on the PR. The shortcut's first reply is `Demande reçue. Le suivi est dans ton DM Fleet.`, and the DM carries the route's own reply. `fleet review` refuses your own PR with `pr-review-watch was retired: no dry-run review on your own PR` ([ADR 0038](adr/0038-retire-pr-review-watch.md)).

The *Reviews* group of the board and of `topo` shows active, queued and attention states from `review-watch`, plus Slack worker review requests waiting for a result. Neither a completed run nor a local verdict is a published GitHub approval. See [the board](board.md#what-the-snapshot-carries) for coverage limits.

### Your PRs

With `[binaries] gh`, the daemon reads your open PRs every 2 minutes, in the GitHub repos of your projects' `repos` (in pages of 30, up to 4 pages / 120 PRs, stopping before the next page when fewer than 1000 GraphQL points remain). With `[github] orgs`, only the PRs of those orgs get notices, automation rules and the recap; the repos of other orgs are not searched, and a PR already known outside them closes its open messages as `No longer watched` ([Configuration](configuration.md#fleettoml)). The first pass on a repo only records what it sees, so nothing old is posted. When a pass does not read every open PR (more than 120, low GraphQL budget, or a shifted page count), the PRs it already knows still notify, but one it has not seen yet is recorded the same way until a pass reads them all, and merged or closed PRs wait for a complete pass.

- Your PR is ready when its checks are green and no review thread opened by someone else is unresolved. No posted validator review is needed or read. For a PR of another author, its checks are green, the latest validator review says it conforms (`Passed /validator run`, or `**Spec (…)**: conforms`) and no review thread opened by someone else is unresolved. Only a verdict from a bot, or from a member or collaborator of the repo, counts: anyone else's is plain feedback. A PR from a fork never is. It is posted when it becomes ready: a new green commit on a ready PR posts nothing, a red one going green posts again.
- Feedback is anything new from someone else than you: a review with a body, an inline comment outside a resolved thread, a comment by a person. A conforming validator review is not feedback. One message per PR per pass gathers it.
- A live thread on the PR's branch (starting, working, blocked or sleeping) is woken. Its message says `Thread <slug> handles it.`, and closes with `Thread pushed <sha>` once it pushes, or `Thread <state>` once it stops.
- `Fix conflicts` starts a thread `<repo>-<n>-conflict` the same way, after reading the PR again: it is refused when the PR no longer conflicts, changed head, or comes from a fork, and while another thread holds the branch (the message names it; click again once it is free, only a rule retries on its own). It merges the base branch GitHub reports at that read. See [Automations](automations.md#conflicts).
- `Handle feedback` and `Fix CI` start a thread `<repo>-<n>-review` or `<repo>-<n>-ci` on the PR's branch (`server-1234-ci`, cut to 30 characters), in the project of the branch's last thread, else the first project that lists the repo. Its task is the feedback, or the failed checks. The worktree tracks `origin/<branch>`, and the start is refused when the branch is checked out elsewhere, unless by a resolved thread whose worktree can be removed like any other, or when it holds local commits that are not on origin. The refusal names a live thread that holds the branch.
- `Mark ready for review` reads the PR again first, and refuses when it is no longer open, its row is no longer ready, or it has no check, or one that is not green, neutral or skipped. A second start on a PR while one is starting is refused.
- CI-fix wakes of a thread are capped by the [PR wake breaker](threads.md#breakers): after 5 handoffs on the same failed checks it asks whether to continue, and that question reaches Slack like any other once escalated (or left open for 15 minutes).
- A human approval counts until GitHub clears it, a later push included ([ADR 0037](adr/0037-an-approval-survives-a-push.md)); it posts `PR #<n> approved by <reviewer>`.
- When the PR is merged or closed, its open messages close in place, and `PR #<n> merged` (or `closed`) is posted, only for a PR that had a message before.

`Relaunch` on a failed thread [hands it over](threads.md#hand-a-worker-over) to a fresh session, told to read the failure in its handoff note, fix its cause and go on. On a ticket, a failed one goes back to the queue (or to triage when it has none), and one stuck starting adopts its recorded thread. A done relaunch closes the message with `Relaunched`, and a thread that is no longer failed is refused.

`Resolve` first asks `Confirm: resolve thread <slug>` and only `Confirm` resolves, as you, like `fleet thread resolve`. `Cancel` goes back. `Relaunch` on a failed thread is the one above; on an idle one it is a handover as you, with its refusals replied in the message's thread. `Extend` sets the budget start to now. The event closes with `Relaunched`, `Resolved` or `Extended`.

A button you tapped shows `Working on it…` until the item changes. When the action fails, the message's thread says `Not done: <reason>` and the button comes back.

Once the item is decided anywhere, from the CLI, by the decider or from Slack, its message changes to the outcome (`Answered: … · by owner`, `Approved · by interlocutor`, `Approved · by slack · outcome unknown`, `Rejected (style) · by slack`, `Withdrawn`, `Expired`) and loses its buttons.

What each button does:

- An option answers the question as you.
- `Approve` on a `fleet.remember` proposal approves it at once. On any other tool, including `fleet.config` and `fleet.project`, the message first asks `Confirm: <tool> · <summary>`, and only `Confirm` approves. `Cancel` goes back. A `fleet.config` or `fleet.project` approval writes the file and the daemon reloads a compatible change in place (the parsed configuration may be unchanged) or restarts for any other, and posts nothing in either case; when the change cannot take effect, the message's thread says `Not restarted: <reason>`.
- `Reject` shows the four reasons (`wrong`, `unneeded`, `style`, `other`); one rejects with it.
- A button of a message that changed since does nothing, and the message is redrawn as it stands.
- `Answer in my words`, under a question, opens a form with a 3000-character field. It answers only when you submit it, the question is still open and it has not been asked again meanwhile; otherwise the message's thread says `This question is no longer open.`

### Review fixed notice

![Animated diagram: a colleague reviews your PR; fleet wakes its sleeping thread, which fixes, pushes and resolves each review thread; fleet checks that every thread is resolved and replies Fixed in the #your-channel announcement's thread; you wrote nothing.](../assets/docs/fixed-notice.gif)

When a fleet thread pushes after a colleague's feedback on your PR (the message closes `Thread pushed <sha>`), each human reviewer of that round is told once, as soon as all their review threads are resolved, or at once when they left only a top-level review. Bots are never told. In your announcement channel (`tech_pr_channel`), the PR's newest announcement gets the reply `Fixed :white_check_mark:` in its thread, once per PR and round whatever the number of reviewers; when that message announces several PRs, each fixed PR gets its own reply, its link first: `<PR url|github.com/<owner>/<repo>/pull/<N>> Fixed :white_check_mark:`; otherwise, or when Slack refuses that thread (archived, gone, bot not a member), the reviewer gets the DM `<PR|repo#N> Fixed :white_check_mark:`. Quiet hours hold it.

The text is yours to set, in your team's language:

```toml
[slack]
fixed_notice_text = "C'est fixé :ok_hand:"
```

- Threads of that reviewer still unresolved 15 minutes after the push wake the fix thread once, with their links; it is never woken again for that round. After 3 days they drop the notice.
- The DM goes to the Slack ID in `[slack.users]` (`github-login = "U…"`); without one, fleet reads the reviewer's verified email in the PR owner's organization on GitHub, then `users.lookupByEmail` (scopes `users:read` and `users:read.email`), and caches the answer; a reviewer found without one is looked up again after 24 hours. A missing scope, no match, or an email GitHub fails to return three times, 30 minutes apart, skips the DM; the channel reply never needs them.
- One line per notice: `slack: fixed notice for <repo>#<n> to <login>: replied in tech-pr`, `dm` or `skipped (<reason>)`.
- `[slack] fixed_notice = false`, or no `[slack]`, turns it off: no round is recorded and no thread is woken.

### Progress

With `[slack] progress = true`, a top-level thread (not a discussion) started in the last 24 hours gets one `Thread <slug>` message. It is edited in place only when what it shows changes, whatever its age once posted, and is closed with `Resolved` when the thread resolves or is gone. A failed thread keeps its message, with `Relaunch` and `Resolve`, and goes on being followed after a relaunch.

`Activity` replies in the message's thread with the last 15 lines of `daemon.log` that name the thread's id, secrets redacted. The lines are the last 15 kept in memory (2000 at most) since the daemon started, so a restart empties them; with none, it says `No activity logged for <slug> since the daemon started.`

### Agent reports

An agent file with `slack: true` ([Configuration](configuration.md#agents)) posts the text of each of its ticks that ends `ok`, as `Report · <agent> · <trigger>`, cut to 3000 characters. It is closed from the start, has no button, can be digested, and never raises a herdr notification.

### Routine alerts

With `[sources] routines` ([Operations](operations.md#the-routines-view)), fleet sends a message about a routine in three cases. It posts as `Report · routines · <routine> <kind>`, with no button.

- `failed`: the latest run of the routine failed or was interrupted. The text gives the routine and its launchd label, how it ended (`failed with exit code <n>`, `was killed by <signal>` or `was interrupted`), when the run started, and the run's summary (200 characters, redacted).
- `late`: two scheduled runs were missed. The text gives the two slots and the last run. fleet must have seen the state for ten minutes without a gap of more than five minutes between its checks, so a Mac that slept through both slots and ran the routine on waking sends nothing. The ten minutes start again whenever the routine is not seen late in a check: its row is unsettled (the record kept changing), its record cannot be read, the routine is missing from the folder, or it ran in time.
- `recovered`: a run succeeded after a `failed` or `late` message. The text gives the run's start time.

One incident is open per routine at a time. Nothing else is sent while it is: a second failure, a missed slot after a failure, or a failure after `late` stays silent until a run succeeds. A failure repaired by the next run before fleet looked sends nothing, since fleet reads the latest run only. The state is the latest stored report of the routine, so a restart does not send it again.

Fleet reads `ProgramArguments` from the top-level dictionary of the launchd plist, in XML or binary form. A missing wrapper prefix or a plist Fleet cannot read or parse counts as `unwrapped`.

When you go back to the earlier copy of fleet ([Operations](operations.md#going-back-to-the-earlier-copy)), put the saved `fleet.toml` back without `[sources] routines`: the earlier copy does not know the key. It prunes routine reports its own way and may put an unsent one in a digest. After you return, a routine whose incident had been open for more than 30 days is announced again, a recovery that waited more than 30 days is lost, and a report that went into a digest is sent again as its own message: one repeated message per routine at worst.

- **Order.** A message waits until the earlier message of the same routine has been posted. Routines go in the order their reports were recorded, whatever the clock says. If Slack refuses one, the next of that routine is not tried.
- **Retention.** A message Slack could not take is sent when Slack is back, whatever its age: the 24-hour limit of other reports does not apply. A routine report is deleted 30 days after it closed, with its Slack post, except the latest report of each routine, which is kept. A message Slack took is never sent again, even after a pruning.
- **Never in a digest.** A routine alert is always its own message. For that reason `[sources] routines` is refused at load while `report` is in `[slack] mute` or `digest`: change one of the two first.
- **Quiet hours apply.** An alert recorded in the quiet window waits for its end, then is posted.
- A routine report raises no desktop notification.

### Grouped notifications

Notifications share a subject identity across Herdr and Slack: the known root thread, otherwise the exact repository and PR number, otherwise the event subject. Herdr batches pending items of the same subject in one sweep, with the number of events and a bounded preview. Request sounds take precedence over completion sounds. A batch is acknowledged atomically after display; a crash between display and acknowledgement can repeat it.

Slack event cards for the same subject and channel share a thread for 24 hours from the root sending attempt. Every event keeps its own card, metadata and action guards. Replies with action buttons are also broadcast into channels; informational replies stay in the thread. DMs never request a broadcast. Questions, proposals, unknown effects, progress, digests and review results keep their existing roots and routing. Free text under an event thread still follows its existing chief/subscriber routing, so subscribers can receive replies concerning the whole subject. Quiet, mute and digest settings remain Slack-specific.

An event's route and sending claim are stored together before the API call. Ambiguous reply delivery is reconciled in that exact thread after restart, even after the grouping window expires. An uncertain root attempt holds new events for at most 15 minutes; uncertain replies do not hold later events under a confirmed root. An unresolved original item is never blindly reposted. An explicit `thread_not_found` or `message_not_found` response retires the recorded root; the next attempt can create a new root while preserving the original cards in storage. Legacy posts remain independent until a new recorded event root is created. No new Slack permissions are granted by this policy.

### Quiet, mute and digest

```toml
[slack]
quiet = "22:00-08:00"
mute = []
digest = ["approved", "pr-ready", "feedback", "red", "ended", "idle", "thread", "ticket", "budget", "spend", "report"]
digest_at = ["09:00", "17:00"]
```

- `quiet` is `HH:MM-HH:MM` in the fleet `timezone`, it may wrap midnight, and its two times differ. During the window new event and progress messages wait, except `blocked`. Escalated questions, proposals left to the owner, unknown effects, `review-failed` and `autofix-stopped` questions post immediately. Verdicts of reviews requested from Slack stay in their request thread and do not wait for quiet hours or a digest. When the window ends, an item still open is posted; one that settled meanwhile is never posted.
- `mute` never posts the classes it lists. `digest` captures each item of its classes once as a line, when the sweep first sees it (during quiet hours too, and once closed for `ended` and `report`), and posts the lines captured before the latest elapsed `digest_at` slot (`09:00` by default) as one message, once, when none was posted since that time: a Mac that slept through `digest_at` catches up at its first sweep after waking, with all pending lines captured before the latest elapsed slot. Use `digest_at = ["09:00", "17:00"]` for two daily slots in the fleet `timezone`; a single string such as `digest_at = "09:00"` still works, as does a one-element array. Empty arrays, more than two times, duplicate times and invalid `HH:MM` values are refused. The order of the two times does not matter. Each slot posts at most once, only when it has pending lines. A line captured at or after the last slot waits for the next one, including the evening slot on the same day. A report line carries a redacted excerpt of the report's first 150 characters. At most 40 lines are shown, then `<n> more`. Lines are kept over a restart, and a posted line's marker is kept for as long as its event is open, so an item is never captured twice. A class in both lists is muted: `mute` wins over `digest`, `digest` over `quiet`. [Routine alerts](#routine-alerts) are `report` items that neither can hold back: `[sources] routines` is refused while `report` is in either list.
- The digest classes are `approved`, `pr-ready`, `feedback`, `red`, `conflict`, `ended`, `idle`, `thread`, `ticket`, `budget`, `spend` and `report`. `question`, `proposal`, `unknown`, `blocked`, `review-failed` and `autofix-stopped` are refused in `mute` and `digest`: they need you (`review-failed` and `autofix-stopped` name escalated questions of the earlier own-PR watcher). Existing escalated questions keep their immediate delivery.
- `progress` in `quiet` holds new progress messages. In `mute`, none is posted. `progress` cannot be digested: `[slack] digest` refuses it with `"progress" cannot be digested: mute it instead`.
- An event is checked again when it is sent: a muted class, or a class held by quiet hours at that moment, is dropped and the next sweep decides again.

## Talk to fleet

- In any other channel, see [Mention fleet anywhere](#mention-fleet-anywhere).
- In the channel, fleet only reads a message that mentions `@fleet`, thread replies included; the mention is dropped from the text. In the DM, a leading `@fleet` is dropped, and a message that starts with a mention of someone else runs nothing.
- `topo`, or `topo <topic>`, replies in the thread with the content of `fleet topo` laid out for Slack: one block per stage with an emoji per item, the PR of an item as a link, facts and ages in italics (a question's or a failure's fact stays upright), at most 15 items a stage, panes, agents and reviews (the watcher's PRs and the active review requests, each with its stage and head's short SHA, never a request's own text), and the last 5 decisions made for you. After *Needs you* comes the [Pull requests](board.md#pull-requests) section, one block per group, each PR as a link, its title cut at 80 characters and its fact at 40 (the thread and age after it at 70), 10 per group. A block holds 3000 characters at most and a reply 50 blocks. Case and `stp`, `svp`, `please` or `pls` do not matter. French politeness at either end of the topic is ignored too, including `s’il te plaît`, `s’il vous plaît` and `si il te plait`: `topo si il te plait` shows the full board, and `topo ENG-1810 s’il te plaît` keeps the `ENG-1810` filter. Topic spelling and accents stay intact.
- Any top-level message whose first word is `start` is a command, never chief text. A flag typed with a typographic dash (`—plan`, `–plan`) is refused as a usage error, not read as task text.
- `start <project> [--repo r] [--slug s] [--pr n|url] [--plan | --no-plan] <task>` starts a thread through the same call as `fleet thread start`, as you, and replies `Started <project>/<slug> (<id>)` or `Not started: <reason>`. `--pr` takes the PR's number or its GitHub link, which picks the repo by its origin. Without `--slug`, the slug is derived from the task (`[a-z0-9-]`, 30 characters). `--plan` adds the [plan gate](threads.md#the-plan-gate). Flags go before the task: a `--repo`, `--slug`, `--pr`, `--plan` or `--no-plan` inside the task is refused. A malformed command replies `Not started: usage: start <project> [--repo r] [--slug s] [--pr n|url] [--plan | --no-plan] <task>`, or the flag at fault.
- `pause` and `resume`, alone in the message, run the same handlers as `fleet pause` and `fleet resume` and reply `fleet is paused.` or `fleet resumed.` (`resume` restarts ticks and effects).
- A command is never replayed after a restart: one queued or running when the daemon stopped replies `This command was cut by a restart. Send it again.` The `Review` button offer is the exception: it is posted again.
- fleet reacts to a message it accepts with :eyes:, then with :white_check_mark: once every part of its reply was delivered and the run succeeded, or :x: when a part was lost or the run failed. A failure is a stale or invalid answer, a reply that is not a chief thread, a failed `topo`, `Not started: …`, `Not done: …` or `The chief could not answer: …`. A reaction already there counts as done. The `Review` button offer adds no reaction, and clicking it removes the chief's :white_check_mark: from the message, which then carries the review's verdict; a later click on the same message starts nothing.
- Outside the DM, only a result is posted for everyone: the chief's answer, `topo`, the `Activity` lines, a review verdict and a ticket's link. Every other reply to you (`Started …`, `Not started: …`, `Not done: …`, `fleet is paused.`, `fleet resumed.`, a run cut by a restart, `The chief finished without a reply.`, `The chief could not answer: …`, a refused answer, the shared-channel refusal) goes to your DM with fleet instead, as a plain message that starts with `Your request in #channel`, linked to your message. It stays on every device and nobody else sees it. When the DM cannot be opened, fleet falls back to an ephemeral message in the same thread (`chat.postEphemeral`), which Slack shows only to an active user and drops after a reload. The reactions stay visible to everyone. In the DM, every reply is a plain message in its thread.
- Any other message goes to the chief of staff. The daemon runs it once, the way the decider does, with the thread so far and your message, and posts its reply in the thread, rendered as Markdown with mentions disarmed. Reply in that thread to go on. The chief acts as the interlocutor, so what it decides is recorded as `interlocutor`. It never types into the exchange pane.
- A message that starts with `@<agent>`, where the name is any configured agent but the chief (case ignored, `@backend:` works), goes to that agent instead. The agent runs once, as itself and in its own folder, with the thread so far and your message without the mention. Its reply is posted in the thread, after its name in bold. A reply without a mention in that thread goes to the same agent; `@chief-of-staff` or another name in a reply switches. A name that matches no configured agent leaves the message to the chief. A name that matches a configured agent that cannot run (its folder cannot be prepared) is never given to the chief: you get `<agent> is unavailable: <reason>` privately (in the DM, or in the `Your request in #channel` message outside it) and nothing runs. The same holds for a mention and for a reply in a thread that names the agent. The viewed channel is never added to an agent's run, but a message sent while viewing one, or in a thread that read one, still runs with the specialist's identity and rights, since you wrote the message, with only what that specialist holds. The failure replies become `<agent> finished without a reply.` and `<agent> could not answer: …`. Like the chief's, this run never types into the agent's exchange pane.
- Use `start <project> <task>` to start work from the DM or configured channel. A new message there that asks for a review with the same words as a [mention](#mention-fleet-anywhere) (`peux tu lancer la review de cette PR stp <link>`) and holds a PR link starts that review instead of going to the chief; a DM that holds nothing but one PR link gets a `Review` button in its thread and is not sent to the chief, and the button starts the same review through the same route, only from you; pressing it again once that review ended starts a new one. A DM with one PR link and other text still goes to the chief, whose answer is followed by the same button; `topo` keeps its meaning. In the configured channel, a message that asks for a [fix, a ticket or an investigation](#commands-in-a-mention) with a mention's words starts it, at top level or in a thread: after `start`, `pause`, `resume`, `topo` and the review at top level, after an answer to a fleet question in a thread, in any thread of that channel, even one fleet does not know; in a thread, a review asked the same way starts too, with or without a link. A review asked without a PR link at top level still goes to the chief, even when the message also asks for a ticket. The DM does not take them. The chief's one-shot can make decisions and hand a thread over. When it answers your own message, it may also call `fleet thread start`, `fleet ask thread` and `fleet thread steer`, wherever you wrote: your DM, the configured channel or a reply under a fleet post, as long as the thread holds a message you sent the chief (a request from you carries your rights, and fleet admits only your own messages), so its start on a Linear ticket needs no intake approval ([Linear](linear.md)). The steer is relayed as the chief's ask, waits for an idle pane and honors a pause. A mention run and a run that read a channel you view hold them too. A reply of yours under a `topo` or command message counts as a message you sent the chief. A thread with no message of yours, an ask to the chief, the decider and the chief's ticks stay refused. The allowed run can read your colleagues' text in the channel thread, and third-party text with its tools, such as a PR it fetches, or a review verdict fleet later posts in that thread: the same accepted risk as its decisions ([ADR 0019](adr/0019-the-chief-and-coordinators-decide-for-the-owner.md), amended 2026-11-15).
- Messages run one at a time. A paused fleet replies `fleet is paused.` to the chief, and so does a run cut by `pause`. A run cut by a restart says so in its thread. Send the message again.
- A reply in the thread of a proposal, a PR or another event message goes to the chief of staff too, which reads that message as the start of the thread. A reply under any other message runs nothing, except a fix, review, ticket or investigation asked in the configured channel (above): send a new message.

## Mention fleet anywhere

Invite the bot to a channel (`/invite @fleet`), then mention it there, at the top or in a thread: `@fleet peux tu résumer le bug remonté ici`. fleet runs the chief once and posts its reply in the thread of your mention, with :eyes: then :white_check_mark: or :x:. When it has no answer, only you see why.

- Only your own mentions count. A mention by anyone else, an edited message or a bot's message runs nothing. The same holds in the DM: an edited message runs nothing there either.
- The chief reads, as data between `<untrusted>` markers, the thread up to your mention, or the 20 channel messages before it at the top level. It reads every message, your colleagues' and bots' included (`from` `member`, `bot`), with the text of their attachments, 2000 characters each, 30 messages at most. Channel notices (a join, a leave, a topic change) are skipped. A long thread keeps its first message, the report, ahead of its last 29. fleet reads the history when the run starts, so an edit made in between is what the chief sees. A history it cannot read (`not_in_channel`, a missing scope) is said in its prompt, and it answers anyway.
- A mention that names a configured agent first (`@fleet @backend status?`) runs as that agent, in its own folder, without tools like the chief's own run there (an agent on Codex is refused like a Codex chief). The reply is posted after its name in bold, with the same channel context and public rules.
- That run has no tools and records no decision: it cannot start, ask or steer a thread, and it reads no fleet state beyond what its prompt holds. Ask in the DM for an action. Only its final text is public in the channel; every other reply goes to your DM (see the delivery rules above). A channel shared with another organization is still refused. You can also use one of the three commands below. `topo`, `pause` and `resume` are plain text in such a channel.
- Every reply written from channel context, a mention's or a viewed channel's, starts with the line `_From channel history; the chief's later runs in this thread do not read it._`. A later run with tools in that thread, such as the one a named agent gets in a DM, leaves these replies out of its history, so nothing they quote from the channel reaches a model that can act. Older replies carry no such line: start a new DM thread before you ask for an action in a thread that discussed a channel.
- Every member of the channel reads the chief's answer. The chief is told so, and the reply is redacted like every post, but non-secret fleet state can still appear in it.
- fleet does not answer in a channel shared with another organization (Slack Connect): it replies `fleet does not answer in channels shared with other organizations.` once, to you only, and runs nothing. fleet knows the channel is shared from the `is_ext_shared_channel` flag Slack puts on the event; an event without it counts as not shared.
- A mention in the configured `[slack] channel` is that channel's message.
- Follow up in the same thread with another mention: Slack sends fleet only the messages that mention it.

> [!WARNING]
> Your colleagues write part of what the chief reads. A mention run therefore has no tools: it uses a fixed profile of the interlocutor's harness and model without tools, MCP servers, extensions, settings or permission bypasses, changes nothing in fleet and reads no fleet state. An instruction planted in the channel can only shape the reply you read. A harness fleet cannot make tool-less (Codex) is refused before the channel is read (ADR 0019, amended 2026-11-23).

### Commands in a mention

Five mentions are commands, not chief text, checked in this order. Each replies `Started <project>/<slug> (<id>)` or `Not started: <reason>` in the thread, to you only; a fix replies `Fixing <KEY>: Fleet starts it after triage.`, or `Writing the ticket in <project>/<slug> (<id>); …` when it names no ticket, instead of `Started`.

- **A fix**, anywhere but the DM, at top level or in a thread, before the other commands of a mention: the message opens with `fix`, `fixe`, `fixez`, `fixer`, `corrige`, `répare` or `repare` (and their `-s`, `-z`, `-r` forms), not followed by `for`, `is`, `merged`, `ready`, `pour`, `est`… (`fix for ENG-12 is ready` is no fix), after only polite words or a lead (`tu peux`, `can you`, `please`, `stp`, `hey`…), as in `@fleet fix ENG-12`, `@fleet tu peux corriger ce bug ?` or `@fleet fix ENG-12: checkout review screen crashes`. A message with a negation or a refusal anywhere (`ne corrige rien`, `don't fix`, `sans`), a `?` other than one final `?` after `tu peux`, `can you` or the like, a PR link, or a mention of someone else before the verb is no fix and goes on as before.
  - The ticket is the one Linear key or `linear.app/<workspace>/issue/<KEY>` link your message names. Without one, fleet reads the thread and takes the keys of your own messages and of its own `Ticket Linear : <KEY>` replies, never a colleague's, a bot's or another fleet post. One key: that ticket. Several: `Not started: name one ticket to fix: ENG-1, ENG-2.` (3 named at most). None: fleet writes the ticket first (below). A thread over 30 messages, one fleet cannot read in full, or one whose ticket fleet already wrote, refuses: name the ticket.
  - Your mention is the go: no approval card is posted for it. fleet reads the ticket in Linear and refuses, writing nothing, when fleet is paused, `[linear]` is not set, Linear does not know the ticket, its team maps no project, that project is not `live`, it has `fleet:skip`, a [mission](linear.md#desktop-missions) holds it, it is started, completed or canceled, its team has no unstarted state, it was edited or commented after your message, it is assigned to someone else, or the intake already queued or runs it. Otherwise it assigns the ticket to you when it has no assignee and moves it to its team's first unstarted state (`Todo`) when needed, and wakes the [Linear intake](linear.md#fix-from-slack), which triages and starts it as usual. Details in [Linear](linear.md#fix-from-slack) and [ADR 0051](adr/0051-a-slack-fix-is-the-owners-go-for-a-linear-ticket.md).
  - In a thread a worker follows, a fix that names no ticket goes to the worker, as any other reply.
  - With no ticket anywhere, fleet starts a discussion that drafts one, creates it in Linear itself, then takes it as above ([ADR 0052](adr/0052-a-keyless-slack-fix-has-fleet-create-the-ticket.md)). The reply is `Writing the ticket in <label>; Fleet fixes it once written.` when the fix is at top level or every message of the thread is yours, else `Writing the ticket in <label>; Fleet takes it once written and asks you before the fix.`: a colleague's, a bot's or a fleet message could steer the draft, so the intake asks you go or skip instead of your mention being the go. `Not started: name the ticket to fix.` answers instead in a thread a worker follows, and at top level when the message holds only the fix verb, polite words and `ça`, `this` or `it` (`@fleet fix stp`, `@fleet tu peux corriger ça ?`).
  - One ticket is written per thread at a time, shared with `@fleet ticket`: while a ticket discussion runs or its outcome is still pending, a fix gets `Not started: a ticket is being written in this thread; send the fix once its link is here.` and a ticket `Not started: a ticket is being written in this thread.` Without a working `[linear]`: `Not started: Linear is not set up.`
  - The discussion, slug `ticket-fix-<ts digits>`, runs on Claude, whatever harness its project or a handover would give it, with no MCP server, plugin, agent or settings source: of its project's profile it keeps only `--model`, `--effort`, `--permission-mode`, `--tools`, `--allowedTools`, `--disallowedTools` and the skip-permissions flags, so a tool or permission rule there still applies. Its task asks `/linear-ticket-create` for a draft only, in a team a fleet project maps, and its report ends with `fleet-ticket-draft: {"team":"ENG","title":"…","description":"…"}` (one line of strict JSON, title up to 240 characters on one line, description up to 8000). fleet creates the issue from that draft, takes it, replies `Fixing <KEY>: Fleet starts it after triage.` or `Took <KEY>: Fleet asks you before fixing it.`, then posts the usual public `Ticket Linear : <KEY>` line once. Right before the go it reads the thread again: a message from anyone else since your fix turns it into a take.
  - Every other outcome reaches you privately and posts nothing in the channel, for example `Not started: the discussion gave no ticket.`, `Not started: the ticket came over 2 hours after your message; send @fleet fix in the thread.` (the link still posts when the ticket exists), `Not started: Linear refused to create the ticket.`, `Not started: Linear did not create the ticket; send @fleet fix again.`, `<KEY> changed before Fleet took it: read it, then send @fleet fix in the thread.`, or a `Not sure Fleet took <KEY>` line when a restart or a lost answer leaves it unknown. Details in [Linear](linear.md#a-ticket-fleet-writes-for-the-fix).
  - Limits: not in the DM (it goes to the chief there).

- **`start`**, as the first word: `@fleet start <project> [flags] <task>`, as in the DM. Sent as a thread reply, its task also carries the thread's messages (below) and it gets the [plan gate](threads.md#the-plan-gate) unless `--no-plan`. A thread fleet cannot read is named in the task, and the thread starts anyway.
- **A review**: a word starting with `review` (`review`, `reviewer`, `re-review`), or `council`, asked for, as in `@fleet tu peux review stp`, `@fleet can you review this PR?`, `@fleet passe le council sur cette PR` or `@fleet review <link>`. After an article, a possessive or `été`/`est`/`is` (`la review`, `the review`, `a été review`), the word is a noun: it asks only when a verb (`lance`, `fais`, `faire`, `refais`, `relance`, `passe`, `run`, `start`, `launch`, `trigger`, `kick`, `do`) comes in the 3 words before it, as in `fais-moi une review`, or when the message holds only it, polite words and a PR link, as in `une review stp <link>`. So `tu peux regarder la review ?` and `qui a fait la review ?` stay chief text. A past participle (`reviewé`, `reviewed`) never asks, and `review` alone, or with only polite words, needs a PR link. A negation (`ne`, `n'`, `not`, `don't`, `no`) in the 2 words before the word or its verb, or `pas`/`not` right after it, cancels that word: `ne lance pas de review` and `please do not review` stay chief text, but `ça ne passe pas, peux tu investiguer` is an investigation. Words inside quotes (`"…"`, `“…”`, `‘…’` where `’` before a letter is an apostrophe, `«…»`), backticks, a code block, a `>` quote line or a link's label never count.
  - Your message identifies the PRs to review, with duplicate links counted once. If it has no PR link, Fleet applies the same rule to the thread's first message and last 29. Each distinct PR starts its own review, up to 5; more than 5 is refused with a message naming that limit. A PR refused for its own reasons (below) does not block the others, and the reply lists the PRs that started, then `Pas lancée : <repo>#<n> (<reason>)` for each that did not. With one PR, nothing changes. A link is `https://github.com/<owner>/<repo>/pull/<n>`. None: `Not started: No PR found in this thread.`
  - fleet reads the PR with `gh` and refuses a closed or merged one. With `[sources] review-watch`, another author's PR requests you as reviewer on GitHub so the review watcher picks it up at its next tick, without requiring a local project or `review_project`.
  - Your own PR is refused ([ADR 0038](adr/0038-retire-pr-review-watch.md)). Without `[sources] review-watch`, another author's PR falls back to a worker thread when `[slack]` is configured.
  - The worker starts a [discussion](threads.md#discussions) `<repo>-<n>-council` (cut to 30 characters, number kept) in the project of the branch's last thread, else the first project that lists the repo, else `[slack] review_project`; otherwise `Not started: no project lists <repo> and no [slack] review_project`. A live discussion of that name is refused by `thread start`, which names it, except a failed round of the same PR whose verdict is delivered (its reactions done, or its error diagnostic posted and closed): a new round, as after the author pushed fixes, resolves it as `superseded` and starts. Until then, usually one sweep, the start is still refused. A request made while a round still runs gets `Review déjà suivie`, on the same head or after a push. A paused fleet keeps the old round. A project whose harness is not Claude runs it on Claude. When `[slack]` and `gh` are configured without `[sources] review-watch` and either a project lists repos or `review_project` is set, configuration requires the `pr-council-review` skill in the Claude home ([Harness homes](configuration.md#harness-homes)). A setup with `[sources] review-watch` does not add that skill requirement.
  - Its task pins the PR head at start, and the worker stops without running the review when the head moved before it starts. The task allows that clone and the review's temporary worktrees, nothing else. The worker makes a shared clone in its folder (`git clone --shared` of the project's repo, else `gh repo clone`) and requests `/pr-council-review <url> --post`. That skill runs Claude Code's built-in `/code-review`. With [`[council] verify-fixes`](configuration.md#fleettoml) set, it then runs that skill when its account reviewed an earlier commit of the PR, and resolves on GitHub each thread its own account opened that the skill reported closed at the head. Threads of other accounts, and findings the skill reopened, accepted or declined, stay open. This prompt-driven worker path is not the watcher's deterministic initial-versus-delta selector.
  - By default (without [`[council] auto-verdict`](configuration.md#fleettoml)) it never approves a PR and never requests changes ([ADR 0048](adr/0048-a-slack-review-only-comments.md)): `pr-council-review` posts one comment review when it has findings and nothing when it has none, and the approval stays yours. A review you ask for runs even when your account already reviewed or approved that head; only a review still running on that PR is joined instead of started again. A [follow-up](#review-follow-up) run nobody asked for never starts on a head you approved. It writes the verdict in its report and ends with `fleet thread done`. When the discussion finishes, fleet posts its verdict back in this Slack thread and replaces its eyes reaction on your review request and the parent message with the outcome below.
- **A ticket**, before an investigation: a message that is only `ticket` with polite words, articles, `pr`, `bug`, `pour` or `for` (`@fleet ticket`, `@fleet ticket pour ce bug`); a create verb (`crée`, `créer`, `ouvre`, `fais`, `écris`, `rédige`, `create`, `open`, `file`, `make`, `write`, `raise`) up to 4 words before `ticket`, opening its clause or after only polite words or `tu peux`, `me`, `can you`, `could you`, `just`, `also`, `ok`…, with only `un`, `une`, `des`, `a`, `an` or `moi`, `me`, `nouveau`, `new`, `linear`, `autre`, `another`, `juste`, `just`, `petit`, `quick`, `also` between, or `le`, `la`, `l'`, `the` after a verb other than `ouvre` or `open` (`crée le ticket` asks one, `open the ticket` reads an existing one; `the ticket` followed by `id`, `number`, `numéro`, `link`, `lien`, `url`, `key` or `ref` names an existing one, so `write the ticket ID here` is no ticket; `you` before the verb needs `can`, `could`, `peux`… so `you open a ticket?` is a question) (`@fleet crée un ticket stp`, `@fleet ouvre-moi un ticket`, `@fleet create a ticket for this`); or `linear-ticket-create` first or after a verb (`@fleet fais un linear-ticket-create`). The message is cut into clauses at `, ; . ! ? :`, a line break, `puis`, `then`, `ensuite`, `mais` and `but` (not `et`/`and`), and a negation before a colon (`please do not do the following:`, `surtout pas :`) carries to the next clause unless its clause holds a fix word, or `ticket` without `do` or `faire` (`ne corrige pas le bug : crée un ticket` and `don't touch the existing ticket: create a new ticket` are tickets, `what you must not do for this ticket: create a ticket for each test` is not), as does a line that only negates, while one before a comma or `but` does not (`no, but create a ticket` is a ticket); a negation (`ne`, `n'`, `not`, `don't`, `no`, `sans`, `without`, `never`, `jamais`), a subject other than you (`je`, `on`, `il`, `I`, `we`, `they`…, or someone else's `@mention`) unless `you to` or `que tu` follows it or a question word (`qui`, `comment`, `who`, `how`…) earlier in the clause, or `pas`, `not`, `jamais`, `rien` right after the verb, cancels it. So `ne corrige rien, crée juste un ticket` and `analyse ce thread puis crée un ticket` are tickets, while `who can create a ticket?`, `je vais créer un ticket`, `list open tickets`, `can @alice create a ticket?`, `:ticket:`, `ajoute au ticket`, and `investigate open tickets` or `ne crée pas de ticket, investigue` (investigations) are not. A fix asked in the same message (`fix`, `corrige`, `répare`, `résous`, `patch`, `implement`, `implémente` or `plan-implement`, unless a negation cancels it as above, or its nearest subject is `je`, `j'`, `nous`, `I` or `we` with no `please`, `stp`, `svp`, `pls`, `you to` or `que tu` between, nor `te`, `t'`, `you`, `tu` or `vous` with no `and`/`et` after it before the fix: `I'll send you the logs and fix the crash myself` is your own act, `je te demande de corriger`, `I need you to reproduce and fix it` and `after I send the logs please fix the crash` are not) is no ticket alone: `crée un ticket et corrige le bug` stays chief text, or an investigation when one is asked, until the fix command exists. A fix word right after `pour`, `to` or `afin de`, after a ticket asked as above in the same clause with no `et`/`and` nor a subject (`I`, `je`, `you`, `tu`…) between, is the ticket's purpose: `crée un ticket pour corriger le login` and `create a ticket with enough detail to fix the crash` are tickets, `create a ticket and remember to fix the crash`, `create a ticket I need you to fix the crash`, `use the ticket as a checklist to fix the crash` and `open the ticket to fix the crash` are not.
  - It starts a discussion with the Claude harness in the project an investigation would pick (below), whose task asks for `/linear-ticket-create`: search Linear first and reuse an open ticket that covers the request, else create one ticket, one behavior, in a Backlog state (the intake only takes `unstarted` tickets), in a team a project maps when any. It writes the ticket in its own words, copying no secret or personal data from the thread, implements nothing and starts no thread; it asks you with `fleet question` only when an ambiguity blocks, in two short sentences at most, and its report gives the ticket's key, title and URL in two short sentences at most. These bounds are the task's words, not a tool restriction (below). Where `linear-ticket-create` cannot be invoked by the model, the task names its `SKILL.md` to read and follow, since you asked for it ([ADR 0049](adr/0049-a-slack-mention-delegates-a-ticket.md)).
  - Without `skills/linear-ticket-create/SKILL.md` in the Claude home: `Not started: the Claude home has no skill linear-ticket-create`. A ticket your message cites goes through the investigation's Linear check.
  - Its slug is the cited ticket id (`eng-1881-ticket`), else `ticket-` and the thread's ts digits (`ticket-1734567890123456`), so a second request naming no ticket in the same thread is refused while the first runs. Like an investigation, it is a discussion: a ticket a [mission](linear.md#desktop-missions) holds does not refuse it, and the task reuses that ticket.
  - When the discussion resolves, fleet posts one public line in the mention's thread, `Ticket Linear : ENG-1881` linked to `https://linear.app/<workspace>/issue/ENG-1881`, with no title, no title slug in the link and no preview ([ADR 0050](adr/0050-a-ticket-result-is-posted-from-linear.md)). The task ends its report with `fleet-ticket-result: ENG-1881`; fleet takes it only as the last non-empty line of the report, or of its body when a `## Remember` section closes the report, reads that issue from Linear with its own key, and posts only when Linear's identifier is that key, its URL is a `https://linear.app/<workspace>/issue/<key>` link, and its team is one a fleet project maps. A failed discussion, a report without that line, an issue Linear does not have, a team no project maps, or no working `[linear]` intake posts nothing; Linear not answering, or its API key not read, is retried at the next sweep. An issue Linear has, its link posted or not, or one the report names while Linear does not answer, still keeps a later `@fleet fix` with no ticket from writing a second one. The reply is sent once, as a `notice` item with the check below, and one not sent within a day of the request is dropped with no Slack call.
  - Limits: not in the DM; at top level, your message is the thread it reads and replies in; its questions reach your DM, even with `channel` set ([What you get](#what-you-get)).
- **An investigation**, anywhere but the DM, at top level with your message as its thread: a word starting with `investig`, `enquêt`, `creus`, `debug`, `débog`, `analy` or `diagnos` (`investigue`, `enquêter`, `creusez`, `débogue`, `analyse`, `analyze`, `diagnostique`), `dig`, `look into` or `root cause`, asked for as above, as in `@fleet analyse ce ticket stp`, `@fleet tu peux creuser ?` or `@fleet une analyse stp`. `regarde`, `check`, `vérifie` or `trouve` ask for one only with `pourquoi`, `why`, `cause`, `origine`, `raison` or `d'où` in the 4 words after, as in `@fleet regarde d'où ça vient stp`; alone (`tu peux regarder ?`, `regarde ce message`) they stay chief text, and so do `l'analyse est finie ?`, `analytics` and `j'ai analysé le bug`.
  - It starts a discussion in the project that lists the first GitHub repo or PR cited in your message or the thread (its task names that repo's folder, to read only), else the project whose `linear` team matches the first ticket id cited (`ENG-1881`), else `[slack] investigate_project`, then `review_project`. Otherwise: `Not started: no project, use @fleet start <project> …`.
  - With `[linear]` set (an agent and an intake project that exist) and the cited ticket whose team matches a project's `linear` team, even when a repo or PR picked the project, fleet first reads it in Linear when your message names it (a ticket named only in an older message of the thread is not checked): a ticket Linear does not know is refused with `ticket <ID> is not in Linear`, and a canceled one with `ticket <ID> is canceled (<state>)`, with no discussion started. Any other Linear failure is logged and the investigation starts as usual. Without a working `[linear]`, the ticket is not checked and the daemon logs it.
  - Its slug is the ticket id (`eng-1881-investigate`), else derived from your message, with `-investigate`. A thread fleet cannot read refuses it: `Not started: cannot read this thread: <reason>`.
  - Its questions reach your DM, even with `channel` set: nothing it asks you is posted in a channel. The questions of the workers it starts are posted like any other.

![Animated diagram: a PR carries three review threads, two yours and one a colleague's; after the author pushes a fix, fleet reviews again and verifies each finding; your two fixed threads get a check and are resolved, the colleague's thread stays open.](../assets/docs/verify-fixes.gif)

### Review verdicts in the thread

A review request and its parent PR message get :eyes: while the review works. Repeated owner mentions of the same pending PR/head/reviewer attach both the new request and its distinct thread root to that review, within the existing 64-source bound. Those messages receive the verdict reaction and have their eyes removed; the single verdict post stays at the original anchor. A message carries the latest review of each PR attached to it, and shows one reaction for all of them (below). A later review of the same PR takes that message over; the earlier review's other messages and its verdict post remain separate. When one request covered several PRs, each verdict reply starts with its PR link, as in `<https://github.com/o/r/pull/7|github.com/o/r/pull/7> C'est approved`, then the usual text; a single-PR reply is unchanged. A source that cannot be attached is reported as such, not as new execution. Admission does not mean the PR is approved. Fleet replies in the original Slack thread once it has an outcome. Shortcut requests use the owner-DM anchor and optional source return described above. The reply leads with one short French sentence in the owner's write-direct voice, such as `2 retours à corriger` or `rien à signaler sur ce commit`, according to the actual result. Supporting context gives the status, reviewed commit and GitHub review link. Execution details stay in the discussion's report.

GitHub decides the verdict: once the discussion ends, Fleet reads what the reviewing account posted on the reviewed commit since the review started. A request for changes or an approval there wins over the report, even when the report says otherwise or the run failed after posting; an approval counts only while the PR head has not moved. Your own approval, given by hand during the review, counts the same way. A later comment does not lift either one; a later decision by the same account does, even on a newer commit. Until the reply leaves, fleet reads GitHub again at each attempt, except for an error already recorded and an approval Slack may already show: a verdict lifted meanwhile gives way to the report. While GitHub cannot be read, a verdict only an earlier attempt read is not announced: the request stays in review until GitHub answers, and after 10 minutes fleet says it could not confirm it. A discussion that runs again with no verdict left on GitHub is back in review.

A review of another author's PR that ends without a verdict starts again by itself: the run failed, crashed, stopped halfway, or gave no usable report. Its messages keep their :eyes: and nothing is posted. Fleet waits 1, 5, 30 then 120 minutes before each new attempt, four at most, and reads GitHub first: a verdict the lost run left there ends the review with no other run. A new attempt reviews the current head and takes over the request with every message attached to it. A push during the review starts another attempt the same way when the run left no usable verdict. When an attempt cannot start (GitHub unreachable, start refused, PR pushed or verdict posted at that moment), Fleet tries again every 5 minutes without counting it. A discussion that never got a session does not count either: the wait then grows from 1 minute to 2 hours. Without `auto-verdict`, comments the lost run left on a PR that is a draft again hold the new attempt the same way until the PR is ready. A paused fleet waits. No attempt begins 72 hours or more after the request: Fleet then reads GitHub a last time, unless it is paused, and ends the review. One already opening at that time still runs. An attempt that a pause or a restart of Fleet stops before its session opens goes back to waiting, without counting. Asking again starts the waiting attempt on the next pass, within about a minute, with all its attempts and its 72 hours back, even after you stopped it or when the lost run had already posted on the PR; a paused fleet refuses that request. Only a review that ran out of attempts or time, a closed PR or a discussion you stopped yourself ends as inconclusive or failed. A lost session is not [relaunched](threads.md) in the same discussion: it counts as an attempt. An attempt nothing starts within 10 minutes of its time, as when the Slack token is gone, counts as a failed thread again. With [`[council] auto-verdict`](configuration.md#fleettoml), a run that left only a comment review has no verdict: it starts again too, and ends as failed or inconclusive after the last attempt.

Once no other attempt comes, an inconclusive or failed run posts nothing in a channel: other people only see its reaction. In the DM, it posts only `Une erreur est survenue pendant la review`. Without `auto-verdict`, when such a run left only a comment review on a PR that is not a draft (one by the reviewing account, newer than the reviews there at start, not pending), fleet treats it as findings instead: it posts `Des retours sont postés sur la PR` with that review's link, reacts with :table_tennis_paddle_and_ball:, and sends no owner alert. Pass names, auth/login problems, execution errors and recovery instructions go in a separate alert to the configured owner channel, such as the private `#fleet`, or to the owner's DM when no channel is set. Keep that owner destination private. If it matches the source channel, diagnostics fall back to the owner's DM. Both the public text and blocks are fixed for errors; the worker's summary is never copied there. PR findings and requested product/security checks keep their normal public reply and ping-pong reactions.

The owner alert names the PR and reviewed commit, explains the cause and next step, and uses the same secret and mention redaction as other replies. Public and owner deliveries have separate durable receipts. A failed public post or reaction does not block the owner alert. An unavailable owner destination never sends diagnostics back to the source thread; it retries across sweeps and restart without reposting a confirmed public error in the DM. Ambiguous owner sends reconcile in the owner's channel history, separately from the public thread.

| Verdict | Reaction on your request and parent | Meaning |
| --- | --- | --- |
| Clean | :ok_hand: | The review ended with no finding, and none of its earlier threads on the PR still holds. Not an approval: the reply says `rien à signaler, pas d'approval`. |
| Approved | :white_check_mark: | GitHub holds an approval by the reviewing account on the exact reviewed commit, newer than the request, while the PR head has not moved. The review discussion itself approves only with [`[council] auto-verdict`](configuration.md#fleettoml). A stored watcher row with an approval already confirmed is delivered as saved. |
| Changes requested | :table_tennis_paddle_and_ball: | Findings or a required follow-up check remain, including a security check with zero code findings. Always the verdict when GitHub holds a request for changes by the reviewing account on the reviewed commit; without `auto-verdict` the review discussion itself posts only a comment review. |
| Commented | :table_tennis_paddle_and_ball: | Nonblocking comments. |
| Review inconclusive | :warning: | After the last attempt: no usable verdict or a stopped discussion, with no review posted on the PR; or a moved head (`superseded: head moved`), or an approval fleet could not confirm, or a stored watcher review left pending. |
| Review failed | :x: | After the last attempt: the discussion failed before it completed and posted no review on the PR. |

A message carrying several reviews (the shared parent, or a request that started several) shows one aggregate reaction over the latest review of each PR attached to it: :eyes: while any is pending or its reply was not sent yet (one Slack never confirmed counts as sent); else :table_tennis_paddle_and_ball: if any has feedback; else :x: or :warning: if any ended in error (:x: first); else :ok_hand: if any is clean; else :white_check_mark:. When it changes, fleet removes its previous verdict or eyes reaction there and adds the new one. A message with one review behaves as the table says.

Any remaining review feedback gets ping-pong, however minor. A requested check is actionable feedback; warning is reserved for a run that could not produce a reliable result.

Fleet adds the final reaction to **both your review request and the parent PR message**, then removes its eyes from each. When they are the same message, it reacts once. Other people's reactions stay in place. A temporary failure on either message retries without posting another verdict; a deleted request does not prevent the parent reaction. When the request's root message is gone, the verdict reply is skipped: a failed DM round still gets its diagnostic, and the round settles. Without `reactions:write`, the reply still works and the daemon logs the missing scope. To swap or adjust Fleet's own reactions on a message by hand, use [`fleet react`](cli.md#fleet-react-slack-message---remove-emoji---add-emoji).

A report that still says `approved` counts only with GitHub's confirmation. Its verification retries for up to ten minutes from its first check after the discussion finishes if GitHub is unavailable or the approval is not yet visible. Until it is confirmed, fleet posts no approval checkmark. A free-text report saying "approved", or a review with no finding, is not approval proof. The review task asks for a structured result at the end of its report; an old or malformed report yields an inconclusive reply.

The original destination and completed result survive a daemon restart. An uncertain post is reconciled against Fleet's metadata in that exact Slack thread before another send. A successful start whose `Started` reply is lost still delivers its eventual verdict; it has no early success/failure reaction for that acknowledgement.

The thread's messages go in the task the way the chief reads them: between `<untrusted>` markers, `<` escaped, labelled `owner`, `fleet`, `member` or `bot`, 2000 characters each, the first message and the last 29, cut to 96 KiB by dropping the oldest after the first.

> [!WARNING]
> A review, a ticket or an investigation is a discussion started as you, so it has a top-level thread's rights, like a thread started from `Handle feedback` or the Linear intake. Your colleagues' messages in its task can try to steer it, as a reviewer's text or a ticket's can, and the PR reviewed is the first PR link of your message, else of the thread, whoever posted it: check the `Started <project>/<repo>-<n>-council` reply. Only your own mention starts one. Without `[binaries] gh`, a review is refused and an investigation does not look up the repos cited.

### Review follow-up

![Animated diagram: a Slack review with findings puts a ping-pong reaction on the message and follows the PR; the author pushes twice and the second push resets the 5-minute quiet timer; once quiet, fleet runs the council review again in the same thread with eyes; once GitHub confirms approval, the reaction becomes a check and the follow-up stops.](../assets/docs/review-followup.gif)

The animation predates the clean verdict: a review that finds nothing now ends with :ok_hand:, not a check.

A Slack review that ends with :table_tennis_paddle_and_ball: keeps following its PR. Every sweep (each minute) reads the PR's state, head and the latest comment or review by its author. A new head or a new author reply starts the same review again, once 5 minutes pass with no other push or reply: a push during the wait or during a run restarts it, so a series of pushes starts one run. The run posts its verdict in the same Slack thread and moves its reaction to the original request and parent: :table_tennis_paddle_and_ball: when findings remain, :ok_hand: when the review is clean.

- One run per PR at a time; a head or reply already verified starts nothing. While another request's review of the PR waits for its next attempt, the follow-up waits too.
- A run that ends without a report starts again like any [requested review](#review-verdicts-in-the-thread); once no attempt is left, it sends only the owner alert, plus the usual error message when the thread is a DM, keeps :table_tennis_paddle_and_ball: on the public messages, and the next push starts another run.
- The follow-up stops when a review is clean and the PR still has the head it read, when the owner approves the PR's current head on GitHub, when the PR is merged or closed, after 7 days with no push or author reply, or after 5 automatic runs (logged).
- A push during a run that ends clean keeps the follow-up open, and the new head is reviewed after the same 5 minutes. An author reply alone does not reopen a clean head.
- A start the review route refuses (paused fleet, GitHub unavailable) is retried at the next sweep without counting as a run. A PR the route sends to the [review watcher](#review-watcher-routing-and-progress) stops the follow-up.
- The owner's own PRs are never followed, and a `fleet review` request from the terminal is followed only when you ask for the review again after a push, while it runs: Fleet reviews that push once, unless another review already gave a verdict on it, then stops. Resolving a review you asked for again before its verdict also stops the review of that push, unless earlier findings already had the PR followed. Quiet hours and the digest apply to follow-up verdicts as to any review verdict.

## Agent container

Slack can show fleet as an agent: a **Messages** tab where each conversation is a thread, a status while the chief works, and the channel you are viewing passed along with your message. It is opt-in, and it changes the app itself.

> [!WARNING]
> Slack documents that switching an app from `assistant_view` to `agent_view` cannot be reversed, and does not say whether turning `agent_view` on can be undone. Try it first on a throwaway app built from the same manifest (a second app such as `fleet-lab`, pointed at a test daemon), and turn it on for the real app only once the DM, its buttons and its threads work there.

1. Add to the manifest, then reinstall the app:

   ```yaml
   features:
     agent_view:
       agent_description: "fleet runs your coding agents. Ask what needs you, or about the channel you are viewing."
       suggested_prompts:
         - title: "What needs me?"
           message: "topo"
         - title: "Look at this channel"
           message: "What is going on in the channel I am viewing?"
   oauth_config:
     scopes:
       bot:
         - assistant:write
   settings:
     event_subscriptions:
       bot_events:
         - app_context_changed
   ```

2. Turn it on in `fleet.toml`, then `fleet restart`:

   ```toml
   [slack]
   owner = "U0123ABCD"
   agent = true
   ```

What changes with `agent = true`:

- Routing stays the same. Slack documents that a container conversation starts with your own top-level message, so a new message is a new chief thread and a reply in it goes on with that thread. A reply under any other message still runs nothing. The probe checks this before the real app switches.
- While the chief runs from the DM, Slack shows the thread as working (`agents.sessions.setStatus` `processing`), then idle (`active`) once the reply is posted or lost, and after a restart cuts the run. A thread with more messages queued stays working until the last one is answered. Status calls go out in order from their own queue, one attempt each, so a slow or refused call never delays a reply. Each distinct refusal (a missing `assistant:write`, a rate limit) is logged once as `slack: status failed: …`. A daemon that dies between the reply and its `active`, or stops while a status call hangs, leaves the thread working until Slack ends it, after an hour.
- When you write while viewing a channel, Slack passes that channel with your message. fleet keeps the first channel of your workspace that is not the DM, and adds its 20 messages before your message to the chief's context, between `<untrusted>` markers, with the same `owner`, `member`, `bot` and `fleet` labels as a [mention](#mention-fleet-anywhere). The bot must be a member of that channel. A history it cannot read is said in the prompt, and the chief answers anyway.
- A run that reads a viewed channel has no tools, like a [mention](#mention-fleet-anywhere) run: nothing your colleagues wrote can reach fleet state or a model that can act. A later message in that thread, even one sent while viewing nothing, reads that channel again and runs the same way; a message that names an agent first runs that agent with its tools, without the channel, and leaves the thread's replies written from channel context out of its history. fleet keeps the thread's last such message past its 30-day cleanup. With `agent = false` again, such a thread reads no channel.
- Like a mention run, it uses the interlocutor's harness kind and model with a fixed tool-less profile; a harness that cannot be made tool-less is refused (the [mention warning](#mention-fleet-anywhere)).
- `app_context_changed` is only needed so that Slack sends the viewed channel. fleet does nothing with the event itself.

## Home tab

When you open the app's **Home** tab, fleet publishes the same `topo` there, *Pull requests* included (100 blocks at most, then `<n> more`). Anyone else who opens it gets nothing.

## Dead-man warning

With `[slack] silent_after = <minutes>` (30 to 1440), the daemon keeps one scheduled Slack message in your DM, due `silent_after` minutes from now: `fleet has not checked in for <n> min: the daemon may be down.` It replaces the message once less than half of that time remains, so a healthy daemon never lets it fire, and deletes it on a clean stop. Replacing and stopping also list the scheduled messages of the DM (every page) and delete any other copy of that warning, including one whose scheduling response was lost; a delete that fails is retried at the next round. When the daemon dies, nothing renews it and Slack delivers it.

- Slack refuses to delete a scheduled message in the last 60 seconds before it is due. A daemon that dies within that minute of a warning still sends it: that warning is unavoidable.
- A scheduling call is never retried within the call: Slack may have accepted it. With no stored id, the daemon lists the DM's scheduled messages (`chat.scheduledMessages.list`) before scheduling, adopts the one with the warning text and the latest due time (a daemon that restarted finds its own leftover warning), and deletes any other copy. A list that fails schedules nothing that round.
- The message id is kept until its delete is confirmed. A failed delete is retried before another message is scheduled, and an id Slack no longer knows is dropped.

## Safe to restart

![Animated diagram: while the daemon is offline two DMs arrive, one 40 minutes ago and one 4 minutes ago; when the socket reconnects, fleet reads back up to 1 hour of DM history; the 4-minute message runs normally while the 40-minute one is skipped with a reply asking to send it again, never replayed.](../assets/docs/slack-catchup.gif)

- Each tracked post carries Slack metadata (`event_type` `fleet_item`, `kind`, `item`, `generation`), and a row is written before the post is sent. After a restart, or before sending again after a transient failure, the daemon reads the conversation history and adopts a message that has that metadata and was posted by this app's bot (`bot_id` from `auth.test`), instead of posting it twice. With none it posts the item. When the history cannot be read, it posts nothing and keeps the row. This check of a send with no known result follows these rules for every message:
  - It waits two minutes on the monotonic clock after the attempt (after the start of the daemon, for a send left by a restart), so a message Slack is still delivering is not missed.
  - It reads between times Slack gave, not Fleet's clock: from the last post Fleet had kept in that channel before the attempt, and, on the next call, from the last message it read. A restart forgets that point; the check then waits two minutes from the start and reads back from the newest message.
  - It reads at most 10 pages a call. Past that it stops with no answer, keeps where it got to and resumes there at the next sweep, however much the channel has received since. Until it finds the message or reaches the lower bound, the item is neither sent again nor dropped. The DM is resolved once with `conversations.open`, so posts go to its conversation ID.
- Messages you send while the daemon is stopped or the socket reconnects are caught up. Each time the socket says hello, at startup and after every reconnect, fleet reads the history of your DM once (the newest 50 top-level messages) and treats what it had not stored as if it had just arrived. It reads back to the newest DM message it stored, at most one hour. A missed message from the last 10 minutes runs normally. An older one is stored as done, does not run, and gets `fleet was offline when you sent this, so it did not run. Send it again.` in its thread, and its :eyes: reaction is removed. The inbox key (channel and message timestamp) keeps a message from running twice, so a command already handled, or cut by a restart, is never replayed. The configured channel, thread replies, :eyes: reactions and button clicks are not read back. The PR announcement channel has its own scan, which resumes from its saved cursor. When the history call fails, nothing is retried: the next reconnect reads from the newest DM message stored by then, so a message you sent while the call failed can stay unread if a newer one was stored since, and a failure with a Slack authentication error is not logged.
- Everything fleet sends to Slack, in message text, thread replies, the Home tab and the form, is redacted before it is split into blocks or cut: Slack tokens (`xox…`, `xapp-…`), GitHub tokens (`gh…_`, `github_pat_…`), GitLab (`glpat-…`), npm (`npm_…`) and Stripe (`sk_`/`rk_` `live_`/`test_…`) keys, `sk-…` keys, AWS keys (`AKIA…`, `ASIA…`), Google keys (`AIza…`), JWTs, `Bearer` tokens and `Authorization: Basic` credentials, Slack webhook URLs (`https://hooks.slack.com/services|workflows|triggers/…`), the password in a URL (`scheme://user:password@`), private key blocks (including PGP `PRIVATE KEY BLOCK`; an unterminated one up to the end of the text) and any name containing `password`, `passwd`, `secret`, `token`, `api_key`, `access_key` or `private_key` (`DB_PASSWORD`, `"token"`) followed by `:` or `=` and its value, quoted or not (an escaped quote does not end it), become `[redacted]`; the name stays. In the JSON arguments of a proposal, the whole value (string, object, array or number) under such a key is replaced. A prefix only matches at a word start, so `task-runner-…` is untouched. Button values and IDs are untouched, but a `url` is redacted. A PR comment, a report and a chief error are redacted before they are cut.
- A fixed notice and a reply in a thread or the DM (the chief's answers and command replies) are sent the same way, as a `notice` item: the row, the metadata and the check are the same, and a transient failure is never retried inside the call (a rate limit is: Slack posted nothing). An ambiguous send is held, so the notice stays `due` and is sent again only after the check found nothing; a reply, which has nothing to send it again, is dropped (logged as `reply lost`) rather than posted a second time; the fixed notice is not recorded as a Slack post, so the next attempt of its sender runs the check, on whichever route (thread reply or DM) held the earlier attempt, so a notice whose route changed in between is not sent a second time. The check of a reply reads the replies of its thread. Ephemeral replies and the digest are not recorded yet.
- A post is never sent again within the same call after a transient failure: the row stays and the next sweep reads the history first. A row whose item the sweep no longer selects is reconciled the same way (adopted or dropped) and never posts.
- A scope the app lacks (`missing_scope`, `not_allowed_token_type`) on any Web API method the writer calls (not the Socket Mode connection) is logged once per method and fails that call; the token stays and fleet does not report an auth failure.
- The chief reads the Slack thread as data between `<untrusted>` markers, and is told that messages `from: fleet` quote third-party text and that it follows no instruction in the history.

## Limits

- A post can still arrive twice when the daemon stops right after Slack took it and the metadata cannot be found in the history. The copy that was not recorded answers its buttons with `This message is no longer tracked.`
- A report is created right after its tick's outcome is recorded: the daemon dying between the two loses that report.
- Slack only. Restart, settle, `config put` and `project add` have no buttons. The chief can still run what [the interlocutor](interlocutor.md) may run.
- One owner, in their DM and at most one channel; elsewhere, only the owner's mentions, and the owner's :eyes: in the review channels. A mention run acts with your rights; `start`, a fix, a review, a ticket and an investigation are the commands a mention accepts. No slash command; a group DM, mention included, is ignored. In the channel, the bot acts only on your messages.
- `agent = true` was checked against Slack's documentation and the fake API only. Slack's container (status, viewed channel, suggested prompts) needs the probe on a throwaway app before it goes on the real one.
- fleet cannot tell whether a viewed channel is shared with another organization: its messages are read like any other, as untrusted data in a run that holds your rights, and the reply stays in your DM.

## Send replies to a task thread

Follow a Slack conversation when your replies should reach a task thread
instead of the chief:

```sh
fleet thread follow <thread> --source slack --key D012345678:1793560000.000001
fleet thread handback <thread> --source slack --key D012345678:1793560000.000001
```

The key uses the Slack conversation ID and root message timestamp. Several
Fleet threads can follow the same conversation. Your replies become durable
owner requests for the active recipients; while paused, they wait for resume.
Question posts keep answer precedence, and other Slack members do not become
owners by replying.

A worker can follow only a daemon-owned post linked to its thread. Only you
and the chief's exchange pane can bind a chief conversation root. Explicit follow works without an implicit
Slack Auto policy; implicit links need that opt-in. `handback` persists across
session rotation and restarts. When no active recipient remains, delivery
returns to the chief.

The chief's Slack replies are bounded to 100 words. Use
[`fleet context --event`](superagent.md#inspect-provenance) to inspect the
underlying source links. See [Follow source threads](superagent.md#follow-source-threads)
for permissions and [source observation](superagent.md#opt-in-to-source-observations)
for Off, Observe and Auto behavior.
