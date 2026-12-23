# Fleet

A personal fleet of proactive agents and task threads that carry the owner's daily work, prepare it ahead of time, and decide before anything leaves the machine, escalating only what no source answers.

## Language

### Fleet

**Fleet**:
The set of agents and threads run by one daemon against one durable storage.
_Avoid_: swarm, team, bots

**Agent**:
A named, long-lived role with its own memory document, triggers and allowed tools; each of its ticks runs in a fresh session, except owner messages, which share one session per exchange.
_Avoid_: bot, worker, assistant

**Session**:
One disposable conversation inside a harness, started for a tick, an ask or a stretch of talk with the owner, and thrown away afterwards.
_Avoid_: conversation, context, chat

**Harness**:
The coding agent program a session runs in, such as Pi, Claude Code or Codex; the fleet treats them as interchangeable.
_Avoid_: model, provider, runtime

**Runtime**:
The host Fleet uses to manage panes and workspaces. A runtime adapter
implements those operations for a host such as Herdr CLI or herdr-core.
_Avoid_: harness, model

**Integration**:
The host-specific pieces that connect Fleet to another tool. An integration
can include a runtime adapter, a client such as a spaces list or a decision window, and packaging
that installs or configures them.
_Avoid_: plugin when the part is ambiguous

**Profile**:
A named choice of harness, model, effort and arguments that a session runs with, so changing provider for a role means naming another profile.
_Avoid_: preset, model config, threadHarness

**Context index**:
An explicit, recoverable view of fleet state that replaces bulky observations and ask bodies with their lookup method and parameters; it preserves decisions and lifecycle metadata and grants no authority.
_Avoid_: brief, summary

**Exchange**:
A run of owner messages and answers that share one session, ending when that session goes cold or grows past its limit.
_Avoid_: conversation, chat

**Rotation**:
Ending a session and starting a fresh one, given a handoff, without the owner changing where they talk.
_Avoid_: reset, clear, compaction

**Handoff**:
What a fresh session receives to continue its predecessor's work: role, fleet state, memory document, and either the tail of the exchange or the note a thread's outgoing session wrote.
_Avoid_: summary, recap, context dump

**Project**:
A scope of work with its own goal, repositories, standing instructions and memory document, under which threads run.
_Avoid_: workspace, space, initiative

**Thread**:
One task carried by successive sessions in its own worktree or folder, named by a slug unique among its project's live threads; it sleeps while it waits on someone else (no session and no pane while it sleeps, whatever its harness), and ends when its task is resolved, unlike an agent's permanent role.
_Avoid_: job, subagent

**Coordinator thread**:
A top-level thread or discussion, working or blocked, that splits its topic into worker threads in any project and chains their steps; it acts as the owner for its own topic, answers its workers' questions, runs the owner's commands, and escalates only what none of its sources holds.
_Avoid_: lead agent, orchestrator

**Worker thread**:
A thread that a coordinator thread starts for one PR or ticket of a larger topic, in any project and on its own harness; it carries its own worktree, PR and wakes, reports its state back to its coordinator, and starts no thread of its own (at most 8 open per coordinator).
_Avoid_: subagent, child job

**Queue**:
A named list of thread starts that the daemon runs first in, first out, while fewer than its cap (1 to 8) of the threads it started are starting, working or blocked (or sleeping, in a held queue); each item keeps the starter recorded when it was queued, and is cancelled when that starter can no longer start it.
_Avoid_: backlog, scheduler, job queue

**Specialist**:
A named, permanent agent that knows one code domain or function; the interlocutor consults it, it takes the events on its repos that no thread or automation rule takes, starts and follows its own threads, and never writes code itself; it acts as the owner, and speaks to the owner through the interlocutor unless it has its own exchange.
_Avoid_: bot, persona, domain agent, lead

**Routing line**:
A specialist's one-line description of the work it knows, which the interlocutor reads to choose whom to consult.
_Avoid_: bio, persona, tagline

**Handover**:
Its coordinator, the interlocutor or the owner ends an idle thread's session and starts a fresh one in the same worktree, maybe of another harness, with the next step of the same task; the new session starts from the handoff note.
_Avoid_: rotation (same harness, same pane), restart

**Relay**:
A thread that plans on one profile and that the daemon hands over to another profile once its `PLAN.md` is READY, a plan adversary of another model family approved that exact text and the owner said go, or the project's relay `go: auto` skipped that ask (and also hands over a plan contested twice, with its findings).
_Avoid_: pipeline, auto-handover

**Follow-up profile**:
A project's `followUpProfile`: the profile a new session runs on when a wake for a review comment or a failed or passed check starts it, on a thread with the same harness kind and model family, and the profile of a fix thread started from a PR event.
_Avoid_: wake profile, fix profile

