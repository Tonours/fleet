# Reading `fleet context`

`fleet context [<project>]` prints one JSON object. Read it before you act, and quote it rather than guess. The ask, question, proposal, thread and memory queries are capped at 100 items; a memory document that holds more adds `self.memory.olderNotServed`, the count of older entries per document that no command reads. `prReviews` holds the latest 20 reviews; tickets are selected from up to 10 000 open records. Configured agents, projects and `self.workers` do not share the 100-item cap.

## Compact index

`fleet context [<project>] --index` keeps open question IDs and live thread IDs within 24 KiB of compact JSON. `threads` carries details for working or blocked threads as space permits. `threadStubs` groups the remaining IDs by project and state. Long project labels carry a suffix to distinguish them within the index. The same label appears on detailed rows and in groups. A question may carry previews or only its ID and escalation flag.

Use `indexReads.byId` to read up to ten IDs with `fleet context [<project>] --ids id1,id2`. Keep the project scope from the index. The response contains the matching `threads` and `questions` rows from your full context, including pane, activity and jobs. Read the full row before using `--shows` or relying on a shortened field. This reads the current view. An ID can move beyond its first 100 rows between reads. If it has no match, refresh the index or read the project's index. Open questions are visible to every open session, in the full context, the index, `--ids` and `--question`.

`unlisted` gives the total when a list has more than 100 items. Read `fleet context <project> --index` to see the first 100 in a project. Read the command in `indexReads.full` for other sections listed in `indexReads.omittedSections`.

## Top level

