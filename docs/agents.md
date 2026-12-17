# Agents: ticks, asks, effects and reviews

An agent runs in one-shot sessions, either a tick on its schedule or an ask from another agent. It proposes effects and never applies them itself. The agent file is in [Configuration](configuration.md#agents).

## Ticks

A schedule trigger admits at most one tick per slot. The slot is the local minute in `timezone`, and the tick's key is `tick:<agent>:<trigger-id>:<slot>`.

- A repeated local hour gives one tick. A slot in a skipped hour fires at the first minute after it.
- Missed slots (daemon stopped, laptop asleep): `catchUp: latest` admits only the most recent one, at most 366 days back. `catchUp: skip` admits only a slot whose minute is still current.
- A new trigger starts from its first evaluation. A trigger removed and added back keeps its old cursor.
- Nothing is admitted while paused, and `fleet resume` evaluates at once.

A tick runs in its project's folder, or in `<data dir>/agents/<agent>` for an agent without a project. It runs again after a crash, a pause or a stop, until its outcome is recorded once. `fleet context` shows each agent's `lastTick`.

A tick that ends `ok` with a non-empty text creates one report event when the agent file says `slack: true` ([Configuration](configuration.md#agents)). It is shown in [Slack](slack.md#agent-reports) only: a failed or empty tick creates none, and a tick re-run after a crash creates no second one.

### The tick breaker

When the five latest ended ticks of one trigger end in the same failure (same outcome other than `ok`, same exit code), the daemon stops admitting ticks for that trigger and asks you:

```
5 attempts on <agent> <trigger> without progress (last: error (exit 1)), continue?
```

- `continue` resets the count, and the next slot is admitted.
- `stop`, or an answer with only a text, keeps the trigger stopped, even after you fix the cause, until its `id` changes in the agent file.
- Slots that fire meanwhile are skipped, never caught up.

A tick that ends `ok`, or in a different failure, counts as progress. The log names `breaker <agent> <trigger> tripped after 5 ticks ending <failure>: question <id>`.

## Asks

`fleet ask <agent>` starts a one-shot session of the asked agent at once, in parallel with any other. The asked agent gets:

- its role;
- the ask id, the caller, and the chain of asks so far (a nested ask is checked against it, so no cycle);
- its tools and autonomy levels;
- the request, which it answers with `fleet answer`.

A thread of a project may also ask the agents its project's `canAsk` lists, and only those: the ask comes from `thread:<id>`, the thread waits on one open ask to an agent at a time and sends at most 6 an hour ([Configuration](configuration.md#projects)).

The `canAsk` graph has no cycle, or the daemon does not start, with one exception: two specialists may list each other ([ADR 0007](adr/0007-acyclic-ask-graph.md)). The chain check keeps their asks from looping.

It runs in its project's folder or `<data dir>/agents/<agent>`, with the homes of `[homes]`. At the ask's deadline, 30 minutes, the daemon stops it and the caller reads `expired`. A late answer is still recorded. Until that deadline, the same request from the same chain returns the same ask, so a replayed tick does not run its callee twice and reads the answer its first run got. A pane or a Slack thread's own run is a conversation (an agent it asks is not): once its ask is answered, the same request is a new ask, so a repeated question gets a fresh answer. After the deadline, the same request is always a new ask.

At start and on `fleet resume`, every open ask is delivered again, so an asked agent can run twice after a crash or a pause. Only the first answer is recorded. A session that ends without answering waits for the next start.

The log names `ask <id> recorded`, `ask <id> answered` and `ask <id> callee <outcome>`, with the harness error on a failure.

## Let the harness run fleet

A session reaches the daemon only through the `fleet` command. The agent's `allow` list must let it run ([Configuration](configuration.md#agents)):

- **Claude Code**: `allow: ["Bash(fleet:*)"]` becomes `--allowedTools "Bash(fleet:*)"`, except for the interlocutor ([Configuration](configuration.md#the-interlocutors-harness)). Plain `fleet` commands, the handoff note and the report run without a prompt, in the exchange under `--permission-mode default` and in threads and discussions under `acceptEdits`. Claude Code asks once to trust each repository, then never for a worktree of it.
- **Pi**: every one-shot loads fleet-guard, and `allow` reaches it as `--fleet-allow`. An allowed `fleet status` runs; `echo hi`, `fleet status; echo x` and a `write` are blocked with `fleet: <tool> is not in this agent's allow list`. Without `allow`, a Pi agent keeps every tool, under the polling rule only. MCP tools from Pi's built-in MCP carry Claude's names (`mcp__<server>__<tool>`), also when a `codemode` script calls them: an allowed `mcp__probe__echo` runs and `mcp__probe__wipe` is blocked, directly and from inside a script.
- **Codex**: whatever its sandbox needs to run a local command that reaches the socket. `allow` is refused (`nothing enforces it on the codex harness`).

## Proposals and effects

Anything with an effect is a proposal: a pending record with its exact arguments. The [decider](interlocutor.md#the-decider) approves or rejects it first, from fleet, its memory, Linear, GitHub and the code. What it leaves is yours. A proposal made by the interlocutor, a [specialist](#specialists) or a coordinator thread is approved at creation. Any other is approved, rejected with a reason, or expires after 24 hours. Each approval records who made it (`decided_via`).

| Proposal | From | Effect |
| --- | --- | --- |
| `fleet.remember` | `fleet remember`, or a discussion's report | Adds a memory line for an agent or a project. |
| `fleet.project` | `fleet project add` from the interlocutor, a specialist or a coordinator | Writes a project file; a compatible change reloads in place, any other restarts the daemon. |
| `fleet.config` | `fleet config put` or `remove` from the interlocutor, a specialist or a coordinator | Changes a configuration file; a compatible change reloads in place, any other restarts the daemon. |

The three tools above are applied by the daemon at approval: a memory line commits with its approval in one transaction; `fleet.project` and `fleet.config` write the file, then record the proposal `done` (a crash in between leaves it pending; approving it again records it `done` without writing, since the file already holds the proposed content). `fleet settle` refuses all three. They do not go through the effect executor below. No other effect tool ships: `fleet propose` refuses a `fleet.*` name (`tool <tool> is reserved`) and any other tool (`<agent> has no effect tool <tool>`). Credentials stay in the daemon ([ADR 0004](adr/0004-effects-gated-by-proposals-credentials-in-daemon.md)).

### At most once

![Animated diagram: an agent proposes a change, the decider approves it, fleet applies it once; after a crash, fleet checks the source before retrying, so it is never applied twice.](../assets/docs/effects.gif)

The effect executor runs each approved proposal of an effect tool, one job per proposal: on approval, at start and on `fleet resume`. It guards an effect tool when one is registered; none is built in today, so only the test suite exercises it.

1. It records the intent: `executing`, one more attempt.
2. From the second attempt, it asks the tool whether its marker `fleet:proposal:<id>` is already at the source.
3. It checks the preconditions, applies, and records `done` with the tool's reference.

A failed check ends `failed`. An apply that throws is reconciled once and never applied again: found means `done`, absent means `failed`. When the tool cannot tell, the proposal ends `unknown`. It stays in the decision queue until the source is checked and `fleet settle <id> done|failed` runs, by the decider or by you (`settled_via`).

Nothing starts while paused. A job stopped before its apply stays `executing` and is reconciled at the next run. See [ADR 0005](adr/0005-effects-run-at-most-once.md).

## PR reviews

Fleet handles the PRs that await your review in two ways, through the review watcher or through its own opt-in reviews.

### review-watch

On a machine where an external review watcher follows other authors' PRs, set `[sources] review-watch` to its data folder (see [Configuration](configuration.md#fleettoml)). Fleet reads its `state.json` and its `owners` file (the GitHub orgs whose PRs it watches, one per line) and never writes them. `fleet review` refuses a PR whose owner the file does not list. `fleet context` (`reviews`, `null` when unset) and `fleet topo` list each PR once with its `source` (`watcher`), and `watchers` gives the watcher's health (`ok`, `off`, `paused`, `stale` when its cursor is older than 15 minutes, `unreadable`, `unavailable`) and last tick. `fleet topo --json` carries this feed as `reviewDetails`. `fleet context` and `fleet topo` leave out the watcher's `skipped own pull request` decisions.

`fleet review <pr-url>` on another author's PR then requests you as reviewer on GitHub, once per head, and answers where to follow the run. It sends nothing when the watcher is not `ok`, owns a run for this head, set the PR aside at this head, or when the PR is a draft, you already reviewed this head, or you are already requested; the reply gives the reason, and for a failed run the watcher's `retry` command. Fleet stores nothing for this request: the verdict stays on GitHub and in `fleet topo`. The watcher takes the request at its next tick and, in `auto` mode, may approve. `fleet review` refuses your own PRs. `[reviews] agent` cannot be set with `review-watch`. See [ADR 0032](adr/0032-fleet-follows-two-review-watchers-and-requests-the-owner-as-reviewer.md) and [ADR 0038](adr/0038-retire-pr-review-watch.md).

### Own PR feedback

On your own PR, new GitHub review or conversation feedback wakes only the live code thread already owning its repo and branch. The existing pause, wake rules and review breaker govern admission. Feedback held by the breaker remains retryable even after another push; duplicate polls and inline/submitted entries sharing a review identity do not create another worker or interrupt an occupied pane. The worker checks each finding, fixes valid defects, checks and pushes, then replies using write-direct and resolves addressed threads. Disagreements stay open.

An `APPROVED` review by another trusted account or bot on a tracked own PR emits one read-only Fleet notification with reviewer, reviewed commit and PR URL. The approval survives a push unless GitHub dismisses it ([ADR 0037](adr/0037-an-approval-survives-a-push.md)). A validator's conforming comment is distinct. Approval says nothing about CI or merge status. Deduplication survives a daemon restart.

### fleet's own reviews

Fleet reviews on its own when you opt in. Set `[reviews] agent = "<name>"` to one of your agents and list the stable GitHub user node IDs allowed to request model work in `trusted-requester-ids`. It needs `[binaries] gh`. A request without a matching user ID, or one withdrawn since, is held before fleet reads the PR head or diff or starts a model, and the latest request, whether it is still pending, and the head are read and checked again right before a model starts; GitHub logins are not used because they can be renamed.

Every 5 minutes, the daemon lists the open PRs requesting your review (`gh search prs user-review-requested:@me`, up to 100), checks the latest request event for you against that allowlist, then reads each admitted PR that is not a draft and records one review per head:

- ignored outside `[github] orgs`, when set ([Configuration](configuration.md#fleettoml));
- skipped for a bot author, or over 5000 changed lines;
- dropped when a newer head replaces it (`superseded by <sha8>`);
- held while the PR no longer awaits you (a draft again, a request removed).

Once a head has waited 10 minutes, and the fleet is not paused, the review runs:

1. Read the diff (over 400 000 characters, skipped) and check the head did not move.
2. When a project repository's `origin` is that GitHub repository, check out exactly that head in a detached worktree, with git hooks off. Otherwise the agent reviews from the diff alone.
3. Run the observer one-shot (20 minutes) with its role, the PR and the diff. Claude can read a detached checkout. Pi and Claude without a checkout receive the diff alone and have no tools. An unsupported harness records the reason on the review.
4. Write its reply to `<data dir>/reviews/reports/<owner>_<repo>-<number>-<head>.md`. Its last line, `verdict: approve|comment|request-changes`, is the verdict.

Limits: 2 reviews at once, 20 runs per 24 hours, 3 attempts per head. A paused or interrupted run waits without using an attempt.

fleet posts nothing itself, and a finished review sends no notification. `fleet context` carries the 20 latest as `prReviews`, and `fleet topo` lists them under *Reviews*.

Fleet supplies the observer with no shell, write tool, MCP service or authenticated Fleet socket authority. A macOS sandbox blocks outbound Unix socket connections for the review process and its descendants, except the system name resolver. Diff-only sessions run in a disposable directory. Review runs share the daemon OS account. The operator’s installed provider and managed policies are trusted. [Role and harness limits](development.md#enforcement-boundaries)

A [review requested through a Slack mention](slack.md#commands-in-a-mention) uses a separate path: a discussion runs `pr-council-review` with `--post`, which comments on the PR and never approves it. `[reviews]` does not enable that path.

## Specialists

A specialist is an agent that advises on a code domain or function: the repos it lists, or the work no one else takes for a generalist. The chief reads it as a consultant and starts threads on any repo itself ([ADR 0024](adr/0024-specialists-own-domains-and-dispatch-threads.md), ownership superseded by [ADR 0028](adr/0028-specialists-are-consultants.md)). It starts and follows threads and never writes code. Its file declares `specialist: { repos, routing }` ([Configuration](configuration.md#agents)), and `fleet context` lists it with both, so the chief can read whom to ask; the `consultants` list of an unscoped `fleet context` repeats them as advice, never as a refusal:

```json
{ "name": "backend", "project": null, "lastTick": null,
  "specialist": { "repos": ["acme/server"], "routing": "Backend and gateway work on the API server" } }
```

An open session of a specialist acts as you, with a coordinator's rights, on the threads its sessions started:

- It starts top-level threads (`fleet thread start`). It has no cap on open threads or on starts per day. Only the same-cause wake breaker ([ADR 0006](adr/0006-no-token-budget-breaker-instead.md)) still stops a thread or agent that keeps waking without progress.
- It asks, steers, follows, hands over and reads those threads (`fleet thread steer`, signed `specialist:<name>`; [Threads](threads.md#steer-work-and-follow-source-updates)). It does so from any of its sessions, since a one-shot ends after each wake. It can also use `fleet ask thread` to contact existing code threads on a repository assigned to it in `specialist.repos`, regardless of who started them. This extra permission grants no other control or private source access. Requests and ordinary answers may relay source data.
- A thread a specialist started coordinates nothing: it starts no worker (`thread start refused: thread <id> was started by specialist <name> and starts no thread`).
- Its proposals are approved at creation, and what it decides is recorded as `specialist:<name>`.
- Like a coordinator, it passes the owner check, so the owner's commands (`approve`, `reject`, `settle`, `answer-question`, `escalate`, `pause`, `resume`, `project add`, `config put`...) work from its sessions on any item, not only its threads. `thread resolve` is the exception: a specialist resolves only the threads it started (``thread resolve refused: specialist <name> resolves only the threads it started; ask chief-of-staff or the owner with `fleet question` ``). It does not answer its own question (`answer-question refused: question <id> is specialist <name>'s own`). Its allow list bounds what it runs.

### Its exchange

A specialist with `exchange: true` in its `specialist` block has its own exchange, like the chief's ([The interlocutor](interlocutor.md#the-exchange)); without it, the default, the chief is the only agent with a pane, and the specialist's ticks and asks run one-shot. The exchange is one pane session the daemon keeps open in the herdr workspace `fleet:<name>`, so you see it and talk to it there. It runs with the specialist's harness and `allow` list, in the folder its ticks run in: its project's folder, else `<data dir>/agents/<name>`. It opens no tab of its own. `fleet topo` lists it among the panes.

Its handoff carries the specialist's role, a contract and the same sections as the chief's: projects, its fleet state and its memory. It starts with `You are <name>, a fleet specialist, in exchange session <session>.` The contract tells it:

- you talk to it here, and the daemon types its ticks here too, each in a message that starts `fleet: tick <id> for you, typed by the daemon, not the owner:`;
- a tick that finds it busy, and the asks it gets, run as separate one-shot sessions, whose work shows in the fleet state, in `fleet day <name>` and in its memory;
- it acts on the threads its sessions started, from the exchange too;
- it asks another agent with `fleet ask … --wait`;
- it keeps your lasting preferences for its domain with `fleet remember`;
- it never edits code there, and starts a thread instead.

The exchange is an open session of the specialist, so it has the rights above. It starts, is checked every 60 s and rotates as the chief's does, cold or over the limit, after its own open asks and the threads it is starting. The log names it `exchange <name> <session> started (<n>k)`. `fleet fresh <name>` rotates it by hand.

A tick of the specialist, from its schedule or its events, goes to the exchange first. The daemon types the tick's prompt there after that first line when the exchange is open, idle or done, with an empty input box, and not starting, rotating or on another tick. The tick ends when the pane settles: `ok` when it ends idle or done, `timeout` past the tick's 30 minutes (the pane goes on), `error` otherwise. It is recorded with the exchange's session, and the log says `tick <id> ran in exchange <session>`. While a tick runs there, the sweep leaves the exchange alone, `fleet fresh <name>` only asks for the rotation that follows it, and the tick counts as use, so the exchange rotates once cold. A pause during the tick interrupts the pane with esc and leaves the tick open for the resume. A stop of the daemon during the tick ends it `error`, with the exchange's session: the pane keeps the tick and may finish it, so it is not typed again after the restart. A stop before the tick is typed leaves it open. Otherwise the tick runs one-shot as before, also when the pane shows a dialog as the daemon types, and the log says why: `tick <id> runs one-shot: the exchange is working`. A specialist with `slack: true` always runs its ticks one-shot, since its Slack report is the one-shot's text. Asks to a specialist always run one-shot, so the ask graph keeps its cycle check ([ADR 0007](adr/0007-acyclic-ask-graph.md)).

### Event wakes

An owner event on a specialist's domain wakes that specialist:

- a `feedback`, `red` or `conflict` PR event with no thread on it yet, on a repo it lists, that no live `start` rule takes (below). A `red` or `feedback` tick at the same head does not cover a `conflict` event, which waits for a tick of its own;
- a failed-thread event on a thread one of its sessions started.

Every minute, a specialist with such events and no open event tick gets one: a tick `tick:<agent>:events:<admitted at>`, trigger `events`, that takes up to 20 of them, oldest first. The rest wait for the next tick. Its prompt adds each event as one JSON line (`id`, `kind`, `subject`, `body`, `createdAt`) cut at 2000 characters, marked as untrusted data. Each event reaches one tick once: a tick run again after a crash or a pause lists the same events, and the events of a failed tick are not offered again. The log names `tick <id> admitted for <n> events, <m> questions and <k> tickets`.

You still see each event in Slack, with its buttons. A live `start` [automation](automations.md) on `feedback`, `red` or `conflict` acts first: the specialist gets such an event only when no live rule covers its kind and repo, the event predates the rule, a `feedback` event has no trusted wake, or the rule's start failed. No automation runs on an event a specialist tick took. Nothing is admitted while paused, and an event tick has no breaker.

### Delegation from the chief

Specialists are consultants ([ADR 0028](adr/0028-specialists-are-consultants.md)). The chief starts a thread on any repo, including one a specialist lists. `fleet context` names the specialist that knows each repo in `consultants` (`agent`, `repos`, `routing` and an `advice` line) as advice, never a refusal. When the chief wants the specialist's view, `fleet ask <specialist>` carries the source text (the ticket, comment or message) as written, not a summary; the chief may ask any specialist without a `canAsk` entry.

The specialist still takes the events on its repos that no live rule takes (above), and the other guardrails stand: a worker never acts as the owner, merge is the owner's or `generalist`'s, the plan question is the owner's, asks have no cycle and at most 3 levels, and the wake breaker stops repeated causes.

### Its threads' questions

A specialist coordinates the questions of the threads it started. Such a thread's `fleet question` is a worker's question for it (`"coordinator": true`), as for a coordinator thread ([Threads](threads.md#worker-threads)): it skips the decider and wakes the specialist in its next event tick. The tick's prompt lists each one as a JSON line (`id`, `thread`, `text`, `options`). The specialist answers with `fleet answer-worker <id> --key <key>` (or `--text <text>`), from any of its sessions, recorded as `specialist:<name>`, or escalates it with `fleet escalate`.

A question still open when that tick ends, whatever its outcome, is escalated to you with its own text: `tick <id> left question <qid> to the owner`. A paused or interrupted tick stays open and runs again first; a tick whose agent left the configuration, or one a crash ended before letting them go, lets its questions go the same way (`question <qid> left to the owner: its tick ended`). An event tick whose agent left the configuration also ends with an error and lets its unclaimed PR events go, so they no longer read as a specialist tick in flight and the agent gets them in its next event tick if it returns. A question whose thread no longer has a specialist (its `specialist:` block removed) is escalated too: `question <qid> left to the owner: thread <id> has no specialist`. A plan question and a discussion's question still come to you at once.

### Its tickets

[Linear intake](linear.md) hands a specialist the tickets on its repos: a queued, non-security ticket whose triage repo has a GitHub origin the specialist lists goes `starting` with no coordinator (`linear: <ID> handed to specialist <name>`). The specialist's next event tick takes it, up to 20 at a time, and its prompt gives each ticket's start command, `fleet thread start <intake> --slug <ticket slug> --repo <repo> --branch <branch> --harness claude --task-file <file>`, with the worker's task between `---` lines. The `--repo` is the specialist's own repo, outside the intake project (which lists none): the daemon accepts it only for the specialist's start of a ticket handed to it. The tick's session needs `fleet thread start` in the specialist's `allow` list.

The worker is a thread the specialist started, so its questions, its failure and its PR's events reach the specialist. The intake links the ticket to it on its next poll and closes the ticket on the worker's PR, as for a coordinator's worker. A tick run again after a crash or a pause skips a ticket whose worker started, in the intake or in another project. A ticket still without a worker when its tick ends fails, `specialist <name> started no thread` (`tick <id> left ticket <ID> to the owner`), and you can relaunch it; before that, a relaunch is refused. A security ticket keeps its coordinator.

### Shared memory

The shared memory is one memory document every agent reads: `fleet context` gives each agent `memory.shared`, newest first, up to 100 lines (`olderNotServed` counts the older ones), beside its own `agent` and `project` memory, and the chief's prompt carries it in its own section, so a large shared memory never hides the chief's own. It holds durable facts that cross domains.

Only the agent `ops` writes it, with `fleet remember --shared`: any other agent, and any thread, is refused (`remember refused: only ops writes the shared memory`). Its line is a `fleet.remember` proposal for scope `shared`, owner `shared`, and it is not approved at creation, though `ops` is a specialist: the [decider](interlocutor.md#the-decider) approves or rejects it first, and what it leaves is yours. A specialist, `ops` included, or a coordinator that tries `fleet approve` or `fleet reject` on it is refused: `approve refused: only the decider or the owner decides a shared memory line`. A specialist proposes a fact to `ops` with `fleet ask ops`, which needs no `canAsk` entry.

### Ops

`ops` is the specialist that writes no code ([ADR 0024](adr/0024-specialists-own-domains-and-dispatch-threads.md)). It writes the [shared memory](#shared-memory) and holds a 1:1 every morning, from its own agent file:

```markdown
---
harness: { kind: claude, model: sonnet }
allow: ["Bash(fleet day)", "Bash(fleet context)", "Bash(fleet question:*)", "Bash(fleet remember:*)"]
triggers:
  - { id: one-on-one, kind: schedule, cron: "0 8 * * *", catchUp: latest }
specialist: { repos: [], routing: "Playbooks and the shared memory; no code" }
---
Every morning, read each specialist's previous day with `fleet day`. Say nothing when there is nothing to say.
When a decision is owed, ask it with `fleet question`. Keep a fact that crosses domains with `fleet remember --shared`.
```

- `fleet day` gives each specialist's ticks, the threads its sessions started and its decisions since 24 hours ago ([CLI](cli.md#fleet-day-specialist---since-time)).
- Its report is a question, which goes to the [decider](interlocutor.md#the-decider), the chief: it answers it or escalates it to you. With `slack` unset, a tick with nothing to say sends nothing.
- To change a specialist's playbook (its prompt, routing or repos), it proposes the agent file with `fleet config put` (`Bash(fleet config put:*)` in its `allow` list). A specialist's definition is yours alone: the proposal waits for you, never approved at creation nor by the decider ([Configuration](configuration.md#from-the-interlocutor)).

### Generalist

`generalist` is the specialist of unowned work, fleet and etabli included ([ADR 0024](adr/0024-specialists-own-domains-and-dispatch-threads.md#merging)). Its `specialist.repos` lists the repos fleet may merge: fleet's, etabli's and the bench repos'. A product repo belongs to `backend` or `frontend`, which never merge.

It merges with `fleet merge <pr-url>` (`Bash(fleet merge:*)` in its `allow` list), which you may run too. The daemon checks the rule itself: the PR is open and ready, has no `hold` label, changes fewer than 400 lines, touches no ADR, hook or guard file, its CI is green, and `tonours-reviewer` said GO (or GO with notes) on its head commit. Without that GO, the PR stays yours: put a `hold` label on a PR to keep it from any merge ([CLI](cli.md#fleet-merge-pr-url)).