**Discussion**:
A thread with no code where the owner works through a design at length, ending with a report and changes to the project's memory document; the owner or the discussion itself ends it.
_Avoid_: brainstorm, meeting, design session

**Memory document**:
The durable facts an agent or a project keeps, given to each new session and changed only through the daemon; with fleet state, the only continuity there is.
_Avoid_: notes, history, context

**Shared memory**:
The memory document every agent reads, holding durable facts that cross domains; one specialist, `ops`, proposes its lines, and the decider or the owner approves them.
_Avoid_: company brain, knowledge base, wiki

**Daemon**:
The single process that owns the fleet storage and decides when every agent, thread and session runs; it never reasons.
_Avoid_: server, host, backend

**Owner**:
The human the fleet works for. The interlocutor, the decider, the coordinators and the specialists act as the owner for what fleet, memory, Linear, GitHub and the code can answer; every decision records who made it. The owner answers what is escalated.
_Avoid_: user, admin

**Breaker**:
The rule that stops waking a thread or agent after repeated wakes for the same cause without progress, and asks the owner a question instead; a `stop` answer holds that cause for good.
_Avoid_: retry limit, budget, quota

**Decider**:
A one-shot run of the interlocutor's agent, every 30 s, that decides at most 10 items waiting for the owner: open questions, pending proposals, unknown effects, kept worktrees no retry can clean, groups of failed threads.
_Avoid_: triager, approver

**Escalation**:
Handing an open question to the owner, once, rephrased with a recommendation (`fleet escalate`). It puts the question in Needs you and sends a notification.
_Avoid_: ping, alert

**Topic**:
A coordinator and its workers, named by its ticket (`IDENT title`) or its slug.
_Avoid_: project, epic

**Kill switch**:
The `paused` flag that stops new ticks, asks, wakes and effects. Working panes get `esc`; owner decisions, state reads and notifications remain available.
_Avoid_: pause button, emergency stop

### Work

**Trigger**:
A rule that wakes an agent or a thread: a schedule, a poll of a source, an inbound message, or an event on a thread's own work such as a failed check.
_Avoid_: cron, hook, event

**Tick**:
One firing of a trigger, identified by a deterministic key so it is admitted at most once.
_Avoid_: run, wake-up

**Slot**:
The part of a tick's key that says what the tick is about: a local minute, a PR head commit, a mail's Message-ID.
_Avoid_: window, period

**Source**:
An external system an agent watches through polling, such as GitHub pull requests or a mailbox.
_Avoid_: integration, feed

**Routine**:
A scheduled job with an end that runs outside Fleet and leaves a run record; Fleet reads the record, shows the routine and reports its failures, missed runs and recoveries, and never starts or stops it; the owner edits a registered calendar with `fleet schedule edit`.
_Avoid_: cron job, agent, automation

**Review**:
Fleet's own read of one head of a pull request that awaits the owner's review, run one-shot by the configured review agent and reported to the owner, never posted; a review asked for from Slack is another path, which posts its findings on the PR and, unless the review watcher takes it, its verdict in Slack.
_Avoid_: council, approval

**Resource**:
Something only one job may use at a time, such as a bench or a device, so the daemon queues the jobs that name it.
_Avoid_: lock, mutex, slot

**Ticket**:
A Linear issue assigned to the owner in a Todo state of a mapped team, which the daemon follows from its triage to its PR's merge.
_Avoid_: issue, card

**Triage**:
The tool-less one-shot that rates a ticket (tier, security, confidence axes) and picks its repo and branch.
_Avoid_: classification, sizing

**Shadow mode**:
A mapped project's mode in which tickets are triaged and noted, never started.
_Avoid_: dry run

**Intake project**:
The repo-less project where the coordinator threads of tickets live.
_Avoid_: inbox

**Board**:
The snapshot of what needs the owner and of topics grouped by work stage, built from fleet state without any model and read with `fleet topo`.
_Avoid_: overview, sidebar

**Cockpit**:
The owner's full-screen terminal view of the board (`fleet control`), where the owner also decides what needs them; a client of the daemon that keeps no state of its own.
_Avoid_: dashboard, TUI, board pane

**Interruption**:
A notification for a question escalated or unanswered for 15 minutes (and one reminder for a plan question still open after 2 hours), a ready or approved PR, new feedback, failed CI, a merge conflict, a PR ending, or stuck/high-spend work (a blocked or idle pane, a failed thread, a stuck ticket, a thread over its time budget or a thread over its daily token threshold).
_Avoid_: alert, ping, notification