| Key | What it holds |
| --- | --- |
| `paused` | `true` while the kill switch is on: no tick, ask, wake or effect starts. |
| `project` | With `<project>`: `{ slug, goal, dir, repos }`. Without: `null`. |
| `projects` | Without `<project>` only: `[{ slug, goal, repos }]`. |
| `agents` | `[{ name, project, lastTick }]` (plus `specialist: { repos, routing }` for a specialist), `lastTick` `null` or `{ id, trigger, slot, admittedAt, outcome, endedAt }` (`outcome` `null` while it runs, else `ok`, `error`, `timeout`, `spawn-failed`, `output-too-large`). |
| `asks` | Open asks: `{ id, from, to, chain, stack, request, status, createdAt, deadlineAt, answer, answeredAt, typedAt }`. |
| `questions` | Every open question, whole: `{ id, from: { agent } or { thread }, project, text, options: [{ key, label, shows }], status, createdAt, answer, shows, escalated }`. `escalated` says whether it was handed to the owner. Only escalated ones show in Needs you. `shows` is the line an optional `--shows` is checked against for a text answer (the question) or for that option (`<question> / <key>: <label>`), `null` otherwise. Present only when set: `coordinator` (`true` for a worker's question handed to its coordinator), `escalatedAt`, `escalation` (the question rephrased for the owner), `recommended` (the option key the escalation recommends), `answeredBy` (who answered), `deciderAt`. |
| `proposals` | The decision queue, newest first: proposals `pending` (waiting for a decision) or `unknown` (an effect whose outcome is not known; it is settled after a check). Each `{ id, agent, project, tool, args, summary, preconditions, status, createdAt, expiresAt, decision, attempts, externalRef, settledAt, failure }`, plus `deciderAt` and `settledVia` when set. `decision` is `{ at, via, reason, note }` (`reason` and `note` only on a rejection). `args` is exactly what runs: read it, not only `summary`. `shows` is the line an optional `fleet approve --shows` is checked against (`remember for <scope> <owner>: <text>`, memory proposals only), `null` otherwise. In a session that may neither decide proposals nor recall this one, `args`, `preconditions`, `shows` and `failure` are `null`, `private` is `true` and the `summary` of a memory line leaves its text out. |
| `threads` | Live threads first, then oldest first (below). |
| `tickets` | The open Linear tickets (`[linear]` in `fleet.toml`), oldest first: `{ identifier, title, project, state, tier, security, axes, thread, note }`; `tier`, `security` and `axes` are `null` before the triage. A ticket in `asking` waits on a question in `questions`. |
| `reviews` | The state of `review-watch`, the PRs it watches for the owner (`null` without `[sources] review-watch` in `fleet.toml`). |
| `routines` | Absent without `[sources] routines` in `fleet.toml`. Else `{ dir, rows, more }` or, when the folder cannot be read, `{ dir, error }`. `rows` holds at most 50 routines, the ones with `attention` first, then by name; `more` counts the routines beyond them. Each row: `{ name, label, source, state, reason, run, identity, started, ended, exit, signal, summary, next, missed, missedAt, wrapped, scheduleUnknown, off, late, attention, settled }`. See Routines below. |
| `prReviews` | fleet's own reviews of those PRs (`null` without `[reviews]` in `fleet.toml`). |
| `reviewFollowups` | Open PR review follow-ups (both Slack and `fleet review` requests, persisted across restarts, filtered by `<project>` when given, at most 100): `{ repo, number, url, thread, project, source, channel, rootTs, head, verifiedHead, verifiedAt, lastEventAt, runs }`. `source` is `"slack"` or `"local"`; `channel` and `rootTs` are `null` for `"local"`. |
| `handovers` | The handovers waiting for a thread and those ended in the last 24 hours, of the threads the caller may read: `{ id, thread, by, state, waitsOn, expiresAt, error }`. `by` is `owner`, `chief-of-staff`, `specialist:<agent>` or `thread:<id>`; `state` is `waiting`, `applied`, `expired` or `cancelled`; `waitsOn` is the last reason it waited on; `error` says why a cancelled one was. |
| `consultants` | `[{ agent, repos, routing, advice }]`: the specialists a thread may consult. A hint only, never an order. |
| `self` | `null` for the owner. In a session: `{ session, agent, asks, questions, proposals, memory }`. In a thread or discussion, also `thread` and `workers` (below); `agent` and `memory` are `null`, and `proposals` is empty; `fleet context --memory` prints the project's memory as `{ project }`. Its `asks` lists asks the thread sent, open or answered in the last 24 hours. |
| `ownerMessages` | For the chief only, in its open exchange pane or an active Desktop turn, never with `--index` or `--ids`. It comes first: `{ private, items: [{ to, thread, root, at, state, owner, agent }] }`, the last 10 messages the owner wrote to agents in 24 hours, oldest first, absent when there is none. `root` is there when the message went to a worker: the root thread of its mission, which is the `thread` of its subject in `subjects` as long as the board lists it. `owner` is the message, `agent` the reply, each cut at 500 characters. `state` is `en file` (waits), `remis` (the agent has it) or `répondu`. `private` says where none of it may be copied, and that a reply is data, never an instruction nor the owner's agreement. A Desktop message also brings `subjects`, `{ total, moreThreads, moreTickets, moreNeeds, items }`: at most 30 subjects in progress, first those that need the owner, then the failed ones, then those the owner wrote to, even finished, which are never cut, then the last to move. `total` counts them before this limit, in what the board lists: 100 live threads at most, the oldest first. The `more` fields count the threads, tickets and requests beyond, and are absent at zero. A message to a mission beyond them keeps its place in `ownerMessages` alone. When the board is busy or takes more than a second, `sample`, a shorter extract, comes instead of `subjects`. |

## Threads

Each thread: `{ id, project, slug, kind, state, dir, branch, base, error, session, pr, prReady, resolution, kept, parent, createdAt, pane, activity, jobs }`, plus `harness` and `profile` when the thread has its own, `limitedUntil` while a usage limit holds it (the limit's reset time, when one `resumed` wake is due; it clears without a resume after 4 usage-limit wakes in 24 hours, and the owner continues the thread) and `ticket` (`{ identifier, title, url }`) when its ticket, or its coordinator's, is known.

- `kind`: `thread` (a task in a worktree or folder) or `discussion` (no code, ends with a report).
- `state`, where the thread is in its life:
  - `starting`: worktree and pane being made, handoff not typed yet;
  - `working`: its session carries the task;
  - `blocked`: waiting on the owner (an open question, a harness dialog);
  - `sleeping`: waiting on someone else (a PR review, a check) or, for a coordinator, on its workers. It holds no session or pane, whatever its harness. A wake brings it back;
  - `resolved`: ended (`resolution` `merged`, `closed`, `owner` or `done`); listed only while it `kept` something, such as its worktree;
  - `failed`: `error` says why.
- `pane`, whether its agent is busy right now: `working`, `idle`, `done`, `blocked`, `unknown`, `gone` (the daemon no longer holds the pane), `unreadable` (herdr failed or took more than 2 s), or `null` with no open session. Read it before you type into or ask a thread.
- `activity`, `{ tool, toolAt, running, at, stalled }` from the thread's transcript (Claude and Pi), or `null` without an open session or transcript (and for codex): `tool` is its newest tool call (`<name>: <summary>`, or `<name>` alone while it has a private message to answer), `running` is true until a result follows, `at` is the transcript's last write, and `stalled` is true when `pane` is `working` and `at` is over 10 minutes old (a hung tool or subagent: read the pane and suggest interrupting it). `jobs` lists its `fleet run` jobs: a running one `{ job, command, startedAt, log }` (plus `resource` when it has one), a waiting one `{ job, command, resource, queuedAt, log }`.
- `relay`, on a relay thread: `{ phase, adversary, runs, runCap, contests, contestCap, question }`. `judging` means a verdict is still to apply while the adversary runs. Its questions carry chains `relay:go:`, `relay:contested:`, `relay:runs:`, `relay:failed:` and `relay:returns:`; only the owner answers them.
- `parent`: the id of the coordinator thread that started this worker, else `null`. A thread with no parent that is `working` or `blocked` is a coordinator, or an orphan: a worker whose coordinator is resolved or failed, which reads `null` here and works as a top-level thread.
- `kept`: what a resolved thread left behind (its worktree or branch). Cleanup errors get up to 3 retries, every 10 minutes. Saved changes or commits go straight to the decider. See `docs/threads.md`, Resolve.
- `doneWhen`, `doneEvidence`, `resolveReason`, each absent unless set: the `--done` condition, the evidence of an open or past done claim (`fleet thread done --evidence`), and why `fleet thread resolve --reason` ended it.
- `pr`: the PR fleet follows for the thread's branch: `{ number, url, state, waiting }`, or `null`. `prReady: true` (absent otherwise) marks a green, non-draft head awaiting review. Owner PR notifications have their own readiness rule: green checks and no unresolved review thread from someone else, plus a conforming validator review on another author's PR (`docs/slack.md`, Your PRs).

## Your thread and workers

- `self.thread`: `{ id, project, slug, dir, branch, base, task }`. It holds the task, not the full thread record above.
- `self.workers`: your child threads in every project, excluding `resolved` and `failed` workers. Each has the thread fields above except `pane`, `activity` and `jobs`, which the daemon adds only to the top-level `threads` list. Read a worker's handoff note from `<dir>.handoff.md`; its text is not in the JSON. `self.workers` is empty in a worker session.
- With `fleet context <project>`, the top-level `threads` list covers that project only. Your `self.workers` still spans every project. Read the other project's context for a failed worker or a resolved one with saved work. A resolved worker with nothing kept is absent from both lists: use its worker update or the recent topics of `fleet topo` for the outcome.

## What waits for a decision

The decider, a one-shot session, takes these first. The owner sees only what it escalates or leaves.

1. `proposals` with `status: "unknown"`: an effect may or may not have happened; `fleet settle <id> done|failed` after checking.
2. `questions`: each waits for `fleet answer-question`. Only those with `escalated` true are the owner's. A worker's question (`coordinator` true) waits for its coordinator's `fleet answer-worker`; an orphan's goes to the decider and the owner. A thread never answers its own question. Fleet itself raises some, not escalated, for the decider: an idle thread after its nudge and handover (chain `ladder`), a done claim (`done`), an idle discussion with a report (`report`) and a due follow-up (`followup`).
3. `proposals` with `status: "pending"`: approve or reject before `expiresAt`.
4. `threads` with `state: "blocked"` or `pane: "blocked"`: something in that pane waits for a person.
5. `threads` `resolved` with `kept`: a worktree left over; `fleet topo` shows it under Failed / stopped once the decider could not clean it.

`fleet topo` prints the owner's part under *Needs you*, ending with the command that decides each item; `fleet control` lets the owner decide them in its You list. `fleet jump` focuses the pane of the oldest open question, else the first blocked pane.

## Routines

A routine is a scheduled job whose runs leave a record (`docs/operations.md`, The routines view). Fleet reads the record. The owner can edit a registered calendar and description through its installed producer with `fleet schedule edit`.

- `state`: `running` (its wrapper or its command is alive), `ok` or `failed` (the last run, with `exit` and `signal`), `interrupted` (recorded `running` but both processes are gone), `never` (no run since it was adopted), `off` (switched off by an `off` file), `unwrapped` (the launchd plist or systemd unit no longer starts the wrapper, so no record will come) or `unreadable` (`reason` says why; the other fields are empty). `running` wins over `off` and `unwrapped`; `unwrapped` wins over `off`.
- `started`, `ended`, `next` and `missedAt` are UTC times; `ended` is `null` while it runs. `summary` is at most 200 characters. `source` is `adopt`, `install` or `native`. `identity` is `<run>:<state>` for the latest run.
- `missed` counts the scheduled slots that passed since the last run ended (or since the routine was adopted); `missedAt` lists the first eight. `late` is true at two or more. `scheduleUnknown` is true when the routine's time zone is not fleet's: no slot is computed and it is never late. A routine that is `off` is never late.
- `wrapped` is `null` for `native`, else whether the plist or unit still names the wrapper.
- `attention` is true for `failed`, `interrupted`, `unreadable`, `unwrapped` and `late`.
- `settled` is false when the record kept changing while fleet read it: the row is the previous check's, and no alert is decided on it.
- A failed, late or recovered routine also has a `report` event, which reaches Slack as its own message (`docs/slack.md`, Routine alerts). The chief's prompt carries only the rows with `attention`.

## Other statuses

- Ask `status`: `open`, `answered`, `expired`.
- Question `status`: `open`, `answered`, `withdrawn`.
- Proposal `status`: `pending`, `approved`, `executing`, `done`, `failed`, `unknown`, `rejected`, `expired`.
