# Slack

With `[slack]` set, the daemon reaches you in a Slack DM, or in a channel you pick. It posts what needs you and takes your answers from its buttons. You start work, ask for reviews and talk to the chief of staff from there. Outside the DM, mention `@fleet` in any channel it has joined.

The daemon connects out to Slack over Socket Mode, so the Mac needs no public URL. The reasons and limits are in [ADR 0020](adr/0020-the-owner-acts-from-a-slack-dm.md).

## What you can do

| You want to | Do this | Read |
| --- | --- | --- |
| Start work, pause fleet, see the board | `start …`, `pause`, `resume`, `topo` in the DM or your channel | [Talk to fleet](#talk-to-fleet) |
| Ask for anything else, or decide something | Write to the DM: the chief of staff answers | [The chief and other agents](#the-chief-and-other-agents) |
| Get an answer about a conversation | `@fleet <question>` in its channel or thread | [Mention fleet anywhere](#mention-fleet-anywhere) |
| Have a bug fixed, a ticket written or a problem investigated | `@fleet fix ENG-12`, `@fleet ticket`, `@fleet analyse ce bug` | [Commands in a mention](#commands-in-a-mention) |
| Have a PR reviewed | Your :eyes: on its announcement, `@fleet review <link>`, the `fleet:review` shortcut, or its link in the DM | [Review a pull request](#review-a-pull-request) |
| Answer a question, decide a proposal, fix red CI, feedback or a conflict | The buttons of the messages fleet posts | [What you get](#what-you-get) |
| Choose when messages arrive | `quiet`, `mute`, `digest` | [Quiet, mute and digest](#quiet-mute-and-digest) |
| List your PRs that are ready to announce | `recap_at` | [PR recap](#pr-recap) |
| Ask a colleague for a first review | The desktop app, which posts to Slack once you confirm | [First review request](#first-review-request) |
| Post a free-form message as the Fleet bot | `fleet say <permalink \| channel[:ts]> (--text <text> \| --text-file <path>)` | [Post a free-form message](#post-a-free-form-message) |
| Send your replies to a task thread, not the chief | `fleet thread follow` | [Send replies to a task thread](#send-replies-to-a-task-thread) |
| Know that the daemon died | `silent_after` | [Dead-man warning](#dead-man-warning) |

Three rules hold everywhere:

- **Only you act.** Messages, mentions, reactions and clicks of anyone else run nothing.
- **Only results are public.** Outside the DM, everyone sees the chief's answer, `topo`, `Activity` lines, a review verdict, a ticket's link and the [fixed notice](#review-fixed-notice). Every other reply goes to your DM ([Where replies go](#where-replies-go)). If you pick a channel for notifications, its members read those too.
- **Nothing runs twice.** A command cut by a restart is never replayed ([Safe to restart](#safe-to-restart)).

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

   On Linux the tokens go to your keyring, through the Secret Service (`secret-tool`, from libsecret). It prompts for the value:

   ```sh
   secret-tool store --label='Fleet Slack bot' service fleet-slack-bot
   secret-tool store --label='Fleet Slack app' service fleet-slack-app
   ```

   The keyring must be unlocked when the daemon reads them.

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

6. `fleet status` shows `slack: connected`. Send `topo` to check in the app's **Messages** tab, or `@fleet topo` in the channel.

> [!WARNING]
> Anyone who holds your Slack account, or its tokens, acts as you for what Slack can do: answer, approve and reject. Run `[slack]` on one machine only: a second daemon with the same app would split the events between them. In a channel, every member reads what the bot posts, args included, though only you can act.

### Update an app already installed

Update its manifest, then **Reinstall to Workspace**, for each feature it lacks. A workspace that restricts apps may need an admin to approve the new scopes. Updating the Fleet binary alone changes nothing in the app.

| For | The app needs |
| --- | --- |
| Reading a private channel | `groups:history`, event `message.groups` |
| Fleet's own reactions and the Home tab | `reactions:write`, event `app_home_opened`, the Home tab |
| [Mentions](#mention-fleet-anywhere) | `app_mentions:read`, `channels:history`, event `app_mention` |
| The [fixed notice](#review-fixed-notice) DM | `users:read`, `users:read.email` |
| The [eyes trigger](#review-from-your-eyes-reaction) | `reactions:read`, event `reaction_added`, and the `reactions:write` user scope to remove your :eyes: |
| The [`fleet:review` shortcut](#review-a-pr-shared-in-a-human-dm) | The message shortcut and the `commands` scope |

Without `reactions:write`, fleet logs `slack: reactions need the reactions:write scope; reinstall the app` once and stops reacting until the next restart; everything else works.

## Talk to fleet

In the DM, write directly. A leading `@fleet` is dropped, and a message that starts with a mention of someone else runs nothing. In the configured channel, fleet only reads a message that mentions `@fleet`, thread replies included. In any other channel, see [Mention fleet anywhere](#mention-fleet-anywhere).

| Send | What happens |
| --- | --- |
| `start <project> [flags] <task>` | Starts a thread, as you. |
| `topo`, `topo <topic>` | Shows the board, or the items of one topic. |
| `pause`, `resume`, alone in the message | Same as `fleet pause` and `fleet resume`. The reply is `fleet is paused.` or `fleet resumed.` (`resume` restarts ticks and effects). |
| A message that asks for a review and holds a PR link, or `fleet:review <link>` | [Reviews the PR](#review-a-pull-request). |
| A PR link alone, in the DM | A `Review` button in the message's thread. |
| `@<agent> …` | Runs that agent instead of the chief. |
| Anything else | Goes to the chief of staff. |

In the configured channel, a message that asks for a [fix, a ticket or an investigation](#commands-in-a-mention) with a mention's words starts it too, at top level or in any thread. The DM does not take these: there, they go to the chief.

A command is never replayed after a restart: one queued or running when the daemon stopped replies `This command was cut by a restart. Send it again.` The `Review` button offer is the exception: it is posted again. Messages run one at a time.

### Start a thread

`start <project> [--repo r] [--slug s] [--pr n|url] [--plan | --no-plan] <task>` goes through the same call as `fleet thread start` and replies `Started <project>/<slug> (<id>)` or `Not started: <reason>`.

- Any top-level message whose first word is `start` is a command, never chief text.
- `--pr` takes the PR's number or its GitHub link, which picks the repo by its origin.
- Without `--slug`, the slug is derived from the task (`[a-z0-9-]`, 30 characters).
- `--plan` adds the [plan gate](threads.md#the-plan-gate).
- Flags go before the task: one inside the task is refused, and so is a flag typed with a typographic dash instead of `--`.
- A malformed command replies `Not started: usage: start <project> [--repo r] [--slug s] [--pr n|url] [--plan | --no-plan] <task>`, or the flag at fault.

### Read the board

`topo` replies in the thread with the content of `fleet topo` laid out for Slack:

- one block per stage with an emoji per item, the PR of an item as a link, facts and ages in italics (a question's or a failure's fact stays upright), at most 15 items a stage;
- after *Needs you*, the [Pull requests](board.md#pull-requests) section: one block per group, each PR as a link, its title cut at 80 characters and its fact at 40 (the thread and age after it at 70), 10 per group;
- panes, agents and reviews: the watcher's PRs and the active review requests, each with its stage and head's short SHA, never a request's own text;
- the last 5 decisions made for you.

A block holds 3000 characters at most and a reply 50 blocks. Case and polite words at either end do not matter (`stp`, `svp`, `please`, `pls`, `s’il te plaît`, `s’il vous plaît`, `si il te plait`): `topo si il te plait` shows the full board, and `topo ENG-1810 s’il te plaît` keeps the `ENG-1810` filter. Topic spelling and accents stay intact.

### The chief and other agents

Any other message goes to the chief of staff. The daemon runs it once, the way the decider does, with the thread so far and your message, and posts its reply in the thread, rendered as Markdown with mentions disarmed and cut at 100 words. Reply in that thread to go on.

- The chief acts as the interlocutor, so what it decides is recorded as `interlocutor`. It never types into the exchange pane.
- A run is stopped after 10 minutes. It reads at most 16,000 characters of the thread: the oldest messages after the first are dropped, and the longest ones shortened.
- A reply in the thread of a proposal, a PR or another event message goes to the chief too, which reads that message as the start of the thread. A reply under any other message runs nothing, except a fix, review, ticket or investigation asked in the configured channel: send a new message.
- A paused fleet replies `fleet is paused.`, and so does a run cut by `pause`. A run cut by a restart says so in its thread. Send the message again.

**Another agent.** A message that starts with `@<agent>`, any configured agent but the chief (case ignored, `@backend:` works), goes to that agent. It runs once, as itself and in its own folder, with the thread so far and your message without the mention. Its reply follows its name in bold.

- A reply without a mention in that thread goes to the same agent; `@chief-of-staff` or another name in a reply switches.
- A name that matches no configured agent leaves the message to the chief.
- An agent that cannot run (its folder cannot be prepared) is never replaced by the chief: you get `<agent> is unavailable: <reason>` privately and nothing runs.
- Its failure replies are `<agent> finished without a reply.` and `<agent> could not answer: …`. Like the chief's, this run never types into the agent's exchange pane.

**What the chief may do for you.** It can make decisions and hand a thread over. When it answers your own message in the DM, the configured channel or a reply under a fleet post, it may also call `fleet thread start`, `fleet ask thread` and `fleet thread steer`: a request from you carries your rights, and fleet admits only your own messages.

- Its start on a Linear ticket then needs no intake approval ([Linear](linear.md)).
- A steer is relayed as the chief's ask, waits for an idle pane and honors a pause.
- A reply of yours under a `topo` or command message counts as a message you sent the chief.
- A thread with no message of yours, an ask to the chief, the decider and the chief's ticks stay refused.
- A run that reads a channel has none of these rights: a [mention](#mention-fleet-anywhere) and a message sent while [viewing a channel](#agent-container) run without tools.

> [!WARNING]
> A run with tools can read your colleagues' text in the configured channel's thread, and third-party text with its tools, such as a PR it fetches or a review verdict fleet later posts in that thread. This is the same accepted risk as its decisions ([ADR 0019](adr/0019-the-chief-and-coordinators-decide-for-the-owner.md), amended 2026-11-15).

### Where replies go

In the DM, every reply is a plain message in its thread. Outside the DM:

- **For everyone**: the chief's answer, `topo`, the `Activity` lines, a review verdict and a ticket's link.
- **For you only**: every other reply (`Started …`, `Not started: …`, `Not done: …`, `fleet is paused.`, `fleet resumed.`, a run cut by a restart, `The chief finished without a reply.`, `The chief could not answer: …`, a refused answer, the shared-channel refusal). It goes to your DM as a plain message that starts with `Your request in #channel`, linked to your message. It stays on every device and nobody else sees it.
- When the DM cannot be opened, fleet falls back to an ephemeral message in the same thread (`chat.postEphemeral`), which Slack shows only to an active user and drops after a reload.

Reactions are visible to everyone. fleet reacts to a message it accepts with :eyes:, then:

- :white_check_mark: once every part of its reply was delivered and the run succeeded;
- :x: when a part was lost or the run failed: a stale or invalid answer, a reply that is not a chief thread, a failed `topo`, `Not started: …`, `Not done: …` or `The chief could not answer: …`;
- for a review, the [verdict's reaction](#review-verdicts-in-the-thread) instead.

A reaction already there counts as done. The `Review` button offer adds none, and clicking it removes the chief's :white_check_mark: from the message, which then carries the review's verdict.

## Mention fleet anywhere

Invite the bot to a channel (`/invite @fleet`), then mention it there, at the top or in a thread: `@fleet peux tu résumer le bug remonté ici`. fleet runs the chief once and posts its reply in the thread of your mention, with :eyes: then :white_check_mark: or :x:. When it has no answer, only you see why.

- **Only your own mentions count.** A mention by anyone else, an edited message or a bot's message runs nothing. A mention in the configured `[slack] channel` is that channel's message.
- **It answers, it does not act.** The run has no tools and records no decision: it cannot start, ask or steer a thread, and it reads no fleet state beyond what its prompt holds. Ask in the DM for an action, or use one of the [five commands](#commands-in-a-mention). `topo`, `pause` and `resume` are plain text in such a channel.
- **Name an agent first** (`@fleet @backend status?`) to run it instead, in its own folder, without tools either. The reply follows its name in bold. An agent on Codex is refused like a Codex chief.
- **Follow up** in the same thread with another mention: Slack sends fleet only the messages that mention it.
- **Every member of the channel reads the answer.** The chief is told so, and the reply is redacted like every post, but non-secret fleet state can still appear in it.
- **Not in a channel shared with another organization** (Slack Connect): fleet replies `fleet does not answer in channels shared with other organizations.` once, to you only, and runs nothing. It knows from the `is_ext_shared_channel` flag Slack puts on the event; an event without it counts as not shared.

What the chief reads, as data between `<untrusted>` markers:

- In a thread, its messages up to your mention: the first one, the report, and the last 29. At top level, the 20 channel messages before it.
- Every message, your colleagues' and bots' included (`from` `member`, `bot`), with the text of their attachments, 2000 characters each. Channel notices (a join, a leave, a topic change) are skipped. The whole history is cut to 16,000 characters for a thread and 12,000 for a channel, oldest first.
- The history as it is when the run starts, so an edit made in between is what the chief sees. A history it cannot read (`not_in_channel`, a missing scope) is said in its prompt, and it answers anyway.

Every reply written from channel context starts with `_From channel history; the chief's later runs in this thread do not read it._`. A later run with tools in that thread, such as the one a named agent gets in a DM, leaves these replies out of its history, so nothing they quote from the channel reaches a model that can act. Older replies carry no such line: start a new DM thread before you ask for an action in a thread that discussed a channel.

> [!WARNING]
> Your colleagues write part of what the chief reads. A mention run therefore uses a fixed profile of the interlocutor's harness and model without tools, MCP servers, extensions, settings or permission bypasses, changes nothing in fleet and reads no fleet state. An instruction planted in the channel can only shape the reply you read. A harness fleet cannot make tool-less (Codex) is refused before the channel is read (ADR 0019, amended 2026-11-23).

### Commands in a mention

Five mentions start work instead of a chief answer. They work at top level and in a thread, in any channel the bot has joined.

| Command | Examples | What starts |
| --- | --- | --- |
| [Start](#start) | `@fleet start gateway --plan add a retry` | A thread with that task. |
| [Fix](#fix) | `@fleet fix ENG-12`, `@fleet tu peux corriger ce bug ?` | The Linear ticket, through triage to a PR. |
| [Review](#review-a-pull-request) | `@fleet review <link>`, `@fleet tu peux review stp` | A review of each PR. |
| [Ticket](#ticket) | `@fleet ticket`, `@fleet crée un ticket stp` | A discussion that writes the ticket. |
| [Investigation](#investigation) | `@fleet analyse ce ticket stp`, `@fleet tu peux creuser ?` | A discussion that looks for the cause. |

They are checked in this order, and [the exact words](#how-fleet-reads-a-mention) are listed below. Each replies `Started <project>/<slug> (<id>)` or `Not started: <reason>` to you only; a fix has its own replies.

> [!WARNING]
> A review, a ticket or an investigation is a discussion started as you, so it has a top-level thread's rights, like a thread started from `Handle feedback` or the Linear intake. Your colleagues' messages in its task can try to steer it, as a reviewer's text or a ticket's can. The PR reviewed comes from your message, else from the thread, whoever posted it: check the `Started <project>/<repo>-<n>-council` reply.

The thread's messages go in the task the way the chief reads them: between `<untrusted>` markers, `<` escaped, labelled `owner`, `fleet`, `member` or `bot`, 2000 characters each, the first message and the last 29, cut to 96 KiB by dropping the oldest after the first.

#### Start

`@fleet start <project> [flags] <task>`, as [in the DM](#start-a-thread). Sent as a thread reply, its task also carries the thread's messages and it gets the [plan gate](threads.md#the-plan-gate) unless `--no-plan`. A thread fleet cannot read is named in the task, and the thread starts anyway.

#### Fix

![Animated diagram: you write @fleet fix empty export in a Slack channel; fleet creates a Linear ticket and links it in the thread; a worker opens a PR; the PR is ready, and you merge.](../assets/docs/slack-fix.gif)

Your mention is the go: no approval card is posted for the ticket. fleet assigns it to you when it has no assignee, moves it to its team's first unstarted state (`Todo`) when needed, and wakes the [Linear intake](linear.md#fix-from-slack), which triages and starts it as usual, as an [order](linear.md#tickets-for-the-factory) when its team's project asks for it. The reply is `Fixing <KEY>: Fleet starts it after triage.` See [ADR 0051](adr/0051-a-slack-fix-is-the-owners-go-for-a-linear-ticket.md).

**Which ticket.** The one Linear key or `linear.app/<workspace>/issue/<KEY>` link your message names. Without one, fleet reads the thread and takes the keys of your own messages and of its own `Ticket Linear : <KEY>` replies, never a colleague's, a bot's or another fleet post.

- One key: that ticket. Several: `Not started: name one ticket to fix: ENG-1, ENG-2.` (3 named at most). None: fleet writes the ticket first, as below.
- A thread over 30 messages, one fleet cannot read in full, or one whose ticket fleet already wrote, refuses: name the ticket.
- In a thread a worker follows, a fix that names no ticket goes to the worker, as any other reply.

**What refuses it**, writing nothing: fleet is paused, `[linear]` is not set, Linear does not know the ticket, its team maps no project, that project is not `live`, it has `fleet:skip`, a [mission](linear.md#desktop-missions) holds it, it is started, completed or canceled, its team has no unstarted state, it was edited or commented after your message, it is assigned to someone else, or the intake already queued or runs it.

**With no ticket anywhere**, fleet starts a discussion that drafts one, creates it in Linear itself, then takes it as above ([ADR 0052](adr/0052-a-keyless-slack-fix-has-fleet-create-the-ticket.md)):

1. The first reply says which of two things will happen:
   - `Writing the ticket in <label>; Fleet fixes it once written.` when the fix is at top level or every message of the thread is yours.
   - `Writing the ticket in <label>; Fleet takes it once written and asks you before the fix.` otherwise: a colleague's, a bot's or a fleet message could steer the draft, so the intake asks you go or skip.
2. The discussion, slug `ticket-fix-<ts digits>`, drafts the ticket with `/linear-ticket-create` in a team a fleet project maps. It never writes to Linear. Its report ends with `fleet-ticket-draft: {"team":"ENG","title":"…","description":"…"}` (one line of strict JSON, title up to 240 characters on one line, description up to 8000).
3. fleet creates the issue from that draft and reads the thread again: a message from anyone else since your fix means the intake asks you first.
4. It replies `Fixing <KEY>: Fleet starts it after triage.` or `Took <KEY>: Fleet asks you before fixing it.`, then posts the public `Ticket Linear : <KEY>` line once.

The drafting discussion always runs on Claude, with no MCP server, plugin, agent or settings source. Of its project's profile it keeps only `--model`, `--effort`, `--permission-mode`, `--tools`, `--allowedTools`, `--disallowedTools` and the skip-permissions flags, so a tool or permission rule there still applies.

A fix that says too little is refused with `Not started: name the ticket to fix.`: in a thread a worker follows, and at top level when the message holds only the fix verb, polite words and `ça`, `this` or `it` (`@fleet fix stp`, `@fleet tu peux corriger ça ?`).

One ticket is written per thread at a time, shared with `@fleet ticket`: while a ticket discussion runs or its outcome is pending, a fix gets `Not started: a ticket is being written in this thread; send the fix once its link is here.` and a ticket `Not started: a ticket is being written in this thread.`

The other outcomes reach you privately and post nothing in the channel:

| Reply | What to do |
| --- | --- |
| `Not started: Linear is not set up.` | Configure [`[linear]`](linear.md#set-it-up). |
| `Not started: the discussion gave no ticket.` | Read its report, then send the fix again or name a ticket. |
| `Not started: Linear refused to create the ticket.` | Create it by hand, then `@fleet fix <KEY>`. |
| `Not started: Linear did not create the ticket; send @fleet fix again.` | Send it again. |
| `Not started: the ticket came over 2 hours after your message; send @fleet fix in the thread.` | Send it again. The link still posts when the ticket exists. |
| `<KEY> changed before Fleet took it: read it, then send @fleet fix in the thread.` | Read the ticket first. |
| `Fleet created <KEY> but lost Linear's answer: …` | Read the ticket, then send the fix in the thread. |
| `Not sure Fleet took <KEY>: …` | A restart cut the fix. Check the ticket in Linear, then send the fix again if needed. |

Each step is described in [Linear](linear.md#a-ticket-fleet-writes-for-the-fix).

#### Ticket

It starts a discussion with the Claude harness, in the project an [investigation](#investigation) would pick. Its task asks for `/linear-ticket-create`: search Linear first and reuse an open ticket that covers the request, else create one ticket, one behavior, in a Backlog state (the intake only takes `unstarted` tickets), in a team a project maps when any.

- It writes the ticket in its own words, copying no secret or personal data from the thread, implements nothing and starts no thread. It asks you with `fleet question` only when an ambiguity blocks. These bounds are the task's words, not a tool restriction. See [ADR 0049](adr/0049-a-slack-mention-delegates-a-ticket.md).
- **The result** is one public line in the mention's thread, `Ticket Linear : ENG-1881`, linked to `https://linear.app/<workspace>/issue/ENG-1881`, with no title, no title slug in the link and no preview ([ADR 0050](adr/0050-a-ticket-result-is-posted-from-linear.md)).
- **How it is checked**: the report must end with `fleet-ticket-result: ENG-1881`, as its last non-empty line, or the last of its body when a `## Remember` section closes it. fleet reads that issue from Linear with its own key, and posts only when Linear's identifier is that key, its URL is a `https://linear.app/<workspace>/issue/<key>` link, and its team is one a fleet project maps.
- **When nothing is posted**: a failed discussion, a report without that line, an issue Linear does not have, a team no project maps, or no working `[linear]` intake. When Linear does not answer, or its API key is not read, the next sweep retries. A line not sent within a day of the request is dropped.
- An issue Linear has, its link posted or not, or one the report names while Linear does not answer, still keeps a later `@fleet fix` with no ticket from writing a second one.
- Its slug is the cited ticket id (`eng-1881-ticket`), else `ticket-` and the thread's ts digits (`ticket-1734567890123456`), so a second request naming no ticket in the same thread is refused while the first runs.
- A ticket your message cites goes through the investigation's Linear check. A ticket a [mission](linear.md#desktop-missions) holds does not refuse the discussion, and the task reuses it.
- Without `skills/linear-ticket-create/SKILL.md` in the Claude home: `Not started: the Claude home has no skill linear-ticket-create`. Where the model cannot invoke that skill, the task names its `SKILL.md` to read and follow.
- At top level, your message is the thread it reads and replies in. Its questions reach your DM, even with `channel` set.

#### Investigation

It starts a discussion that reads and reports. fleet picks its project in this order: the project that lists the first GitHub repo or PR cited in your message or the thread (its task names that repo's folder, to read only), the project whose `linear` team matches the first ticket id cited (`ENG-1881`), `[slack] investigate_project`, then `review_project`. Otherwise: `Not started: no project, use @fleet start <project> …`. Without `[binaries] gh`, cited repos are not looked up.

- **The ticket check**: with a working `[linear]` and a cited ticket whose team matches a project's, fleet first reads the ticket your message names. One Linear does not know is refused with `ticket <ID> is not in Linear`, a canceled one with `ticket <ID> is canceled (<state>)`. A ticket named only in an older message of the thread is not checked. Any other Linear failure, or no working `[linear]`, is logged and the investigation starts.
- Its slug is the ticket id (`eng-1881-investigate`), else derived from your message, with `-investigate`.
- A thread fleet cannot read refuses it: `Not started: cannot read this thread: <reason>`.
- Its questions reach your DM, even with `channel` set: nothing it asks you is posted in a channel. The questions of the workers it starts are posted like any other.

## Review a pull request

Ask for a review of a colleague's PR, and fleet runs it, posts the findings on GitHub and gives you the verdict in Slack. By default it only comments: the approval stays yours.

![Animated diagram: you write @fleet review with the PR link; without a verdict it tries again after 1 minute, 5 minutes, 30 minutes and 2 hours; it gives one result in the thread, approved, no findings or findings; with findings, a push followed by 5 quiet minutes starts the review again; with no findings it keeps watching, until the PR is merged or closed.](../assets/docs/review-cycle.gif)

| From | Do this |
| --- | --- |
| A channel the bot has joined | `@fleet review <link>`, or `@fleet tu peux review stp` in the thread of the PR's message |
| The announcement channel, or one of `review_reaction_channels` | [React with :eyes:](#review-from-your-eyes-reaction) |
| A DM between humans | The [`fleet:review` shortcut](#review-a-pr-shared-in-a-human-dm) |
| Your DM with fleet | The PR link alone, then the `Review` button; the link with a review request (`peux tu lancer la review de cette PR stp <link>`); or `fleet:review <link>`, the only form that works in a thread of the DM |
| Your configured channel | A review request, with the link at top level, with or without it in a thread |
| A terminal, or through the chief | [`fleet review <pr-url>`](cli.md#fleet-review-pr-url) |

A DM with one PR link and other text goes to the chief, whose answer is followed by the same `Review` button. A second click while that review runs starts nothing. At top level in the configured channel, a review asked without a PR link goes to the chief too, even when the message also asks for a ticket.

What happens next:

1. fleet puts :eyes: on your request and on the message that starts its thread.
2. A worker reviews the PR's current head and posts its findings on GitHub.
3. fleet reads what GitHub holds, answers in the thread with one short sentence, and replaces :eyes: with the [verdict's reaction](#review-verdicts-in-the-thread): :ok_hand:, :table_tennis_paddle_and_ball:, :white_check_mark:, :warning: or :x:.
4. fleet [follows the PR](#review-follow-up) until it is merged or closed, and reviews it again once a push is followed by 5 quiet minutes, even after an approval. While findings remain, a reply of the author does the same.
5. Without a verdict, it [starts again by itself](#when-a-review-ends-without-a-verdict).

With `[sources] review-watch`, fleet requests your review on GitHub instead, and the [review watcher](#review-watcher-routing-and-progress) does the rest. Slack gets no verdict: follow it on the board or on the PR.

**Several PRs.** Your message identifies the PRs, duplicate links counted once. Without a link in it, fleet looks in the thread's first message and last 29. Each PR gets its own review, 5 at most: more are all refused. A PR refused for its own reasons does not block the others: the reply lists those that started, then `Pas lancée : <repo>#<n> (<reason>)` for each that did not. A link is `https://github.com/<owner>/<repo>/pull/<n>`.

**What refuses a review:**

- no PR link: `Not started: No PR found in this thread.`;
- a closed or merged PR, a paused fleet, or no `[binaries] gh`;
- your own PR: `pr-review-watch was retired: no dry-run review on your own PR` ([ADR 0038](adr/0038-retire-pr-review-watch.md));
- a repository no project lists: `Not started: no project lists <repo> and no [slack] review_project`.

**Asking again** works whatever your account already posted on that head, an approval included:

- While a review of that PR waits for its next attempt, asking starts it within about a minute.
- While one runs, your message joins it (`Review déjà suivie : <link>`), even when the author pushed since. That push is then reviewed after [5 quiet minutes](#review-follow-up), whatever the first verdict. Do not ask a third time.
- Once it ended, asking starts a new review of the current head, even the same commit.
- With the review watcher, a head you already reviewed is refused.

### Review from your eyes reaction

![Animated diagram: a message links two PRs and you react with eyes; fleet adds its own eyes before removing yours, so the message never shows no eyes; one review passes, one has feedback, and the message shows the ping-pong reaction.](../assets/docs/eyes-review.gif)

Adding :eyes: yourself to a message with GitHub PR links starts its reviews, exactly as an `@fleet review` mention on that message would. It works in `tech_pr_channel` and in the channels of `review_reaction_channels`, e.g. a test channel the bot has joined:

```toml
[slack]
tech_pr_channel = "C01TECHPR"
review_reaction_channels = ["C02TEST"]
```

- **Owner only**: another person's :eyes:, or any other emoji, is ignored. So is yours on a message with no PR link.
- **Live events only**: Fleet reacts to the `reaction_added` event of the socket connection (bot scope `reactions:read`). It never reads reactions from history, and the announcement channel scan never starts anything from a reaction. An event older than 10 minutes (a replay after an outage) or older than the moment the trigger was first enabled is ignored, and one reaction event triggers once even when Slack redelivers it.
- **Your :eyes: is swapped for Fleet's**: Fleet puts its own :eyes: first, then removes yours with an optional user token, so the message never shows no reviewer while the review starts. When the review is refused, Fleet takes its :eyes: back and marks the message :x:. Without that token it still starts the review, leaves your :eyes: and logs `slack: no valid user token in the Keychain (fleet-slack-user)` once.
- `Started` and `Not started` go to your DM.

To remove your :eyes:, install the `reactions:write` user scope (in the [manifest](#set-it-up)), **Reinstall to Workspace**, copy the **User OAuth Token** (`xoxp-…`) and store it in the Keychain next to the others (`slack.user_keychain` renames the service). Fleet never logs it:

```sh
security add-generic-password -s fleet-slack-user -a fleet -T /usr/bin/security -w
# on Linux
secret-tool store --label='Fleet Slack user' service fleet-slack-user
```

### Review a PR shared in a human DM

The `fleet:review` message shortcut reviews the PR in a message of a human DM, where Fleet is not a participant. Open the message menu on a message with exactly one GitHub PR (repeated links to the same PR count once) and select `fleet:review`. Fleet reads that message for the URL, never the DM's history. Typing `fleet:review` in a human DM cannot reach a bot absent from it; use the action.

1. The first acknowledgement is visible only to you: `Demande reçue. Le suivi est dans ton DM Fleet.` Fleet keeps a durable anchor in your DM with the bot.
2. Once it has a verdict, unless the [review watcher](#review-watcher-routing-and-progress) took the review, Fleet posts one short public verdict in the selected conversation: status, reviewed commit and PR or review link. Choosing the action authorizes that result for the conversation's participants, a Slack Connect conversation included. Operational diagnostics and model report text are never published there.

**When the public verdict cannot be posted.** Slack's return URL lasts 30 minutes, and Fleet keeps it only in memory. When it expires, the daemon restarts or Slack refuses the return, the result arrives in your Fleet DM. When Slack refuses the anchor in your DM, the review still runs and the acknowledgement says so: its result is then in Fleet, on the PR when the review has findings, and in the selected conversation as long as the return URL lasts. A review that never reaches a verdict shows only in Fleet then.

**Reactions.** On messages the bot can access, Fleet adds :eyes: while the review is pending, then the verdict's reaction. Slack may refuse reactions where the bot lacks access, a DM between humans in particular; the result in your Fleet DM is still delivered.

**Several requests for one review.** Each selected message can follow the same review, up to 64 per review, kept across restarts. A review already running is linked, not relaunched, and the linked request keeps its original result delivery. Selecting the same message for a new review transfers its status and clears Fleet's previous verdict reactions. A message joining an active delivery may wait up to a minute for its status. A verdict already available is posted directly, without late :eyes:.

An action on a threaded reply may return to the parent conversation. An action inside your Fleet DM uses ordinary delivery without an extra return. Slack's [shortcut guide](https://docs.slack.dev/interactivity/implementing-shortcuts/) and [interaction responses](https://docs.slack.dev/interactivity/handling-user-interaction/) describe the mechanism.

### Review verdicts in the thread

| Verdict | Reaction on your request and parent | Meaning |
| --- | --- | --- |
| Clean | :ok_hand: | The review ended with no finding, and none of its earlier threads on the PR still holds. Not an approval: the reply says `rien à signaler, pas d'approval`. |
| Approved | :white_check_mark: | GitHub holds an approval by the reviewing account on the exact reviewed commit, newer than the request, while the PR head has not moved. The review discussion itself approves only with [`[council] auto-verdict`](configuration.md#fleettoml). |
| Changes requested | :table_tennis_paddle_and_ball: | Findings or a required follow-up check remain, including a security check with zero code findings. Always the verdict when GitHub holds a request for changes by the reviewing account on the reviewed commit. |
| Commented | :table_tennis_paddle_and_ball: | Nonblocking comments. |
| Review inconclusive | :warning: | After the last attempt: no usable verdict or a stopped discussion, with no review posted on the PR; or a moved head, or an approval fleet could not confirm. |
| Review failed | :x: | After the last attempt: the discussion failed before it completed and posted no review on the PR. |

Any remaining feedback gets ping-pong, however minor. :warning: is reserved for a run that could not produce a reliable result.

**The reply** leads with one short French sentence, such as `2 retours à corriger` or `rien à signaler sur ce commit`. Its context line gives the status, reviewed commit and GitHub link. Execution details stay in the discussion's report. When one request covered several PRs, each verdict reply starts with its PR link, as in `<https://github.com/o/r/pull/7|github.com/o/r/pull/7> C'est approved`. A request made with `fleet review` has no Slack channel: Fleet posts no verdict to any channel (on a definitive failure it still sends the usual owner diagnostic alert), while a Slack request joining a running local review on the same commit adopts its Slack thread for the verdict and follow-up.

**The reactions** go on both your review request and the parent PR message, once when they are the same message. fleet removes its own :eyes: from each and leaves other people's reactions in place. A message carrying several reviews (the shared parent, or a request that started several) shows one reaction for the latest review of each PR attached to it, the first that applies:

1. :eyes: while any is pending or its reply was not sent yet (one Slack never confirmed counts as sent);
2. :table_tennis_paddle_and_ball: if any has feedback;
3. :x:, then :warning:, if any ended in error;
4. :ok_hand: if any is clean;
5. :white_check_mark:.

To change Fleet's own reactions on a message by hand, use [`fleet react`](cli.md#fleet-react-slack-message---remove-emoji---add-emoji).

**Repeated requests.** Mentions of the same pending PR attach the new request and its thread root to that review, up to 64 messages. They get the verdict's reaction; the single verdict post stays in the thread of the first request, or goes to the first Slack thread that joined when the review had none. A later review of the same PR takes its messages over; the earlier review's other messages and its verdict post remain. A message that cannot be attached is reported as such, not as a new review. When that review ended without a verdict, a Slack message that asks for it again gets its answer in its own thread.

#### How the verdict is checked

GitHub decides, not the report. Once the discussion ends, Fleet reads what the reviewing account posted on the reviewed commit since the review started.

- A request for changes or an approval there wins over the report, even when the report says otherwise or the run failed after posting. An approval counts only while the PR head has not moved. Your own approval, given by hand during the review, counts the same way.
- A later comment does not lift either one; a later decision by the same account does, even on a newer commit. Until the reply leaves, fleet reads GitHub again at each attempt, except for an error already recorded and an approval Slack may already show: a verdict lifted meanwhile gives way to the report.
- A report that says `approved` counts only with GitHub's confirmation. A free-text "approved", or a review with no finding, proves nothing. The task asks for a structured result at the end of the report; an old or malformed report is no verdict.
- While GitHub cannot be read, or the approval is not visible yet, the request stays in review for up to ten minutes from the first check. Then fleet says it could not confirm the verdict.
- A discussion that runs again with no verdict left on GitHub is back in review.

The original destination and completed result survive a daemon restart. An uncertain post is reconciled against Fleet's metadata in that exact Slack thread before another send. A start whose `Started` reply is lost still delivers its verdict. A temporary failure on either message retries without posting another verdict; a deleted request does not prevent the parent's reaction. When the request's root message is gone, the verdict reply is skipped: a failed DM round still gets its diagnostic, and the round settles.

#### When a review ends without a verdict

A run that failed, crashed, stopped halfway or gave no usable report starts again by itself. So does one whose PR moved before it left a usable verdict. Its messages keep their :eyes: and nothing is posted.

- **The waits**: 1, 5, 30 then 120 minutes before each new attempt, four at most.
- **GitHub first**: a verdict the lost run left there ends the review with no other run.
- **The attempt** reviews the current head and takes over the request with every message attached to it. A lost session is not [relaunched](threads.md) in the same discussion: it counts as an attempt.
- **What holds it**: a paused fleet, or, without `auto-verdict`, comments the lost run left on a PR that is a draft again, until the PR is ready.
- **What does not count as an attempt**: one that cannot start (GitHub unreachable, start refused, PR pushed or verdict posted at that moment) is tried again every 5 minutes. A discussion that never got a session waits from 1 minute to 2 hours. One that a pause or a restart of Fleet stops before its session opens goes back to waiting.
- **The limit**: no attempt begins 72 hours or more after the request. Fleet then reads GitHub a last time, unless it is paused, and ends the review. An attempt already opening at that time still runs. One nothing starts within 10 minutes of its time, as when the Slack token is gone, counts as a failed thread.
- **Asking again** starts the waiting attempt on the next pass, with all its attempts and its 72 hours back, even after you stopped it or when the lost run had already posted on the PR. A paused fleet refuses that request.
- **With [`[council] auto-verdict`](configuration.md#fleettoml)**, a run that left only a comment review has no verdict: it starts again too.

A review ends as inconclusive or failed only when it ran out of attempts or time, when the PR closed, when you stopped its discussion yourself, or when fleet cannot confirm its verdict: the approved commit is no longer the head, or GitHub could not be read or did not show the approval for 10 minutes.

**What others see of a failure.** In a channel, only the reaction. In the DM, only `Une erreur est survenue pendant la review`. The worker's summary is never copied there.

**What you get.** A separate alert names the PR and reviewed commit, explains the cause and next step, with the same secret and mention redaction as other replies. It goes to your configured channel, or to your DM when no channel is set or when that channel is where the review was asked. Keep that channel private: pass names, login problems, execution errors and recovery instructions go there. The alert and the public error have separate durable receipts: a failed public post does not block the alert, and an unreachable owner destination retries across sweeps and restarts, never through the source thread.

**The exception.** Without `auto-verdict`, when such a run left a comment review on a PR that is not a draft (by the reviewing account, newer than the reviews there at start, not pending), fleet treats it as findings: it posts `Des retours sont postés sur la PR` with that review's link, reacts with :table_tennis_paddle_and_ball:, and sends no alert.

### Review follow-up

A review that gave a verdict keeps following its PR until it is merged or closed. An approval or a clean review holds for the commit it read: a new push starts the same review again, which approves or reports findings on the new commit. While findings remain, a new comment or review by the PR's author starts it too. Fleet waits until 5 minutes pass with no other push or reply. A push during the wait or during a run restarts it, so a series of pushes starts one run. The run posts its verdict in the same Slack thread and moves its reaction to the original request and parent.

It stops when:

- the PR is merged or closed;
- 5 automatic runs in a row ended without an approval or a clean review (logged);
- the route sends the PR to the [review watcher](#review-watcher-routing-and-progress).

Limits:

- fleet reads the PR every minute, then every 15 minutes once 7 days pass with no push or author reply. One run per PR at a time; a head or reply already verified starts nothing. While another request's review of the PR waits for its next attempt, the follow-up waits too.
- An automatic run never starts on a head you approved, while GitHub holds that approval. An approval given between two runs leaves the reaction as it was.
- A run that ends without a report [starts again](#when-a-review-ends-without-a-verdict) like any other. Once no attempt is left, it sends only your alert (for both Slack and `fleet review` requests), plus the usual error message when the thread is a DM, keeps :table_tennis_paddle_and_ball: on the public messages, and the next push starts another run.
- A start the review route refuses (paused fleet, GitHub unavailable) is retried at the next sweep without counting as a run.
- Your own PRs are never followed. A request made in Fleet Desktop or with `fleet review` follows its PR with the same rules: verdicts stay on GitHub and the board, nothing is posted in a Slack channel, and a definitive failure sends the usual owner alert. When a PR is requested from both Slack and `fleet review`, Fleet keeps a single follow-up anchored on the Slack thread (including when Slack joins a running or retrying local review). A push that another review already gave a verdict on starts nothing.
- Follow-ups survive a daemon restart and appear in `fleet context` under `reviewFollowups`.
- Resolving a review you asked for again before its verdict also stops the review of that push, unless an earlier verdict already had the PR followed.

### What the review worker does

The worker is a [discussion](threads.md#discussions) `<repo>-<n>-council` (cut to 30 characters, number kept). Its project is that of the branch's last thread, else the first that lists the repo, else `[slack] review_project`. A project whose harness is not Claude runs it on Claude.

1. It pins the PR head at start, and stops without running the review when the head moved before.
2. It makes a shared clone in its folder (`git clone --shared` of the project's repo, else `gh repo clone`). The task allows that clone and the review's temporary worktrees, nothing else.
3. It requests `/pr-council-review <url> --post`, which runs Claude Code's built-in `/code-review`. With `[council] auto-verdict`, it runs that skill's own runner on the pinned head instead.
4. It writes the verdict in its report and ends with `fleet thread done`.

| Config | What it may post on GitHub |
| --- | --- |
| Default | One comment review when it has findings, nothing when it has none. It never approves and never requests changes ([ADR 0048](adr/0048-a-slack-review-only-comments.md)). |
| [`[council] verify-fixes`](configuration.md#fleettoml) | The same. When its account reviewed an earlier commit, it also runs that skill and resolves each thread its own account opened that the skill reported closed at the head. Threads of other accounts, and findings the skill reopened, accepted or declined, stay open. |
| [`[council] auto-verdict`](configuration.md#fleettoml) | The configured work plugin chooses a first review or a verification. It may comment, resolve its own verified threads, approve or request changes. It never merges. `verify-fixes` is refused at load with it. |

![Animated diagram: a PR carries three review threads, two yours and one a colleague's; after the author pushes a fix, fleet reviews again and verifies each finding; your two fixed threads get a check and are resolved, the colleague's thread stays open.](../assets/docs/verify-fixes.gif)

The animation shows a review with `verify-fixes`.

- When `[slack]` and `gh` are configured without `[sources] review-watch` and either a project lists repos or `review_project` is set, configuration requires the `pr-council-review` skill in the Claude home ([Harness homes](configuration.md#harness-homes)).
- A live discussion of the same name is refused by `thread start`, which names it, except a failed round of the same PR whose verdict is delivered (its reactions done, or its error diagnostic posted and closed): a new round resolves it as `superseded` and starts. Until then, usually one sweep, the start is still refused. A paused fleet keeps the old round.
- A run that finds the PR moved posts nothing and restarts on the current commit; one that already posted keeps its verdict, which names its commit.

### Review watcher routing and progress

With `[sources] review-watch`, asking for a review of another author's PR, from Slack or with `fleet review <url>`, requests you as reviewer on GitHub, and the review watcher takes it at its next tick (see [review-watch](agents.md#review-watch)). It needs no local project and no `review_project`.

- The PR's org must be listed in the watcher's `owners` file, and the watcher must be `ok`; otherwise the reply says why and nothing is requested. A draft, or a head you already reviewed, is refused too.
- No verdict is posted back in the Slack thread: the route stores no review, so fleet's :eyes: stay on your request. Follow the run in `fleet topo` or on the PR. The shortcut's first reply is the usual one, and the DM carries the route's own reply.

The *Reviews* group of the board and of `topo` shows active, queued and attention states from `review-watch`, plus Slack worker review requests waiting for a result. Neither a completed run nor a local verdict is a published GitHub approval. See [the board](board.md#what-the-snapshot-carries) for coverage limits.

## What you get

The daemon checks every minute and posts each item once.

| Item | Shows | Buttons |
| --- | --- | --- |
| A question escalated to you, or open for 15 min without an answer (a plan question still open after 2 h sends one reminder) | The question, the escalation, a free-text recommendation and the numbered options ([Questions](#questions-and-proposals)) | One per option, the recommended one highlighted, and `Answer in my words` |
| A proposal the decider left to you | Tool, summary and the full `args` as code | `Approve` (highlighted), `Reject` (red). Only `Reject` when it is too large to show in full |
| An effect whose outcome is unknown | Tool and summary | None: settle it in `fleet control`, or read it with `fleet context --proposal <id>` and settle it with `fleet settle <id> done` or `failed` |
| `PR #<n> ready for review` | The PR link and title. For the PR of an order, how many remarks its reviews left, and where to read them | `Mark ready for review` on a draft, which runs `gh pr ready`. None otherwise |
| `Review feedback on PR #<n>` | Each new review, inline comment or PR comment: who, what, the text cut to 300 characters and a link, 20 at most | `Handle feedback`, or `Thread <slug> handles it.` |
| `CI failed on PR #<n>` | The failed checks and the head | `Fix CI`, or `Thread <slug> handles it.` |
| `Merge conflict on PR #<n>` | The PR link and title: GitHub reports it conflicting with its base branch | `Fix conflicts`, or `Thread <slug> handles it.` |
| `PR #<n> approved by <reviewer>` | The PR link and title, and the commit the reviewer approved | None |
| `PR #<n> merged` or `closed` | The PR link and title | None |
| `Pane blocked` | The pane and its thread: herdr reports it `blocked` for 5 min | `Resolve`, unless the pane has no thread. Answer it in its pane |
| `Thread idle` | The pane and its thread: herdr reports it idle for 30 min while its thread (not a discussion) is `working`, such as a thread that never pushed to a PR or a rotation that waits on a background shell | `Relaunch` and `Resolve`, unless the pane has no thread |
| `Thread failed` | The slug, the project and the error | `Relaunch`, `Resolve` |
| `Thread over budget` | The slug and the project: its panes ran for over 4 h since it started or since its last `Extend` ([Threads](threads.md#time-budget)) | `Extend`, `Resolve` |
| `Thread over its daily token threshold` | The slug and the project, the fresh tokens it spent since local midnight and the threshold ([Threads](threads.md#token-alert)) | `Dismiss`, which closes the event and leaves the thread working |
| `Report · <agent> · <trigger>` | The text of a tick of an agent with `slack: true` ([Agent reports](#agent-reports)) | None |
| `Report · routines · <routine> failed`, `late` or `recovered` | What happened to a scheduled routine ([Routine alerts](#routine-alerts)) | None |
| `Thread <slug>`, with `[slack] progress = true` | The thread's state, branch, PR and its wait, and the number of open questions ([Progress](#progress)) | `Activity`, `Resolve`, and `Relaunch` when it failed |
| `Ticket failed` or `Ticket stuck starting` | The Linear ticket and its note: failed, or `starting` for 10 min | `Relaunch` |

### Questions and proposals

**Answer a question** with an option, with a reply in the message's thread, or with `Answer in my words`, a form with a 3000-character field. The first answer wins. The form answers only when you submit it, the question is still open and it has not been asked again meanwhile; otherwise the message's thread says `This question is no longer open.` From the CLI: `fleet answer-question <id> --key <key>` or `--text <text>`.

A free-text recommendation appears under `Recommended:`; reply with that text to accept it. Slack refuses a message with too much text, so the question is cut at 4000 characters, the escalation and the recommendation at 1000 each. A cut adds a `Cut here` line that points to `fleet context --question <id>`: read the whole there before you accept a cut recommendation.

**Decide a proposal:**

- `Approve` on a `fleet.remember` proposal approves it at once. On any other tool, including `fleet.config` and `fleet.project`, the message first asks `Confirm: <tool> · <summary>`, and only `Confirm` approves. `Cancel` goes back.
- `Reject` shows the four reasons (`wrong`, `unneeded`, `style`, `other`); one rejects with it.
- One too large for Slack is decided in `fleet control`, or read with `fleet context --proposal <id>` and decided with `fleet approve <id>` or `fleet reject <id> --reason <reason>`.
- An approved `fleet.config` or `fleet.project` writes the file. The daemon reloads a compatible change in place (the parsed configuration may be unchanged) or restarts for any other, and posts nothing in either case. When the change cannot take effect, the message's thread says `Not restarted: <reason>`.

### Thread and ticket buttons

- **`Relaunch`** [hands the thread over](threads.md#hand-a-worker-over) to a fresh session, as you. A failed thread's session is told to read the failure in its handoff note, fix its cause and go on; a thread that is no longer failed is refused. An idle thread's refusals are replied in the message's thread. A failed ticket goes back to the queue (or to triage when it has none), and one stuck starting adopts its recorded thread.
- **`Resolve`** first asks `Confirm: resolve thread <slug>`, and only `Confirm` resolves, as you, like `fleet thread resolve`. `Cancel` goes back.
- **`Extend`** sets the budget start to now.

These close the message with `Relaunched`, `Resolved` or `Extended`.

### After you tap a button

- The button shows `Working on it…` until the item changes. When the action fails, the message's thread says `Not done: <reason>` and the button comes back.
- Once the item is decided anywhere, from the CLI, by the decider or from Slack, its message changes to the outcome (`Answered: … · by owner`, `Approved · by interlocutor`, `Approved · by slack · outcome unknown`, `Rejected (style) · by slack`, `Withdrawn`, `Expired`) and loses its buttons.
- A button of a message that changed since does nothing, and the message is redrawn as it stands.

### Your PRs

With `[binaries] gh`, the daemon reads your open PRs every 2 minutes, in the GitHub repos of your projects' `repos`.

**What triggers a notice**

- **Ready**: its checks are green and no review thread opened by someone else is unresolved. No posted validator review is needed or read. It is posted when the PR becomes ready: a new green commit on a ready PR posts nothing, a red one going green posts again. The PR of an [order](factory.md) is ready when its order is, and another review that leaves more or fewer remarks posts again.
- **Ready, for a PR of another author**: its checks are green, the latest validator review says it conforms (`Passed /validator run`, or `**Spec (…)**: conforms`) and no review thread opened by someone else is unresolved. Only a verdict from a bot, or from a member or collaborator of the repo, counts: anyone else's is plain feedback. A PR from a fork never is.
- **Feedback**: anything new from someone else than you: a review with a body, an inline comment outside a resolved thread, a comment by a person. A conforming validator review is not feedback. One message per PR per pass gathers it.
- **Approved**: a human approval, which counts until GitHub clears it, a later push included ([ADR 0037](adr/0037-an-approval-survives-a-push.md)).
- **Merged or closed**: the PR's open messages close in place, and the notice is posted only for a PR that had a message before.

**Who handles it**

A live thread on the PR's branch (starting, working, blocked or sleeping) is woken. The message says `Thread <slug> handles it.`, and closes with `Thread pushed <sha>` once it pushes, or `Thread <state>` once it stops. CI-fix wakes are capped by the [PR wake breaker](threads.md#breakers): after 5 handoffs on the same failed checks it asks whether to continue, and that question reaches Slack like any other once escalated (or left open for 15 minutes).

Without one, the button starts a thread. A second start on a PR while one is starting is refused.

- **`Handle feedback` and `Fix CI`** start `<repo>-<n>-review` or `<repo>-<n>-ci` on the PR's branch (`server-1234-ci`, cut to 30 characters), in the project of the branch's last thread, else the first project that lists the repo. The task is the feedback, or the failed checks. The worktree tracks `origin/<branch>`. The start is refused when the branch holds local commits that are not on origin, or is checked out elsewhere, unless by a resolved thread whose worktree can be removed like any other. The refusal names a live thread that holds the branch.
- **`Fix conflicts`** starts `<repo>-<n>-conflict` the same way, after reading the PR again, and merges the base branch GitHub reports at that read. It is refused when the PR no longer conflicts, changed head, or comes from a fork, and while another thread holds the branch (the message names it; click again once it is free, only a rule retries on its own). See [Automations](automations.md#conflicts).
- **`Mark ready for review`** reads the PR again first, and refuses when it is no longer open, its row is no longer ready, or it has no check, or one that is not green, neutral or skipped.

**What is read**

- PRs are read in pages of 30, up to 4 pages (120 PRs), stopping before the next page when fewer than 1000 GraphQL points remain.
- The first pass on a repo only records what it sees, so nothing old is posted.
- When a pass does not read every open PR (more than 120, low GraphQL budget, or a shifted page count), the PRs it already knows still notify. One it has not seen yet is recorded the same way until a pass reads them all, and merged or closed PRs wait for a complete pass.
- With `[github] orgs`, only the PRs of those orgs get notices, automation rules and the recap. The repos of other orgs are not searched, and a PR already known outside them closes its open messages as `No longer watched` ([Configuration](configuration.md#fleettoml)).

### Review fixed notice

![Animated diagram: a colleague reviews your PR; fleet wakes its sleeping thread, which fixes, pushes and resolves each review thread; fleet checks that every thread is resolved and replies Fixed in the #your-channel announcement's thread; you wrote nothing.](../assets/docs/fixed-notice.gif)

When a fleet thread pushes after a colleague's feedback on your PR (the message closes `Thread pushed <sha>`), each human reviewer of that round is told once: as soon as all their review threads are resolved, or at once when they left only a top-level review. Bots are never told. Quiet hours hold the notice.

- **In your announcement channel** (`tech_pr_channel`), the PR's newest announcement gets the reply `Fixed :white_check_mark:` in its thread, once per PR and round whatever the number of reviewers. When that message announces several PRs, each fixed PR gets its own reply, its link first: `<PR url|github.com/<owner>/<repo>/pull/<N>> Fixed :white_check_mark:`.
- **By DM** when there is no announcement, or Slack refuses that thread (archived, gone, bot not a member): the reviewer gets `<PR|repo#N> Fixed :white_check_mark:`.

The text is yours to set, in your team's language:

```toml
[slack]
fixed_notice_text = "C'est fixé :ok_hand:"
```

- Threads of that reviewer still unresolved 15 minutes after the push wake the fix thread once, with their links; it is never woken again for that round. After 3 days they drop the notice.
- The DM goes to the Slack ID in `[slack.users]` (`github-login = "U…"`). Without one, fleet reads the reviewer's verified email in the PR owner's organization on GitHub, then `users.lookupByEmail` (scopes `users:read` and `users:read.email`), and caches the answer; a reviewer found without one is looked up again after 24 hours. A missing scope, no match, or an email GitHub fails to return three times, 30 minutes apart, skips the DM. The channel reply never needs them.
- One line per notice: `slack: fixed notice for <repo>#<n> to <login>: replied in tech-pr`, `dm` or `skipped (<reason>)`.
- `[slack] fixed_notice = false`, or no `[slack]`, turns it off: no round is recorded and no thread is woken.

### Progress

With `[slack] progress = true`, a top-level thread (not a discussion) started in the last 24 hours gets one `Thread <slug>` message. It is edited in place only when what it shows changes, whatever its age once posted, and is closed with `Resolved` when the thread resolves or is gone. A failed thread keeps its message, with `Relaunch` and `Resolve`, and goes on being followed after a relaunch.

`Activity` replies in the message's thread with the last 15 lines of `daemon.log` that name the thread's id, secrets redacted. They come from the 2000 lines at most kept in memory since the daemon started, so a restart empties them; with none, it says `No activity logged for <slug> since the daemon started.`

### Agent reports

An agent file with `slack: true` ([Configuration](configuration.md#agents)) posts the text of each of its [ticks](agents.md#ticks) that ends `ok`, as `Report · <agent> · <trigger>`, cut to 3000 characters. It is closed from the start, has no button, can be digested, and never raises a herdr notification.

### Routine alerts

With `[sources] routines` ([Operations](operations.md#the-routines-view)), fleet sends a message about a routine in three cases, as `Report · routines · <routine> <kind>`, with no button.

- `failed`: the latest run of the routine failed or was interrupted. The text gives the routine and its service label, how it ended (`failed with exit code <n>`, `was killed by <signal>` or `was interrupted`), when the run started, and the run's summary (200 characters, redacted).
- `late`: two scheduled runs were missed. The text gives the two slots and the last run. fleet must have seen the state for ten minutes without a gap of more than five minutes between its checks, so a Mac that slept through both slots and ran the routine on waking sends nothing. The ten minutes start again whenever the routine is not seen late in a check: its row is unsettled (the record kept changing), its record cannot be read, the routine is missing from the folder, or it ran in time.
- `recovered`: a run succeeded after a `failed` or `late` message. The text gives the run's start time.

**One incident per routine.** Nothing else is sent while it is open: a second failure, a missed slot after a failure, or a failure after `late` stays silent until a run succeeds. A failure repaired by the next run before fleet looked sends nothing, since fleet reads the latest run only. The state is the latest stored report of the routine, so a restart does not send it again.

- **Order.** A message waits until the earlier message of the same routine has been posted. Routines go in the order their reports were recorded, whatever the clock says. If Slack refuses one, the next of that routine is not tried.
- **Retention.** A message Slack could not take is sent when Slack is back, whatever its age: the 24-hour limit of other reports does not apply. A routine report is deleted 30 days after it closed, with its Slack post, except the latest report of each routine, which is kept. A message Slack took is never sent again, even after a pruning.
- **Never in a digest.** A routine alert is always its own message. For that reason `[sources] routines` is refused at load while `report` is in `[slack] mute` or `digest`: change one of the two first.
- **Quiet hours apply.** An alert recorded in the quiet window waits for its end, then is posted.
- A routine report raises no desktop notification.

Fleet reads `ProgramArguments` from the top-level dictionary of the launchd plist, in XML or binary form. On Linux it reads the last `ExecStart` of `~/.config/systemd/user/<label>.service`; drop-ins, linked units and other unit folders are not read. A missing wrapper prefix or a plist Fleet cannot read or parse counts as `unwrapped`.

**Going back to the earlier copy of fleet** ([Operations](operations.md#going-back-to-the-earlier-copy)): put the saved `fleet.toml` back without `[sources] routines`, a key the earlier copy does not know. It prunes routine reports its own way and may put an unsent one in a digest. After you return, a routine whose incident had been open for more than 30 days is announced again, a recovery that waited more than 30 days is lost, and a report that went into a digest is sent again as its own message: one repeated message per routine at worst.

### Grouped notifications

Notifications about the same subject are grouped, in herdr and in Slack. The subject is the known root thread, otherwise the exact repository and PR number, otherwise the event's own subject.

- **herdr** batches the pending items of a subject in one [check](board.md#interruptions), with the number of events and a bounded preview. Request sounds take precedence over completion sounds. A batch is acknowledged atomically after display; a crash between display and acknowledgement can repeat it.
- **Slack** puts the event cards of a subject and channel in one thread for 24 hours from the root sending attempt. Every event keeps its own card, metadata and action guards. In a channel, replies with action buttons are also broadcast; informational replies stay in the thread. DMs never request a broadcast.
- Questions, proposals, unknown effects, progress, digests and review results keep their own roots and routing. Quiet, mute and digest settings remain Slack-specific.
- Free text under an event thread still follows its existing chief or subscriber routing, so subscribers can receive replies concerning the whole subject.

**Delivery.** An event's route and sending claim are stored together before the API call. An ambiguous reply is reconciled in that exact thread after restart, even after the grouping window expires. An uncertain root attempt holds new events for at most 15 minutes; uncertain replies do not hold later events under a confirmed root. An unresolved original item is never blindly reposted. An explicit `thread_not_found` or `message_not_found` response retires the recorded root: the next attempt can create a new one, and the original cards stay in storage. Posts from before this grouping remain independent until a new event root is recorded.

### Quiet, mute and digest

```toml
[slack]
quiet = "22:00-08:00"
mute = []
digest = ["approved", "pr-ready", "feedback", "red", "ended", "idle", "thread", "ticket", "budget", "spend", "report"]
digest_at = ["09:00", "17:00"]
```

**`quiet`** is `HH:MM-HH:MM` in the fleet `timezone`; it may wrap midnight, and its two times differ. During the window new event and progress messages wait, except `blocked`. When it ends, an item still open is posted; one that settled meanwhile is never posted. These do not wait:

- escalated questions, proposals left to the owner and unknown effects;
- `review-failed` and `autofix-stopped` questions;
- verdicts of reviews requested from Slack, which stay in their request thread and wait for no digest either.

**`mute`** never posts the classes it lists.

**`digest`** gathers the classes it lists into one message per slot:

- Each item is captured once as a line, when the sweep first sees it (during quiet hours too, and once closed for `ended` and `report`).
- At each `digest_at` slot (`09:00` by default), the lines captured before it are posted as one message. A slot posts at most once, only when it has pending lines. A line captured at or after a slot waits for the next one, the evening slot of the same day included.
- A Mac that slept through `digest_at` catches up at its first sweep after waking, with all pending lines captured before the latest elapsed slot.
- `digest_at` takes one time (`"09:00"` or a one-element array) or two, in any order, in the fleet `timezone`. Empty arrays, more than two times, duplicate times and invalid `HH:MM` values are refused.
- At most 40 lines are shown, then `<n> more`. A report line carries a redacted excerpt of the report's first 150 characters.
- Lines are kept over a restart, and a posted line's marker is kept for as long as its event is open, so an item is never captured twice.

**Which classes**

- `mute` and `digest` accept `approved`, `pr-ready`, `feedback`, `red`, `conflict`, `ended`, `idle`, `thread`, `ticket`, `budget`, `spend` and `report`.
- `question`, `proposal`, `unknown`, `blocked`, `review-failed` and `autofix-stopped` are refused in both: they need you (`review-failed` and `autofix-stopped` name escalated questions of the earlier own-PR watcher).
- `progress` in `quiet` holds new progress messages. In `mute`, none is posted. `[slack] digest` refuses it with `"progress" cannot be digested: mute it instead`.
- A class in both lists is muted: `mute` wins over `digest`, `digest` over `quiet`.
- [Routine alerts](#routine-alerts) are `report` items that neither can hold back: `[sources] routines` is refused while `report` is in either list.

An event is checked again when it is sent: a muted class, or a class held by quiet hours at that moment, is dropped and the next sweep decides again.

## PR announcement channel

Fleet reads an announcement channel to know which of your PRs are already announced. Invite the bot to it and set its ID, separately from the notification channel:

```toml
[slack]
owner = "U01ABC"
tech_pr_channel = "C01TECHPR"
```

Fleet reads recent human messages in that channel, including colleagues' announcements and Slack-formatted GitHub links. The links it finds feed the board's *To announce* group ([Pull requests](board.md#pull-requests)) and the [PR recap](#pr-recap).

Fleet posts there only for you. Everything goes in an announcement's thread, except a [first review request](#first-review-request) you confirmed when this channel is also its destination:

- the [fixed notice](#review-fixed-notice);
- for a [review you ask for](#review-a-pull-request), its 👀 then verdict reactions and its verdict reply. For a reaction or the shortcut, `Started` and `Not started` go to your DM.

This setting alone never authorizes a top-level message or a GitHub approval.

**Scan.** Discovery starts with the last 30 days (with a one-hour safety margin before source retention), one page per minute, and yields on Slack rate limits. It saves its page cursor across restarts, then reads only new messages every two minutes. Mappings for older announcements remain while a linked PR is still open. Editing an older announcement is not tracked. Missing `channels:history` (public channels), `groups:history` (private channels), or channel membership leaves discovery pending and logs the cause.

## PR recap

The recap lists the PRs you have not announced yet. At each `recap_at` slot, Fleet posts one message in `slack.channel` (or your DM) with your PRs that are ready to announce:

```toml
[slack]
channel = "C01FLEET"
tech_pr_channel = "C01TECHPR"
recap_at = ["09:00", "14:00", "17:00"]
```

`recap_at` needs `tech_pr_channel`, and `channel` must be another channel. No model is started and nothing is written on GitHub or in the announcement channel. Without `recap_at`, nothing changes.

**Which PRs.** A PR is listed when, and only when, it is yours, open, not a draft, has a `SUCCESS` check rollup, is `MERGEABLE`, and no stored message of the announcement channel links it. Only the repositories of your watched projects are searched, as for the other PR notices. Each entry is a link with its title in plain text.

- A PR whose mergeability GitHub has not computed (`UNKNOWN`) is waited for up to 10 minutes, then left out with a line saying so.
- Fleet only knows the channel from 30 days before its first scan, so a PR opened more than 30 days ago carries a note that its announcement may predate that history.

**When and how**

- **Slots**: Monday to Friday in the fleet `timezone`, at most one recap per slot. A slot computes from its time (included) until 30 minutes before its delivery limit (excluded). The limit is the next slot of the day, or 3 hours after the last one. A Mac that wakes inside the window computes then, and one that wakes later waits for the next slot.
- **Morning point**: the first recap delivered on a working day starts with what moved since the last slot of the previous working day: your PRs merged or closed (by GitHub's dates), then the open ones approved, with feedback to handle (changes requested, an unresolved review thread or an inline comment) or with red CI. It is read from GitHub at that pass alone; a general comment without a review is not counted. It is posted even when no PR is ready, and not at all when both parts are empty. A later recap the same day has none, unless the earlier one expired without being sent.
- **Freshness**: a recap is built only from a finished read of the announcement channel that reaches the slot time or later and started less than 5 minutes before, and from a PR search less than 2 minutes old; otherwise the pass waits for the next scan. A PR announced more than 5 minutes before the computation is never listed, a sleeping Mac included. The guarantee stops at the computation: a recap delivered later (after an outage or quiet hours) keeps its list, and its title carries the slot time.
- **Limits**: a message lists at most 20 ready PRs and 10 morning-point lines, then says how many it left out, in one rich-text block. A line says when the merged and closed search failed, or when more PRs are open than Fleet read.
- **Expiry**: a recap not posted before its delivery limit is never posted, whatever the configuration becomes. A request that left without an answer is reconciled as for any other message.
- **Mute and digest**: a recap is a `report` event, held by `quiet` like any other, and posted after the window only if its limit has not passed. `report` in `mute` or `digest` would capture it as a stale line, so `recap_at` is refused with them.

## First review request

Fleet can ask a colleague for the first review of your PR, once you confirm it. For a private message, list the colleague in `[slack.users]` by GitHub login. For a channel, set `review_request_channel` and invite the bot.

```toml
[slack]
owner = "U01ABC"
review_request_channel = "C01TEAM"

[slack.users]
lea = "U01LEA"
```

The [desktop confirmation](desktop.md#first-review-request) shows the workspace, destination and message. The owner and ambiguous mappings are excluded. Missing identity, membership or a changed audience stops the send. Fleet never falls back to another channel.

**Scopes.** Channel inspection needs `channels:read` for public channels or `groups:read` for private channels; add that scope and reinstall the Slack app if necessary. Keep `users:read` and `im:write` for colleagues, `chat:write` for posting and the history scope for the chosen conversation.

**Delivery.** The bot posts once with an opaque marker. An unknown result has no automatic retry. History checks read at most three pages around dispatch, or the specified timestamp. A missing marker, a different sender or unavailable history leaves the result uncertain.

**Announced or not.** Where the configured channel is also `tech_pr_channel`, a delivered channel request counts as announced, including after withdrawal. DMs do not count. The scanner still uses human announcements for fixed-notice replies.

## Follow-up on your own PR

Set `review_followup = true` in the existing `[slack]` section and restart before the first confirmation. The preview names the scope. A confirmed first request on an approved managed branch can then authorize technical corrections, renewed checks, GitHub replies and one reminder per completed round of new feedback.

- The original workspace, sender, channel, thread timestamp and audience must still match. A changed audience holds the round.
- Fleet never opens a new DM for a reminder. For DM follow-up, grant the bot `im:read` and reinstall the Slack app so [conversations.info](https://docs.slack.dev/reference/methods/conversations.info/) can verify the original recipient. A missing scope holds the round.
- The daemon only reads GitHub feedback and delivery receipts, never a product decision from Slack.
- Slack may deny a bot access to thread history. In that case a lost acknowledgement stays uncertain. The separate [Desktop controls](desktop.md#follow-an-outgoing-review) show that limit and allow withdrawal.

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
and the chief's exchange pane can bind a chief conversation root. Explicit
follow works without an implicit Slack Auto policy; implicit links need that
opt-in. `handback` persists across session rotation and restarts. When no
active recipient remains, delivery returns to the chief.

Use [`fleet context --event`](superagent.md#inspect-provenance) to inspect the
underlying source links. See [Follow source threads](superagent.md#follow-source-threads)
for permissions and [source observation](superagent.md#opt-in-to-source-observations)
for Off, Observe and Auto behavior.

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

**Conversations.** Routing stays the same. Slack documents that a container conversation starts with your own top-level message, so a new message is a new chief thread and a reply in it goes on with that thread. A reply under any other message still runs nothing. The probe on the throwaway app checks this before the real app switches.

**The viewed channel**

- When you write while viewing a channel, Slack passes that channel with your message. fleet keeps the first channel of your workspace that is not the DM, and adds its 20 messages before your message to the chief's context, between `<untrusted>` markers, with the same `owner`, `member`, `bot` and `fleet` labels as a [mention](#mention-fleet-anywhere). The bot must be a member of that channel. A history it cannot read is said in the prompt, and the chief answers anyway.
- That run has no tools, like a [mention](#mention-fleet-anywhere) run: nothing your colleagues wrote can reach fleet state or a model that can act. It uses the interlocutor's harness kind and model with a fixed tool-less profile; a harness that cannot be made tool-less is refused.
- A later message in that thread, even one sent while viewing nothing, reads that channel again and runs the same way. fleet keeps the thread's last such message past its 30-day cleanup. With `agent = false` again, such a thread reads no channel.
- A message that names an agent first runs that agent with its tools, without the channel, and leaves the thread's replies written from channel context out of its history.
- `app_context_changed` is only needed so that Slack sends the viewed channel. fleet does nothing with the event itself.

**The working status**

- While the chief runs from the DM, Slack shows the thread as working (`agents.sessions.setStatus` `processing`), then idle (`active`) once the reply is posted or lost, and after a restart cuts the run. A thread with more messages queued stays working until the last one is answered.
- Status calls go out in order from their own queue, one attempt each, so a slow or refused call never delays a reply. Each distinct refusal (a missing `assistant:write`, a rate limit) is logged once as `slack: status failed: …`.
- A daemon that dies between the reply and its `active`, or stops while a status call hangs, leaves the thread working until Slack ends it, after an hour.

## Home tab

When you open the app's **Home** tab, fleet publishes the same `topo` there, *Pull requests* included (100 blocks at most, then `<n> more`). Anyone else who opens it gets nothing.

## Dead-man warning

With `[slack] silent_after = <minutes>` (30 to 1440), Slack itself warns you when the daemon dies. The daemon keeps one scheduled message in your DM, due `silent_after` minutes from now: `fleet has not checked in for <n> min: the daemon may be down.` It replaces the message once less than half of that time remains, so a healthy daemon never lets it fire, and deletes it on a clean stop. When the daemon dies, nothing renews it and Slack delivers it.

- Slack refuses to delete a scheduled message in the last 60 seconds before it is due. A daemon that dies within that minute of a warning still sends it: that warning is unavoidable.
- **No duplicate.** Replacing and stopping also list the scheduled messages of the DM and delete any other copy of that warning, including one whose scheduling response was lost. The list reads at most 10 pages; one that is longer or fails schedules nothing that round.
- A scheduling call is never retried within the call: Slack may have accepted it. With no stored id, the daemon lists the DM's scheduled messages (`chat.scheduledMessages.list`) before scheduling, adopts the one with the warning text and the latest due time (a daemon that restarted finds its own leftover warning), and deletes any other copy.
- The message id is kept until its delete is confirmed. A failed delete is retried at the next round, before another message is scheduled, and an id Slack no longer knows is dropped.

## How fleet reads a mention

You rarely need this: write a short, direct request. It explains why a message started something, or stayed chief text. Words inside quotes (`"…"`, `“…”`, `‘…’` where `’` before a letter is an apostrophe, `«…»`), backticks, a code block, a `>` quote line or a link's label never count.

**A fix** opens the message with `fix`, `fixe`, `fixez`, `fixer`, `corrige`, `répare` or `repare` (and their `-s`, `-z`, `-r` forms), after only polite words or a lead (`tu peux`, `can you`, `please`, `stp`, `hey`…). It is not a fix, and the message goes on to the next commands, with:

- `for`, `is`, `merged`, `ready`, `pour`, `est`… right after the verb (`fix for ENG-12 is ready`);
- a negation or a refusal anywhere (`ne corrige rien`, `don't fix`, `sans`);
- a `?` other than one final `?` after `tu peux`, `can you` or the like;
- a PR link, or a mention of someone else before the verb.

**A review** needs a word starting with `review` (`review`, `reviewer`, `re-review`), or `council`, asked for: `@fleet tu peux review stp`, `@fleet can you review this PR?`, `@fleet passe le council sur cette PR`.

- After an article, a possessive or `été`/`est`/`is` (`la review`, `a été review`), the word is a noun. It asks only when a verb (`lance`, `démarre`, `fais`, `faire`, `refais`, `relance`, `passe`, `run`, `start`, `launch`, `trigger`, `kick`, `do`) comes in the 3 words before it (`fais-moi une review`), or when the message holds only it, polite words and a PR link (`une review stp <link>`). So `tu peux regarder la review ?` and `qui a fait la review ?` stay chief text.
- A past participle (`reviewé`, `reviewed`) never asks. `review` alone, or with only polite words, needs a PR link.
- A negation (`ne`, `n'`, `not`, `don't`, `no`) in the 2 words before the word or its verb, or `pas`/`not` right after it, cancels that word: `ne lance pas de review` stays chief text, but `ça ne passe pas, peux tu investiguer` is an investigation.

**A ticket** is one of these:

- a message that is only `ticket` with polite words, articles, `pr`, `bug`, `pour` or `for` (`@fleet ticket pour ce bug`);
- a create verb (`crée`, `créer`, `ouvre`, `fais`, `écris`, `rédige`, `create`, `open`, `file`, `make`, `write`, `raise`) up to 4 words before `ticket`:
  - the verb opens its clause, or follows only polite words or `tu peux`, `me`, `can you`, `could you`, `just`, `also`, `ok`… (`you` needs `can`, `could`, `peux`…: `you open a ticket?` is a question);
  - only `un`, `une`, `des`, `a`, `an`, `moi`, `me`, `nouveau`, `new`, `linear`, `autre`, `another`, `juste`, `just`, `petit`, `quick` or `also` come between, or `le`, `la`, `l'`, `the` after a verb other than `ouvre` or `open` (`crée le ticket` asks for one, `open the ticket` reads an existing one);
  - `the ticket` followed by `id`, `number`, `numéro`, `link`, `lien`, `url`, `key` or `ref` names an existing one (`write the ticket ID here`);
- `linear-ticket-create` first or after a verb (`@fleet fais un linear-ticket-create`).

What cancels a ticket, clause by clause (cut at `, ; . ! ? :`, a line break, `puis`, `then`, `ensuite`, `mais` and `but`, not `et`/`and`):

- A negation (`ne`, `n'`, `not`, `don't`, `no`, `sans`, `without`, `never`, `jamais`), or `pas`, `not`, `jamais`, `rien` right after the verb. `ne corrige rien, crée juste un ticket` is a ticket; `ne crée pas de ticket, investigue` is an investigation.
- A negation before a colon (`please do not do the following:`, `surtout pas :`) or on a line that only negates carries to the next clause, unless its clause holds a fix word, or `ticket` without `do` or `faire`. So `ne corrige pas le bug : crée un ticket` and `don't touch the existing ticket: create a new ticket` are tickets, and `what you must not do for this ticket: create a ticket for each test` is not. One before a comma or `but` does not carry (`no, but create a ticket`).
- A subject other than you (`je`, `on`, `il`, `I`, `we`, `they`…, or someone else's `@mention`), unless `you to` or `que tu` follows it, or a question word (`qui`, `comment`, `who`, `how`…) earlier in the clause: `who can create a ticket?`, `je vais créer un ticket`, `can @alice create a ticket?`.
- `list open tickets`, `:ticket:` and `ajoute au ticket` ask for none.

A fix asked in the same message (`fix`, `corrige`, `répare`, `résous`, `patch`, `implement`, `implémente` or `plan-implement`) is not a ticket alone: `crée un ticket et corrige le bug` stays chief text, or an investigation when one is asked. Send `@fleet corrige le bug` instead: fleet [writes the ticket, then takes it](#fix). The fix word does not count when:

- a negation cancels it as above;
- its nearest subject is `je`, `j'`, `nous`, `I` or `we`: `I'll send you the logs and fix the crash myself` is your own act. It counts again with `please`, `stp`, `svp`, `pls`, `you to` or `que tu` between, or with `te`, `t'`, `you`, `tu` or `vous` and no `and`/`et` after it before the fix: `je te demande de corriger`, `I need you to reproduce and fix it`, `after I send the logs please fix the crash`;
- it is the ticket's purpose, right after `pour`, `to` or `afin de`, in the same clause as the ticket, with no `et`/`and` nor a subject (`I`, `je`, `you`, `tu`…) between: `crée un ticket pour corriger le login` and `create a ticket with enough detail to fix the crash` are tickets. `create a ticket and remember to fix the crash`, `create a ticket I need you to fix the crash`, `use the ticket as a checklist to fix the crash` and `open the ticket to fix the crash` are not.

**An investigation** needs a word starting with `investig`, `enquêt`, `creus`, `debug`, `débog`, `analy` or `diagnos` (`investigue`, `enquêter`, `creusez`, `analyze`), `dig`, `look into` or `root cause`, asked for as a review is: `@fleet une analyse stp`. `regarde`, `check`, `vérifie` or `trouve` ask for one only with `pourquoi`, `why`, `cause`, `origine`, `raison` or `d'où` in the 4 words after (`@fleet regarde d'où ça vient stp`). Alone they stay chief text (`tu peux regarder ?`), and so do `l'analyse est finie ?`, `analytics` and `j'ai analysé le bug`.

One new thread, discussion or session asked for an investigation counts too, when the verb opens its clause or follows only polite words or `tu peux`, as for a ticket (`@fleet peux tu lancer un thread d'analyse`), and there `comprendre` or `understand` is enough (`@fleet ouvre une discussion pour comprendre ce bug`). `un thread de review` asks for a review the same way. `le thread d'analyse` names one that already runs: it stays chief text.

## Safe to restart

![Animated diagram: while the daemon is offline two DMs arrive, one 40 minutes ago and one 4 minutes ago; when the socket reconnects, fleet reads back up to 1 hour of DM history; the 4-minute message runs normally while the 40-minute one is skipped with a reply asking to send it again, never replayed.](../assets/docs/slack-catchup.gif)

### Messages you sent while fleet was away

Each time the socket says hello, at startup and after every reconnect, fleet reads the history of your DM once (the newest 50 top-level messages), back to the newest DM message it stored, at most one hour.

- A missed message from the last 10 minutes runs normally.
- An older one is stored as done and does not run. It gets `fleet was offline when you sent this, so it did not run. Send it again.` in its thread, and its :eyes: reaction is removed.
- The inbox key (channel and message timestamp) keeps a message from running twice, so a command already handled, or cut by a restart, is never replayed.
- The configured channel, thread replies, :eyes: reactions and button clicks are not read back. The PR announcement channel has its own scan, which resumes from its saved cursor.
- When the history call fails, nothing is retried: the next reconnect reads from the newest DM message stored by then. A message you sent while the call failed can stay unread if a newer one was stored since, and a failure with a Slack authentication error is not logged.

### Posts are not sent twice

Each tracked post carries Slack metadata (`event_type` `fleet_item`, `kind`, `item`, `generation`), and a row is written before the post is sent. After a restart, or before sending again after a transient failure, the daemon reads the conversation history and adopts a message that has that metadata and was posted by this app's bot (`bot_id` from `auth.test`), instead of posting it twice. With none it posts the item. When the history cannot be read, it posts nothing and keeps the row.

That check follows these rules for every message:

- It waits two minutes on the monotonic clock after the attempt (after the start of the daemon, for a send left by a restart), so a message Slack is still delivering is not missed.
- It reads between times Slack gave, not Fleet's clock: from the last post Fleet had kept in that channel before the attempt, and, on the next call, from the last message it read. A restart forgets that point; the check then waits two minutes from the start and reads back from the newest message.
- It reads at most 10 pages a call. Past that it stops with no answer, keeps where it got to and resumes there at the next sweep, however much the channel has received since. Until it finds the message or reaches the lower bound, the item is neither sent again nor dropped.
- A post is never sent again within the same call after a transient failure: the row stays and the next sweep reads the history first. A row whose item the sweep no longer selects is reconciled the same way (adopted or dropped) and never posts.
- The DM is resolved once with `conversations.open`, so posts go to its conversation ID.

**Fixed notices and replies** (the chief's answers and command replies) are sent the same way, as a `notice` item, with the same row, metadata and check. A transient failure is never retried inside the call; a rate limit is, since Slack posted nothing. An ambiguous send is held:

- A fixed notice stays `due` and is sent again only after the check found nothing. It is not recorded as a Slack post, so the next attempt of its sender runs the check on whichever route (thread reply or DM) held the earlier attempt: a notice whose route changed in between is not sent a second time.
- A reply has nothing to send it again: it is dropped (logged as `reply lost`) rather than posted a second time. Its check reads the replies of its thread.
- Ephemeral replies and the digest are not recorded yet.

### Post a free-form message

`fleet say <permalink | channel[:ts]> (--text <text> | --text-file <path>) [--key <id>]` posts free-form text from your terminal, the chief's exchange pane, or a direct top-level Slack one-shot on your own message (ticks, asks, threads, discussions, specialists, Desktop chief turns and channel-context inspections are refused).

- **Bot account only.** The message always leaves with `[slack] bot_keychain` (`xoxb-…`), never your user token. Without a bot token, it fails with no fallback. It is also refused while Fleet is paused.
- **Verbatim and quiet.** Text (from `--text` or strict UTF-8 `--text-file`) is sent verbatim (`mrkdwn: false`, `link_names: false`, no rephrasing). Text containing secrets is refused rather than silently altered. `@channel`, `@here`, `@everyone` and Slack broadcast/group tokens (`<!channel>`, `<!here>`, `<!everyone>`, `<!group>`, `<!subteam^…>`) are neutralized so no channel or group ping fires.
- **Threads and permalink.** A permalink (including `?thread_ts=…`) or `<channel>:<ts>` replies in that thread (pass the thread root `ts`); a bare channel ID (`C…`, `G…`, `D…`) posts at the top level. The command returns the message `permalink`.
- **No duplicate on retry.** Before calling `chat.postMessage`, Fleet persists the attempt in `slack_says` and tags the message with `fleet_say` metadata. Without `--key`, automatic deduplication lasts 10 minutes: retrying after a lost CLI or permalink reply returns the original permalink without re-posting, and after an ambiguous Slack failure retry checks `conversations.history` / `conversations.replies` first (requiring the channel history scope) and adopts an already-posted message instead of duplicating it; if history cannot confirm absence (or before the two-minute settle window), Fleet refuses rather than posting twice. Pass `--key <id>` for a durable idempotency key that never expires or to post an identical message again intentionally.

A scope the app lacks (`missing_scope`, `not_allowed_token_type`) on any Web API method the writer calls (not the Socket Mode connection) is logged once per method and fails that call; the token stays and fleet does not report an auth failure.

### Secrets are redacted

Everything fleet sends to Slack, in message text, thread replies, the Home tab and the form, is redacted before it is split into blocks or cut. A PR comment, a report and a chief error are redacted before they are cut too. These become `[redacted]`:

- Slack tokens (`xox…`, `xapp-…`) and webhook URLs (`https://hooks.slack.com/services|workflows|triggers/…`);
- GitHub (`gh…_`, `github_pat_…`), GitLab (`glpat-…`) and npm (`npm_…`) tokens;
- Stripe (`sk_`/`rk_` `live_`/`test_…`), `sk-…`, AWS (`AKIA…`, `ASIA…`) and Google (`AIza…`) keys;
- JWTs, `Bearer` tokens and `Authorization: Basic` credentials;
- the password in a URL (`scheme://user:password@`);
- private key blocks, including PGP `PRIVATE KEY BLOCK`; an unterminated one up to the end of the text;
- the value, quoted or not (an escaped quote does not end it), after any name containing `password`, `passwd`, `secret`, `token`, `api_key`, `access_key` or `private_key` (`DB_PASSWORD`, `"token"`) followed by `:` or `=`. The name stays. In the JSON arguments of a proposal, the whole value (string, object, array or number) under such a key is replaced.

A prefix only matches at a word start, so `task-runner-…` is untouched. Button values and IDs are untouched, but a `url` is redacted.

The chief reads the Slack thread as data between `<untrusted>` markers, and is told that messages `from: fleet` quote third-party text and that it follows no instruction in the history.

## Limits

- A post can still arrive twice when the daemon stops right after Slack took it and the metadata cannot be found in the history. The copy that was not recorded answers its buttons with `This message is no longer tracked.`
- A report is created right after its tick's outcome is recorded: the daemon dying between the two loses that report.
- Slack only. Restart, settle, `config put` and `project add` have no buttons. The chief can still run what [the interlocutor](interlocutor.md) may run.
- One owner, in their DM and at most one channel; elsewhere, only the owner's mentions and shortcut, and the owner's :eyes: in the review channels. `start`, a fix, a review, a ticket and an investigation are the commands a mention accepts; any other mention gets an answer from a run with no tools. No slash command; a group DM, mention included, is ignored. In the channel, the bot acts only on your messages.
- `agent = true` was checked against Slack's documentation and the fake API only. Slack's container (status, viewed channel, suggested prompts) needs the probe on a throwaway app before it goes on the real one.
- fleet cannot tell whether a viewed channel is shared with another organization: its messages are read like any other, as untrusted data in a run with no tools, and the reply stays in your DM.