**Slack bot**:
fleet's own Slack app, run by the daemon over Socket Mode when `[slack]` is set: it posts what needs the owner to their DM, or to `[slack] channel` when set, the owner's own PRs included, takes the owner's answers, approvals and rejections from its buttons, starts threads, pauses and resolves on the owner's word, and passes the owner's other text to a one-shot of the interlocutor. Elsewhere it answers only the owner's mentions, with a run that decides nothing, unless the mention asks for a review, a ticket or an investigation, which starts a discussion, or for a fix, which hands a Linear ticket to the intake; the owner's :eyes: on a PR announcement starts its reviews too. In the PR announcement channel it posts only in an announcement's thread: the reactions and verdict reply of a review the owner asked for, and the fixed notice.
_Avoid_: Slack integration, chatbot, Hermes

**Report**:
A long piece of findings or analysis kept as a file in its project and linked from an answer or `fleet topo`, never pasted into an exchange.
_Avoid_: summary, dump, write-up

**Brief**:
What changed since the owner last looked, given when they come back after an absence; where non-urgent findings land instead of notifications.
_Avoid_: report, summary, digest, recap

**Ask**:
A request from an agent or a thread to an agent, answered by a fresh session acting as the callee with its memory document, whose result returns to the caller; the interlocutor may also ask a live thread, which answers from its own session.
_Avoid_: ping, message, call, peer ask, service ask

**Envelope**:
The metadata that travels with an ask: caller, the ask chain it belongs to, and the stack of agents already waiting.
_Avoid_: headers, metadata

### Control

**Autonomy level**:
How far an agent may go on its own for one effect tool: observe, prepare, propose, or act.
_Avoid_: permission, mode

**Effect**:
A change outside the machine, such as a comment, an approval, a merge or a sent mail. A thread pushing its own branch and managing its own PR is an exception to the proposal path, as are the daemon's Linear state update and a Slack-requested council review.
_Avoid_: side effect, action

**Proposal**:
A prepared effect, with its exact arguments, waiting for the owner's approval before it runs.
_Avoid_: suggestion, request

**Question**:
A choice a thread or agent asks through the fleet, offered as options, whose answer goes back to the asker; a worker's goes to its coordinator, another to the decider, and it reaches the owner only when escalated. A thread may withdraw its own. It involves no effect, and a harness's own permission prompt is not one.
_Avoid_: prompt, request, ask

**Decision queue**:
The one ordered list of open proposals and questions waiting for a decision.
_Avoid_: inbox, todo, notifications

**Draft**:
Text an agent prepares at the `prepare` level, such as a reply; it becomes a proposal only when the tool is at `propose`.
_Avoid_: proposal, suggestion

**Approval**:
The yes or no on one proposal, given by the owner or whoever acts as the owner, on its arguments, not on its summary.
_Avoid_: validation, confirmation

**Shows line**:
The one line that states a decision, a memory proposal's text or a question and the chosen option, a long question flattened and cut at 300 characters; `--shows` is optional and checked against it when given.
_Avoid_: summary, preview

**Reconcile**:
Looking for an effect's marker at its target before running it again, so a crash never makes it run twice.
_Avoid_: retry, dedupe

**Desktop mission**:
The ticket or root thread behind a work topic. Its work id groups agents and journal entries across session changes. A deleted thread can leave an incomplete link.

**Journal cursor**:
The database epoch, highest issued sequence and fingerprint of that boundary. A reading position never resolves a decision.

**PR verification**:
An observation names its mission, repository, PR, tested head, scenario, author and method. The tested comparison commit is historical data. A push leaves past observations readable. It requires fresh checks for the new head. The owner separately approves sharing a capture pair and replacing the verification section. Keeping captures on a separate ref avoids changing the head under test. Each external write has a durable intent and requires readback after an uncertain result.

**Outgoing review request**:
The owner confirms an exact Slack audience, message, follow-up scope and verified PR revision. Keep a separate delivery record because the ordinary Slack writer may retry when history is empty. A missing acknowledgement leaves this post uncertain until proven. Only a delivery can activate the scope. Withdrawal is permanent and preserves history. Incoming reviews of colleagues' PRs remain separate.

### Surfaces

**Client**:
Any surface that reads fleet state or submits to it through the daemon, never through the storage.
_Avoid_: UI, frontend

**Channel**:
A client that reaches the owner away from the terminal. The daemon's opt-in Slack bot is the current channel.
_Avoid_: notifier, transport

**Delegated review round**:
A confirmed scope binds a mission grant and exact Slack destination to an owner PR. The daemon owns the GitHub reply and reminder receipts. Workers report dispositions for stable source versions. A new head changes the evidence required for the round without creating a reason to remind. Owner decisions advance the minimum evidence sequence, even on an unchanged commit. Receipt keys survive thread cleanup and distinguish recorded intent from proven delivery.
