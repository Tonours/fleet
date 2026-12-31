# The board, interruptions and the brief

The board is what fleet knows, read without a model: what needs you, your topics by stage, panes, agents and PR reviews. You read it with `fleet topo` and decide from the CLI. Notifications bring you questions, PR changes and stuck work. The brief tells you what changed while you were away.

## Read the board

- `fleet topo` prints it as text. Without a topic, it ends with what needs you, one line per item, each with the command that decides it ([Decide](#decide)).
- `fleet topo --json` prints it as one JSON line for machine clients ([Other outputs](#other-outputs)).
- `prefix+alt+j`, or `fleet jump`, focuses the pane that needs you ([Jump](#jump)).
- `fleet control` is the terminal cockpit: the same snapshot, drawn live in tabs, with the journal and the activity series, and you decide from it ([The control cockpit](control.md)).
- The Herdr app has Fleet's list of spaces, a bar that counts what waits on you, and a window to decide it ([The herdr app mod](hc.md#the-herdr-app-mod)).

The board reads the daemon over the same socket as the CLI and runs no model.

With the hc runtime, a board observation reads all terminals in one host request.
Concurrent board readers share that request and may reuse a successful observation
for at most one second. A failed or malformed read shows panes as `unreadable`;
only a valid observation can establish that a pane is `gone`. Thread decisions,
token reporting and pane actions still read fresh host state and verify identity.

The snapshot reads pane states concurrently, with a 500 ms deadline for each
read. A host that never answers costs one deadline across all panes. Timed-out panes show
`unreadable`; states that arrived in time remain visible. The remaining
snapshot work is measured separately in `fleet metrics` under `health.board`.

## What it shows

The board is one list, grouped by stage in this order. A stage with no topic is not drawn, except *Needs you*.

| Group | What it holds |
| --- | --- |
| `Needs you  <n>` | What waits for you (below). With nothing: `Nothing needs you.` |
| `Décidé pour toi · <n> · 24 h` | A folded line at the end of *Needs you*: what the decider and the chief answered in the last 24 hours. |
| `Triage` | Tickets not started yet. |
| `In progress` | Topics whose threads work. |
| `Checks` | A PR whose checks run or failed. |
| `In review` | A PR that awaits review, has changes requested or is ready to merge. |
| `Done (24 h)` | Topics that ended in the last 24 hours: merged, finished, closed, stopped or skipped. |
| `Failed / stopped` | Failed threads and tickets, and kept worktrees. |
| `Other panes` | Panes that belong to no topic and are not blocked. |
| `Pull requests  <total> · <n> for you` | Your open PRs grouped by their next action ([below](#pull-requests)). |
| `Agents` | Last run of each agent, its last tick or its last other one-shot (an ask, a triage, a decider run, marked `one-shot`), then its open asks and last failed tick. |
| `Reviews` | The PR reviews ([Agents](agents.md#pr-reviews)) that `review-watch` reports, fleet's own ones (`fleet`) and the active Slack requests (`slack requests`). |
| `Routines  <n>` | With `[sources] routines` set, each routine's state, last run, missed slots and next slot, the ones that need attention first ([Operations](operations.md#the-routines-view)). |
| `Brief` | The latest one (below), shown when there is one. |

A Slack review request is one row: the PR, its stage and the head's short SHA. The stage is `worker <state>`, `verifying` or the reported verdict, followed by ` · reactions pending` or ` · reactions unavailable` while Slack has not shown it. At most 15 rows show, then `+N more`; requests past the loaded page count as `N not loaded`. A row stays a warning when its watcher run failed, its review was inconclusive, its worker failed or its reactions are unavailable. `fleet topo` and Slack `topo` list the same rows.

### One row per topic

A topic is a coordinator thread and its workers, or a Linear ticket, or a lone thread. It is one row: a mark, a name and one plain fact. A topic with a ticket is named `<IDENTIFIER> <title>`, such as `ENG-1790 Restrict old agent tokens`; any other is named by its slug. A worker never has a row of its own: it counts in its topic's row.

The fact comes from the thread, its PR and its pane:

| Stage | Facts |
| --- | --- |
| Triage | `Waiting for triage`, `Triaging`, `Queued`, `Preview only`, `Waits for folder trust` |
| In progress | `Starting`, `Working`, `Sleeping`, `Limited until <time>`, `Idle`, `No agent running`, `Draft PR #<n>`, `Stopping`, `Finishing after merge`, `Finishing after close`, `#<n> · Status unavailable` |
| Checks | `#<n> · Checks running`, `#<n> · Checks failed` |
| In review | `#<n> · Awaiting review`, `#<n> · Changes requested`, `#<n> · Ready to merge` |
| Done (24 h) | `#<n> · Merged`, `Report complete`, `Done`, `Finished`, `#<n> · PR closed`, `Stopped`, `Skipped` |
| Failed / stopped | `Failed: <error>`, `Failed`, `Saved work: <reason>`, `Cleanup failed: <reason>` |

When a topic has several threads, the row shows the most pressing one: a failed or kept thread first, then In progress, Checks, In review. Several threads in the same state read `2 threads · Working` (`2 PRs · Checks running` when they all have a PR), and in different states `2 threads`. When several failed or kept their worktree, the row reads `<n> threads failed or stopped`; when all of them ended, it is under *Done (24 h)*. A failed thread resolved later, by you or by a stopped ticket, reads as its ending: resolving clears the error.

A thread that waits on a question the decider or its coordinator still holds reads `le chief décide`, in the stage its PR or pane gives it. It does not go to *Needs you* until the question is escalated. A ticket the triage asked about reads `le chief décide` under *Triage* too.

A resolved thread that kept its worktree or branch is under *Failed / stopped*, never in *Needs you*: `Saved work: unpushed commits`, `Saved work: dirty tree`. An inspection or removal error reads `Cleanup failed: <reason>`: fleet could not prove that work was saved. See [Threads](threads.md).

### What needs you

*Needs you* lists, most urgent first:

| Mark | Row | Fact |
| --- | --- | --- |
| `!` | An effect in `unknown`, named by its tool. | `Check outcome` |
| `?` | A proposal the decider left to you, named by its tool. | `Approve proposal` |
| `?` | A question the decider or a coordinator escalated, named by its topic (or by its agent). The excerpt is the escalation text, led by `le chief conseille <key> (<label>) · ` or the recommended text when it carries advice. | `Answer question`, with its age |
| `!` | A pane herdr reports `blocked` (an auth or permission dialog no agent can answer): its topic, or the pane alone when it belongs to no topic. | `Pane blocked`, with its age |
| `?` | A project repository Claude Code has not trusted yet. | `Trust repository` |

A proposal or an unknown effect the decider has not looked at yet is not listed. A question that is not escalated is not listed either. Several escalated questions of one topic make one row; the needs list of `fleet topo` prints each of them. Each list holds 100 items at most, then `+<n> more`.

### Pull requests

After the last group (*Other panes*, else the last stage), the board lists every open PR you wrote that the PR poll read (the same GitHub search, every 2 minutes, no extra request), grouped by what it waits for. Each PR is in one group, by the first rule that matches:

| Order | Rule | Group | Fact |
| --- | --- | --- | --- |
| 1 | Draft | `Drafts and running checks` | `Draft` |
| 2 | A failed check, a conflict with the base, or a branch behind it | `CI / conflicts` | `Checks failed: <name> +n`, `Conflicts with base`, `Behind base` |
| 3 | Changes requested, an unresolved review thread, an unread inline comment | `Feedback` | `Changes requested`, `<n> open review threads`, `New inline comments` |
| 4 | Checks still running | `Drafts and running checks` | `Checks running` |
| 5 | GitHub's merge state is `CLEAN` or `HAS_HOOKS` and you can write to the repository | `To merge` | `Approved`, `No review required` or `Mergeable`, plus `· no checks` |
| 6 | `[slack] tech_pr_channel` set, checks green, GitHub reports the PR `MERGEABLE`, and no stored message of that channel links it | `To announce` | `Green · not announced` |
| 7 | Anything else | `Waiting for review` | `Review required`, `Approved · blocked by branch rules`, `Blocked by branch rules`, `No write access`, `Some checks not passing`, `Merge state unknown` |

Each row reads `<repo>#<n>  <title>  <fact> · <age>`: `approved <age>` in *To merge* when an approval is dated, else `opened <age>`, oldest first. A *CI / conflicts* or *Feedback* row adds `· thread <slug> · <state>` when a live thread of a watched repository holds the PR's branch, else `· no fleet thread`. A group shows 10 rows, then `+N more`; *Drafts and running checks* is a count line only. The title line counts `<n> for you`: the PRs to merge or announce, and the CI or feedback ones no thread handles.

Limits:

- *To merge* is a conservative reading of GitHub: the merge state is clean for you and you can write. Restricted pushers, bypass rights and merge queues are not modelled, so GitHub can still refuse a merge, and a PR you could merge with a bypass stays in *Waiting for review* (`Approved · blocked by branch rules`).
- *To announce* trusts the channel only when its scan finished and started less than 4 minutes ago, and only for PRs opened in its 30-day window. Otherwise a green PR reads `Green · announcement not checked` in *Waiting for review*. A message fleet ignored still counts as an announcement. A PR you just announced leaves *To announce* at the next channel scan, about 2 minutes later.
- The search reads open PRs in pages of 30, up to 4 pages (120 PRs), and stops before the next page when fewer than 1000 GraphQL points remain: past that, the title line says `<read> of <total> read`. When the GitHub read is stale, `GitHub read <age> ago · stale`. The list lives in memory: after a restart the section is absent until the first read, and a failed read keeps the last list. With no watched repository, there is no section.
- The PR of an open [order](cli.md#fleet-order-start-fleet-order-show-and-fleet-order-abandon) is never *To merge* nor *To announce*: when it would be, it goes to *Drafts and running checks* with the fact `Order <id> says when it may ship`.
- The groups come from GitHub's state, the topic rows from fleet's: a PR can be *To merge* here while its topic row still says `In review`.
- A PR GitHub marks `CHANGES_REQUESTED` is *Feedback* even when the requesting review is past the 100 reviews read. A fork PR never shows a thread: its branch lives in another repository.

`fleet topo`, Slack `topo` and Home (there right after *Needs you*, so a long reply cuts later sections first) show the same groups. A topic view (`fleet topo <topic>`) does not.

## Threads on another machine

With a [balancer](configuration.md#several-machines), a thread it started on another machine shows among those of this one, with its PR, and its questions and proposals are among yours. One whose terminal waits for a key shows as `Pane blocked`: open it on its machine. The same commands read and decide them. `fleet topo` adds a line for each one it could not read, and without a topic the starts that have no confirmed thread:

```
<project>/<slug> on another machine, <state>
<n> proposals on another machine, not read since
another machine cannot be read: a proposal may wait there
<project>/<slug> never started, start it again: <why>
<project>/<slug>: its start is not confirmed yet
```

- A thread is read again every 10 s, or every 30 s once only its worktree is kept. `, not read since` follows its state once that has failed for 90 s. The line about proposals counts those of a machine that no longer answers: they still show, as last read. The next line is for a machine that could not be read since the daemon started, or since a thread ended there.
- A start that never happened shows for 24 hours, or until its slug is used again.
- An unconfirmed start shows after 45 seconds. Do not start it again: Fleet settles it when the machine answers.

`--json` carries them as `elsewhere` and `lostStarts`, each with its machine. The text never names it.

The daemon also reads what these threads show: note, PR, questions for you. It reads them every 10 s, or every 30 s once a thread only keeps its worktree, holds the last answer in memory, and gives it to you alone: an agent, Slack or the chief gets the project, the slug and the state. See [`board`](protocol.md).

## Decide

`fleet topo` without a topic ends with *Needs you* as commands: a blank line, then one line per escalated question, pending proposal, unknown effect and blocked pane. Each line names the item and the commands that read and decide it. An id is always printed whole, never cut to the terminal width.

```
question <id>: fleet context --question <id>, then fleet answer-question <id> --key <key> or --text <text>
proposal <id>: fleet context --proposal <id>, then fleet approve <id> or fleet reject <id> --reason <reason>
```

- **Question**: `fleet context --question <id>` prints the whole question. Answer with `fleet answer-question <id> --key <key>` (an option) or `--text <text>`.
- **Proposal**: `fleet context --proposal <id>` prints the whole effect, its exact arguments included. Then `fleet approve <id>`, or `fleet reject <id> --reason <wrong|unneeded|style|other>`.
- **Unknown effect**: check the source yourself, read it with `fleet context --proposal <id>`, then `fleet settle <id> done` or `fleet settle <id> failed`.
- **Blocked pane**: `fleet jump <session>` focuses it.

A list the snapshot cut at 100 ends with `<kind>: <n> more not listed`. A trust need is printed before the blank line, with or without a topic, as `trust <project>: cd <repo> && claude, accept once`; no fleet verb takes it, so run the command in the repository. Slack and the interlocutor decide the same items ([Slack](slack.md#what-you-get)); the app window decides the questions and proposals ([The herdr app mod](hc.md#the-herdr-app-mod)).

## Other outputs

- `fleet topo [<topic>]` prints the same text without a model. With a topic, it keeps the topics whose ticket identifier, title, slug or project contain it, case-insensitive, and ends with one `PR <url>` line per PR of those topics. When none does, it prints `no topic matches <topic>; topics: <a>, <b>` on stderr and exits 1.
- `fleet topo --json` prints the board as one JSON line for machine clients. It waits 2 s for the daemon, and exits 0 even when the read fails ([The JSON feed](#the-json-feed)).

### The JSON feed

The feed holds the stages, what needs you with each decision, the panes outside topics, the agents, the brief, the PRs, the decided items, and the counts of hidden needs, decided items and reviews.

| Part | Fields |
| --- | --- |
| Topic | `workId` (a stable identity), `ticketState`, `ciHistory`, `decisions`, `proposal`, `members`, and `nextActor`: who acts next and the evidence for it, `unknown` when nothing proves it. |
| Question, in `decisions` | Its full text (extra spaces inside a line removed), options and recommendation, and `seen`, the token `fleet answer-question --seen` takes. |
| `proposal`, for a proposal or an unknown effect | `summary`, `tool`, `agent`, `project`, `expiresAt`, and `args` as indented JSON. |
| Thread, in `members` | `id`, `project`, `slug`, `state`, `stage`, `fact`, `base` (the fact without its live signals or its note, or `Answer question` while a question of the thread waits for you, also beyond the 100 that the page of questions lists), `branch`, `limitedUntil`, `kept`, `pr` (`number`, `title` as GitHub last gave it while the PR is open and yours, else from the newest event that names this PR, of the thread or of the end of the PR, `null` without one, `state`, `waiting`, `url`), `ticket` (`identifier`, `title`), and `session` and `pane` (`null` when the snapshot has no pane for it). |
| Thread `activity` | `tool` (the name only, never its input; `null` before the first call), `running`, `at` (the transcript's last movement), `toolAt` (the last tool call, if the transcript dates it), `stalled` and `minutes` since `at`. `null` unless the pane works and the transcript is readable. |
| Thread live signals | `wake` (the wake still pending delivery, such as `review by alice`), `checks` (`running` or `failed`, else `null`, also for a PR without checks), `review` (`awaiting`, `changes-requested`, `approved`; a PR waits for one thing at a time, so `checks` and `review` are never both set), `note` and `noteAt` (the progress line and its time, `null` for none and for a finished thread). |
| `decidedItems` | `at`, `by`, `what`, `answer`, and when known `kind` (`question` or `proposal`), `project`, `from` (the asking agent or thread) and `note` (the answer's own text beside the option picked, or the proposal's note). |
| `prs.requests` | The open PRs whose review is requested from you (`repo`, `number`, `title`, `author`, `createdAt`): the 50 oldest, oldest first, less those outside the orgs of `[github] orgs`. `null` until a read carried them, which takes a watched repository. |

Two fields are `null` when a client must not decide in place; use the commands under [Decide](#decide) instead:

- `seen`, when the text or an option label holds a character that draws as nothing or as something else, when two options look the same, or when the question belongs to a group;
- `args`, for the same reason in the args or the summary, or above 4000 characters.

A failure prints `{"ok":false,"error":<word>,"detail":<cause>}`, the cause on one line of at most 300 characters:

- `down`: the socket is absent or refused;
- `timeout`: the socket or the whole board passed its deadline;
- `error`: any other failure (permission, resource, protocol, board).

A successful feed carries `ok: true` and integer `version: 1`. Version 1
identifies the `fleet topo --json` feed independently of the daemon's
[socket protocol](protocol.md) and SQLite schema. Ignore additional fields, and
treat an absent version on a successful reply as the older, unversioned feed.
Check `ok` before reading the version, since error objects have no feed version.
The herdr mod reads only version 1 and shows a format mismatch, not a board, for any other version or none, including the older unversioned feed. `crates/fleet/tests/fixtures/board-feed.json` pins the feed's keys: a Rust test checks it against `board_json` and the mod's test loads it, so a shape change fails one of the two.

## What the snapshot carries

A thread row also tells its last tool call and, when its pane works but its transcript has not moved for 10 minutes, `stalled N min · last tool <name>` (or `last tool <name> 3m ago`, plus `wake pending: …` and the checks and review state the status does not already say), in `fleet topo` and Slack `topo`. The agent's own progress line, written with `fleet note`, ends the fact as `note: <line> (4m ago)`: one line of at most 200 characters, and it leaves the row once the thread is resolved or failed, or a new session starts. Slack `topo` never carries it: the agent writes it, and it can quote private text.

A one-shot run (a tick, an ask, a decider, a Slack run, a ticket triage or another run) is a row while it runs and for 30 minutes after it ends: `<agent> · <kind>`, `Running 3m`, then `Done in 4m`, `Interrupted after 2m` (an ask delivered again at the next start) or `Failed (<outcome>) after 2m`. The daemon sends them as `oneShots` (at most 100, newest first; an ask's run records the ask it answers, other kinds come from the session's chain). An ask's request shows as a one-line excerpt of at most 120 characters in the text board (under the row) and the JSON `excerpt`; Slack `topo` never carries it, since the request can quote private text. Other kinds carry no request. A one-shot that ended `ok` or `interrupted` is in Done, the others in Failed / stopped. A run with no recorded ask shows as its chain's kind.

**Source freshness.** The snapshot carries `sources`, one entry per polled source the daemon expects:

| Source | What is read | Stale after |
| --- | --- | --- |
| `github` | The PR poll, every 2 minutes | 4 minutes |
| `linear` | The ticket poll, every 5 minutes | 10 minutes |
| `watcher` | The review watcher's folder, at each board snapshot | 10 minutes |

Each has `readAt` (the last successful read, `null` before the first), `limitMs` and `stale`. A source never read is stale once it has been expected for longer than its limit. A paused daemon (for GitHub and Linear), a failed search or an unreadable watcher folder stop the reads, so the source turns stale. `fleet topo` prints `GitHub read <age> ago · stale` only once the read is stale; for a fresh read, use `sources.readAt` in `fleet topo --json`.

- With no repository to watch, fleet asks GitHub nothing and drops the `github` entry until a search runs again.
- Reads are kept in memory: a restart begins a new expectation.
- Ages use the wall clock, like every fleet time: setting the clock back delays a stale flag by that much.
- A fresh read does not prove that the facts upstream are current, nor that the watcher itself still runs.

A family of threads keeps its shared status and adds `· N stalled`. The daemon reads a transcript only for a working pane, and not again until the file changes. A row whose activity cannot be read shows none; the rest of the board still answers. `checks` and `review` both come from the PR's one waiting state, so a PR with running checks shows no review state until they end.

Terminal activity comes from the pane matched by exact session id, independently of the workflow stage. Older feeds without pane details say activity unavailable. A listed session may already have disappeared when jumped to; the daemon validates the jump and reports its cause on failure.

The *Reviews* group lists active/queued `review-watch` observations and pending Slack worker review requests by `<owner/repo>#<number>`, with requested/recorded head and source. Failed/unreadable observations, failed workers, inconclusive requests and unavailable Slack reactions remain visible as attention states. Worker execution state stays visible even when its final verdict is confirmed: a worker failure does not revoke a proven GitHub approval. Review watcher observations and Slack requests are listed separately. See [PR reviews](agents.md#pr-reviews) for the watcher states and their limits.

A watcher status is an observation, not proof that the external executor ran: a worker council can register that state too. `Launched as verify` can internally fall back to a full council. `Run finished` never means GitHub approval. A worker's unposted result remains `Verifying reported result`, even if its raw report says approved. After guarded Slack publication or completed reactions, an `approved` outcome has exact-requested-head GitHub proof; changes-requested/commented remain reported outcomes, not independently verified GitHub states. Native reports are explicitly local and not published by Fleet. A recorded verdict is neither current-head freshness nor permission to merge.

The JSON feed carries `reviewDetails`, with the watcher's launch `mode`/`updatedAt`, fleet's own reviews (`records`) and `requests`: at most 100 Slack review records, pending first, then outcomes whose reactions completed in the last 24 hours. `requestsMore` reports omissions. This allowlisted projection contains no raw Slack sources, receipt bodies, reviewer identities or result summaries. Publication and reaction delivery are separate; pending delivery may still have a guarded published outcome. Older daemons/boards without request data show unavailable coverage rather than an empty proven queue. Counts describe loaded tracking records, not model executions or exhaustive history.

The feed also carries `at` (snapshot time, not upstream freshness) and `moreWork`, the number of omitted thread/ticket/recent records, with `moreLive` the part that is live threads and tickets (tickets closed in the last day included, since the page does not split them), apart from recent families and one-shots. When it is nonzero, the counts describe loaded subjects only. No progress percentage, dependency or next actor is inferred from missing data.

## Sidebar tokens

Every 15 s the daemon reports three herdr tokens on each open pane session:

| Token | Value |
| --- | --- |
| `$fleet_project` | The agent's project, or `-`. |
| `$fleet_thread` | The session's name. |
| `$fleet_state` | `needs you` (an open question from it, or herdr reports it `blocked`), else its herdr state. |

It also names the pane in herdr's sidebar: the thread's slug, else the session's name. [Install](install.md#5-wire-herdr) shows how to display them.

## Jump

`prefix+alt+j` (`fleet jump`) focuses the pane of the oldest open question asked from a pane, else the first blocked pane.

## Interruptions

The daemon checks at start, then every minute. New PR events do not wait for that check: they show 2 seconds after they are stored, with what is already pending on the same subject. Questions, stuck work and budgets keep the minute, so one you settle at once often interrupts nobody. On macOS it uses native Fleet notifications once Fleet is authorized; otherwise it keeps the existing Herdr or osascript sender. On Linux it uses `notify-send`, whose banner shows the link as text instead of opening it. Each item interrupts once. Several new items about the same subject make one notification, `fleet: <n> updates`, with the request sound if one of them has it.

Native banners show Fleet's apricot `f_` icon, a short action with a status emoji such as **👀 Ready for review**, **✅ PR approved**, **❓ Question for you** or **❌ CI failed**, then the PR or topic as a subtitle. Their body, grouping and request/done sound classes stay the same. macOS controls their appearance, previews, Focus behavior and sound settings.

Clicking a native banner about one PR opens that PR in your default browser. A grouped banner opens it only when all its updates are about that one PR; a question, a mix of PRs or a non-`https` link opens nothing. macOS relaunches `Fleet.app` for the click, which opens the link and quits. The Herdr and osascript senders cannot open links. A link the helper refuses is dropped and the banner shows without it.

The daemon installs `Fleet.app` in its data folder from its embedded signed bundle. Open it once to authorize the Fleet sender:

```sh
open "${FLEET_DATA_DIR:-$HOME/Library/Application Support/fleet}/Fleet.app"
```

Then enable banners and sounds under **System Settings > Notifications > Fleet**. Opening the app requests permission; daemon sends never open permission dialogs. Until permission is granted, or if macOS explicitly rejects a request before accepting it, Fleet uses its previous sender. A crash, a transport error or a timeout after submission has an uncertain delivery result, so it is retried at the next sweep without a second sender. The native helper's `--status` mode reports authorization without requesting permission:

```sh
"${FLEET_DATA_DIR:-$HOME/Library/Application Support/fleet}/Fleet.app/Contents/MacOS/fleet-notify" --status
```

| Notification | When | Sound |
| --- | --- | --- |
| `fleet: question for you · <topic>` | A question is escalated to you, or open for 15 min without an answer. The body is the escalation text. | request |
| `fleet: still waiting for you · <topic>` | A plan question is still open 2 h after its escalation. Sent once. The body is the escalation text. | request |
| `fleet: PR #<n> · <repo> ready for review` | One of your PRs becomes ready. | done |
| `fleet: PR #<n> · <repo> approved` | A trusted reviewer approved a PR attached to a live Fleet code thread (an approval survives later pushes until GitHub dismisses or replaces it). Includes reviewer, commit and URL; does not imply green CI or merge. | done |
| `fleet: review feedback on PR #<n> · <repo>` | New feedback on one of your PRs. | request |
| `fleet: CI failed on PR #<n> · <repo>` | One of your PRs turns red. | request |
| `fleet: merge conflict on PR #<n> · <repo>` | GitHub reports one of your PRs conflicting with its base. | request |
| `fleet: PR #<n> · <repo> merged` (or `closed`) | One of your PRs is merged or closed. | done |
| `fleet: pane blocked · <name>` | herdr reports a pane `blocked` for 5 min. | request |
| `fleet: thread idle · <name>` | herdr reports a thread's pane idle for 30 min while the thread (not a discussion) is `working`. Closed once the pane works again, the thread leaves `working`, or the session ends. The same idle also starts the [idle ladder](threads.md#idle-ladder). | request |
| `fleet: thread failed · <slug>` | A thread failed and there is no interlocutor. With one, the [decider](interlocutor.md#the-decider) takes the failure first, and you get a question if it cannot settle it. | request |
| `fleet: ticket <state> · <IDENTIFIER>` | A Linear ticket failed, or is `starting` for 10 min. | request |
| `fleet: thread over budget · <slug>` | A thread's pane sessions have run for more than 4 h since its start or last `Extend`. It keeps running. | request |
| `fleet: thread over its daily tokens · <slug>` | A thread's fresh tokens since local midnight pass `[alerts] thread_tokens_per_day`. One per thread and local day; it keeps running ([Token alert](threads.md#token-alert)). | request |

`<topic>` is `<IDENTIFIER> <title>` for a ticket (title cut to 60 characters), else the slug of the coordinator; a question from an agent names the agent. [Slack](slack.md#what-you-get) explains when a PR is ready and what counts as feedback.

A question that is not escalated gets no notification in its first 15 minutes. Proposals and unknown effects get no herdr notification. They appear in the needs list of `fleet topo` once the decider leaves them to you.

- While herdr is not running, the daemon logs `interruptions: <n> not shown, retried next sweep` and shows them once it is back. After a failed notification, new PR events also wait for the check of the minute.
- Pausing the fleet does not silence interruptions.
- **Silence coordonné** in the desktop app, off by default, holds ordinary notifications; budget, token and other operational alerts still show ([Desktop](desktop.md#watches-and-silence)).

## The brief

The brief is what changed while you were away.

The daemon samples your idle time every 60 s (macOS's `HIDIdleTime`, or [`[host] idle`](configuration.md#owner-idle-on-a-remote-mac)) and stores the last input it saw. When your last input is 4 hours or more after the stored one, you are back, and it records a brief. Sleep counts as away, and a restart or a laptop that was off keeps the stored time.

The brief lists, oldest first and 100 lines per list:

- proposals decided, expired or settled, with the rejection reason or the failure;
- questions answered;
- CI incidents with changes during the absence, including the observed failing commit, confirmed wake delivery, new commit and check results;
- ticks ended, per agent, with their outcomes;
- threads resolved, as `<project>/<slug>: <resolution>`, with `, PR #<n>` when the thread had one.

With changes and an interlocutor configured, `chief-of-staff` runs a one-shot (120 s) that sums them up in three lines. Until it lands, the board shows `synthesis pending`. A pause, a daemon stop or a missing interlocutor leave it for later (`synthesis waits: …`, `no synthesis: add agents/chief-of-staff.md`). A failed or empty reply is final. With no change, the brief reads `Nothing changed while you were away.`

The board ends with a `Brief` heading, `away <h> h, since <date>`, the three lines, then one line per change. It stays until your next return.

Two known gaps: a daemon down while you work leaves the stored time stale, so the next brief overstates your absence. And a wake with no input 4 hours after the last one may count as a return, depending on whether macOS resets `HIDIdleTime` on wake.

## Scheduled tasks

Agent schedules, registered Mac routines and the weekday PR recap are listed in the `scheduledTasks` of `fleet topo --json`, with the next slot and the latest execution (`lastAt`, `lastState`). Older executions are not in the snapshot: `fleet schedule show <id>` returns the 20 most recent of each in `history.runs` and `history.skips`, with `history.partial` true when records were left out or unreadable. There, generated and delivered recap reports are distinct states and skipped Mac starts are listed apart.

The board and context refresh routine data every five seconds. An edit may take one refresh to appear there. Schedule detail reads the source immediately.

From a shell, `fleet schedule show <id>` returns one task's detail and its recorded executions. The id is in `scheduledTasks`, for example `agent:chief:morning`, `routine:backup` or `recap:prs`. `fleet schedule list <after-routine-name>` browses the Mac routines beyond the first 50. `fleet schedule edit <id> --revision=<sha256> --changes=<json>` changes a registered Mac routine's local times and description ([CLI](cli.md)).

See [Threads and discussions](threads.md) for what each state and fact of a topic means, and [Agents](agents.md#proposals-and-effects) for what happens once you approve.
