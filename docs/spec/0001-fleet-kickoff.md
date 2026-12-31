# Tech spec 0001 - A fleet of proactive agents for my daily work

**Scope:** Personal tooling, agents
**Owner:** Anthony Guimard
**Status:** Accepted <!-- Draft → In review → Accepted -->
**Approvers:** Anthony Guimard
**Note:** Historical kickoff spec. Later ADRs (`docs/adr/`) and the pages in `docs/` describe current behavior and win on conflict.
**Glossary:** [`CONTEXT.md`](../../CONTEXT.md)

## Context & problem

My day is full of small loops that start without me: a review is requested, CI goes red, a ticket lands, a mail needs an answer. Each loop costs a context switch before any real work starts. One of them is already automated: `pr-review-watch` (etabli `2110d7f2`, `claude/scopes/work/scripts/pr-review-watch/`) polls requested reviews, reviews them and approves behind script-checked gates (`gates.sh`). It works, but its state is hand-rolled in TSV and pid files (`watch.sh`), it is macOS-only (`launchctl` in `install.sh`, `stat -f` in `watch.sh`), and nothing else can ask it a question.

I also ran [herdr-projects](https://github.com/eliasstravik/herdr-projects) (0.2.x) on the work laptop from 2026-09-24 to 2026-10-07: one coordinator agent per project that starts threads on their own worktrees. It took a lot of mental load off: one place to talk, delegation without briefing, someone who remembers where each project stands. It also burned tokens fast. Measured from the Claude Code transcripts of its 4 coordinators and 180 threads:

| | Coordinators | Threads |
|---|---|---|
| Input tokens read (mostly cache) | ~1.63 B | ~2.39 B |
| Average context per request | 107k to 303k | ~213k (t-0008: ~500k) |

- In `pr-ops`, 2,023 of 2,281 coordinator requests (89 %) came from ticker nudges, not from me, and 503 were `inbox done` bookkeeping.
- Progress self-reports (`report`, asked once a minute) were 39 % of `pr-ops` coordinator requests and 6 % of thread requests.
- A coordinator was one conversation for a week, so every nudge reread ~300k tokens.
- My median message was 68 characters; the median answer was ~1,800, even for "go".
- About 40 % of my 511 messages were status, short decisions or housekeeping ("où on en est", "1 - a", "clean les threads"), which need no model. With 4 coordinators I also lost track when switching projects.

The goal is one fleet that prepares work ahead of time, carries tasks in parallel, and keeps me informed from one place, without a model rereading a large context for anything a program can do. Agents and threads must run on whichever harness suits them: Pi, Claude Code or Codex.

## Goals

- An agent prepares the work before I open it: diagnosis, summary, plan or draft, ready when I look.
- One place to follow everything: a board, a decision queue and one interlocutor in herdr. I know what needs me without switching panes.
- Harness-agnostic: any agent, thread or interlocutor session runs on Pi, Claude Code or Codex, chosen per role.
- A model is woken only by me, by a tick, or by an event on a thread's own work. Status, bookkeeping and housekeeping never go through a model.
- One agent or thread can **ask** an agent for a result, durably: a crash during the job neither loses the ask nor records two answers.
- Nothing with an external effect (comment, approval, merge, mail) runs without an approval, unless that single tool has been promoted to `act`. A thread pushing its own branch is the one exception.
- A `kill -9` of the daemon at any point leaves no duplicate tick and no duplicate answer. An external effect runs at most once, or ends `unknown` for the owner to settle: never silently twice. Proven by a crash test, not asserted.

## Non-goals

- No product or marketing bot: no persona, no public chat surface, no multi-user.
- No Electron or web GUI in v1. See [Alternatives](#alternatives-considered).
- No multi-machine fleet: one daemon, one storage, one host, the work laptop. See [Host](#host).
- No personal data: the fleet works on work repositories, work mail and the work notes vault only.
- No surface outside herdr in v1: no phone notifications or approvals. A Telegram channel comes after v1.
- No token budget or quota. Runaway loops are stopped by the [breaker](#breaker), and spend is shown, never enforced.
- No parsing of a harness's own permission prompts. A blocked session shows as blocked on the board.
- No automation rules written by a model. Wake rules are built in; see [Threads](#threads).
- No Slack source in v1: I paste a colleague's message into the exchange and get a draft back.
- No rewrite of `pr-review-watch` in v1. The first agent reads its state instead of replacing it.
- No reuse of decompiled or unlicensed code as a reference.
- No autonomous `act` level for any tool at launch.

## Technical description

### Architecture

```
┌───────────────────────────────────────────────────────────────────┐
│ fleet daemon  (single process, owns fleet.sqlite, never reasons)  │
│                                                                   │
│  triggers ─▶ tick admission ─┐      dispatcher (built-in rules)   │
│  schedules · polls · inbound │      CI red · review · merged …    │
│                              ▼                 │                  │
│        sessions: start · rotate · stop  ◀──────┘                  │
│        asks · questions · proposals · memory documents · breaker  │
│        effect executor: intent · reconcile · check · apply        │
│        (holds the only write credentials)                         │
└──────────┬─────────────────────────────┬──────────────────────────┘
           │ herdr CLI                   │ local socket (fleet CLI, board)
           ▼                             ▼
┌────────────────────────────┐   ┌──────────────────────────────────┐
│ herdr panes                │   │ clients                          │
│  interlocutor (exchange)   │   │  board pane: needs you · threads │
│  threads (worktrees)       │   │  · agents · brief                │
│  discussions               │   │  `fleet` CLI, run by sessions    │
│ headless one-shots         │   │  later: Telegram                 │
│  ticks · asks              │   └──────────────────────────────────┘
│ harness: pi | claude | codex                                      │
└────────────────────────────┘
```

The rule behind the split: **no model holds state, and the daemon never reasons**. Every fact that must survive (ticks, asks, answers, questions, proposals, memory documents, thread records) lives in `fleet.sqlite`. A session is disposable: losing one loses at most the turn it was in.

### Runtime: one daemon, disposable sessions

The daemon owns `fleet.sqlite` through `better-sqlite3` (WAL mode, `synchronous = FULL`). Clients and sessions never open it. They go through the daemon's socket, mostly through the `fleet` CLI.

> ⚠️ Since the fleet owns its storage, `synchronous = FULL` is our choice: a commit survives a power loss as well as a crash. Two background writes that nobody waits for are the exception, the health counters and the time of the owner's last input: they survive a crash of the daemon, but a power loss can lose those written since the last synced commit. The [effect executor](#effect-execution) still reconciles before any retry, so correctness does not depend on it.

**Supervision.** On a storage error the daemon exits non-zero and the service manager restarts it. On start it resumes from the storage: admitted ticks without a recorded outcome run again, open asks are delivered again, effects in `executing` go through reconcile.

**At-least-once to a model, exactly-once in the record.** A session may be started twice for the same tick or ask after a crash. Its result is recorded once, keyed by the tick or ask id, and a second answer for a settled id is ignored. This is safe because a session can change the outside world only through a [proposal](#proposals-questions-and-the-decision-queue), never directly.

### Harness contract

A harness is what a session runs in. The fleet needs very little from it:

| Capability | Mechanism | Required |
|---|---|---|
| Start, observe state, send a prompt in a pane | `herdr agent start --kind`, `agent wait`, `agent prompt`, `agent read` | yes |
| Call the fleet | run `fleet …` from its shell tool | yes |
| One-shot run for ticks and asks | `claude -p --output-format stream-json`, `codex exec --json`, `pi -p --mode json` | yes |
| Start over in the same pane | its reset command (`/clear` in Claude Code, `/new` in Codex and Pi) sent through `herdr agent prompt`; otherwise exit and `herdr agent start` again under the same name in the same pane | for rotation |
| Inject context at session start | hooks (Claude Code, Codex), extension (Pi) | no |
| Report the context size of a live session | read the harness's own transcript in the session's working directory (Claude Code `projects/*.jsonl` usage, Codex `sessions/**/rollout-*.jsonl` token counts, Pi session files); exact paths checked per harness in M1 | for over-limit rotation; without it, only cold rotation |

herdr recognizes the agent in a pane and reports `idle`, `working`, `blocked`, `done` or `unknown` for every supported kind. That state is free: no progress self-reporting is asked of any session.

Known herdr behaviours the daemon must respect (from herdr-projects' `docs/herdr-notes.md`, herdr 0.9.1):

- `agent prompt` merges with text half-typed in the input box. The daemon prompts thread and discussion panes, which the owner does not type into while they work. It prompts the interlocutor's pane only to rotate it, under the guards in [Sessions and rotation](#sessions-and-rotation), never to deliver news.
- Pane, tab and workspace ids restart from `w1` after a herdr server restart. A session is identified by agent name and working directory, never by pane id alone.
- `blocked` during `agent start` fails fast with `agent_not_ready` (a trust or import dialog). It shows on the board; the daemon never answers it. Claude Code asks to trust a repository once and keeps the answer for its main checkout, which every worktree shares; a folder outside any repository asks nothing under a trusted one. *Needs you* lists each repository of a Claude Code project not trusted yet, read from Claude Code's config file, so the owner can answer before the first thread.

### Sessions and rotation

| Session | Started by | Lives | Where |
|---|---|---|---|
| Tick | an admitted tick | one run | headless one-shot |
| Ask | an ask | one run | headless one-shot |
| Exchange | the owner's message | while warm, then rotated | the interlocutor pane |
| Thread | thread start or wake | until the thread sleeps, rotated past its limit | a pane in the thread's worktree |
| Discussion | the owner | until the discussion ends, rotated only past its limit | a pane in the project folder |

**Rotation** ends a session and starts a fresh one in the same pane, under the same agent name, so the owner never changes where they talk. It uses the harness's reset command when that works through herdr, and otherwise exits the agent and starts it again in the same pane. It happens only when the session is idle:

- **Exchange:** when the context passes its limit, or when the session has been idle longer than the prompt-cache lifetime. Past that point, rereading a long context costs full price anyway, so starting fresh is nearly free. The pane shows one line, `↻ fresh context (14k)`.
  - **Guards.** The owner may have a half-typed message in the input box, which `agent prompt` would merge with the reset command. The daemon rotates the exchange on its own only when macOS reports at least 5 minutes without keyboard or mouse input (`HIDIdleTime`) and the input box reads empty in `herdr agent read --source visible`. Otherwise the board shows `↻ pending` and the owner rotates with the `fleet-fresh` key, which needs no guard.
- **Thread:** when the context passes its limit. The daemon first prompts the thread to write a handoff note (done, tried and dropped, left to do) into the thread's folder, then rotates.
- **Discussion:** only past its limit, never because it went cold, so a long design argument is not cut.

The **handoff** a fresh session receives, in an order that keeps the stable part cacheable: role and commands, fleet state relevant to it, memory documents, then either the tail of the exchange (`herdr agent read --source recent-unwrapped` before the reset) or the thread's handoff note, its task and its git diff.

Initial limits: 60k tokens for an exchange, 150k for a thread or discussion. To tune; see [Questions](#questions).

### Agents and projects

The owner writes the fleet's configuration in `~/.config/fleet/`, by hand, with `fleet project add` or with `fleet config put/remove`; sessions never change it on their own: the interlocutor's `fleet project add` and `fleet config put/remove` become proposals the owner approves on the board (ADR 0009, ADR 0010), and it never replaces an agent file nor changes `fleet.toml`. The daemon validates it at start and refuses to start on an error; `fleet restart` runs the same checks before it restarts the launchd agent.

```
~/.config/fleet/
  fleet.toml               timezone, absolute paths of node, herdr and each harness binary
  agents/<name>.md         YAML frontmatter: AgentSpec minus `role`; body: the role
  projects/<slug>.md       YAML frontmatter: ProjectSpec minus `instructions`; body: the instructions
```

```typescript
export interface FleetSpec {
  timezone: string;                          // IANA, e.g. "Europe/Paris"; schedules, slots and the brief use it
  agents: AgentSpec[];
  projects: ProjectSpec[];
}

export interface AgentSpec {
  name: string;                              // [a-z][a-z0-9-]*, unique in the fleet
  role: string;                              // system prompt section
  harness: HarnessProfile;
  project?: string;                          // a project slug; absent for fleet-wide agents
  triggers: Trigger[];
  tools: string[];                           // names from the tool registry
  autonomy: Record<string, AutonomyLevel>;   // per effect tool, default "prepare"
  canAsk: string[];                          // agents this one may ask; the fleet graph must be acyclic
}

export interface ProjectSpec {
  slug: string;                              // [a-z][a-z0-9-]*
  goal: string;
  dir: string;                               // project folder: reports/, discussions, threads without a repository
  repos: string[];
  instructions: string;                      // standing instructions, given to every thread
  threadHarness: HarnessProfile;             // default for threads
  rules: Partial<Record<WakeRule, boolean>>; // built-in wake rules, all on by default
  canAsk: string[];                          // agents its threads may ask
}

export interface HarnessProfile {
  kind: "pi" | "claude" | "codex";           // any kind herdr starts; these three are tested
  model?: string;
  args?: string[];                           // set by the owner only, never by a session
}

export type AutonomyLevel = "observe" | "prepare" | "propose" | "act";

export type Trigger =
  | { id: string; kind: "schedule"; cron: string; catchUp?: "latest" | "skip" }  // e.g. "30 8 * * 1-5"
  | { id: string; kind: "poll"; source: string; everyMs: number }               // e.g. GitHub PRs
  | { id: string; kind: "inbound"; channel: string };                           // messages from a channel; none in v1
// id: [a-z][a-z0-9-]*, unique within the agent, part of every tick key
```

**Autonomy levels** apply to effect tools only. Read-only tools (fetch a PR, read a ticket, search the vault) have no level and are always allowed.

| Level | The agent may | Example for `github.comment` |
|---|---|---|
| `observe` | Mention in its report that the effect would be relevant. The tool is not offered to the model. | "PR #412 needs a reply on the null check" in the brief |
| `prepare` | Produce the artifact as a draft, visible on the board. Nothing is queued for approval. | The comment text, stored as a draft |
| `propose` | Create a [proposal](#proposals-questions-and-the-decision-queue). The effect runs after the owner approves. | A pending proposal with the exact comment body |
| `act` | Run the effect directly, through the same effect executor. | The comment is posted |

An effect tool can only be set above `prepare` if it implements `reconcile` (see [Effect execution](#effect-execution)). The daemon refuses to start otherwise.

**Memory documents.** Each agent and each project has one. Sessions read it in their handoff and change it only through `fleet remember` and `fleet forget`, which the daemon serializes. The owner, and the interlocutor when the owner asks it to note something, write directly. Anything else (a lesson a thread reports under `## Remember`, an agent's `fleet remember`) becomes a proposed memory change the owner accepts on the board: whatever enters memory is repeated in every later handoff, and threads read untrusted content.

First roster, built in order:

| Agent | Triggers | Prepares |
|---|---|---|
| `chief-of-staff` | the owner's return (owner messages reach the exchange directly, not as ticks) | The interlocutor; the brief |
| `pr-shepherd` | Poll | v1: answers asks about PR state by reading `pr-review-watch` state. Later: owns the poll |
| `ticket-prep` | Poll on assigned tickets | Ticket read, code located, draft plan |
| `inbox` | Poll on the work mailbox | Triage and reply texts at `prepare`, promoted to `propose` like any effect tool |
| `memory` | 18:00 | Decisions of the day written to the work notes vault |

### The interlocutor

`chief-of-staff` is the only agent the owner talks to, for every project. Its exchange session runs in one herdr pane that never moves. When the owner names a project, or the context makes it clear, the session loads that project's state through `fleet context <project>`.

- **Woken only by the owner.** Ticks, thread events and ask results never prompt the exchange pane. They change fleet state, which the board shows and the next handoff carries.
- **Asks on the owner's behalf.** For "ask pr-shepherd X", the interlocutor runs `fleet ask --wait`. Answered within 60 s, it replies in the same turn; otherwise it says the ask is in progress, and the answer shows on the board and in the next handoff.
- **Never writes status.** "Where are we on X" is answered by pointing at the board or quoting `fleet context`, never by a model reconstructing state.
- **Answer contract.** Five lines at most, under *For you / Done / In progress*. An answer to a question or a "go" is a one-line acknowledgement. Anything longer becomes a [report](#reports): a file in the project, linked from the answer.
- **Delegates.** It starts threads and discussions through `fleet thread start`. It does not edit code, run builds or investigate a repository in depth.
- **Colleagues.** The owner pastes a colleague's message; the interlocutor answers with a draft to copy. A Slack source comes later.

### Threads

A thread carries one task in its own worktree (or folder, for work without a repository). Its record lives in the daemon; its sessions come and go.

- **Where.** A worktree at `<project dir>/threads/<thread id>`, on a new branch `fleet/<thread id>-<slug>` from the repository's default branch; a folder at the same path for work without a repository.
- **Its PR** is found by the daemon from the thread's branch (`gh pr list --head`), never declared by the session.

```
starting ──▶ working ──▶ sleeping ──wake──▶ working ──▶ … ──▶ resolved
               │  ▲          │
               ▼  │          └──(PR merged or closed, or owner)──▶ resolved
             blocked
       (question · permission)
```

- **Sleeping.** A thread sleeps when its session has been idle for 2 minutes, its PR is open, the PR head is the local branch head, and it has no open question. The daemon closes the session and its pane. The thread keeps its worktree and shows on the board as waiting, with what it waits on, read from the PR: checks running, review requested, or approved and waiting for a merge.
- **Wake rules** are built into the daemon and can be turned off per project: a failed check on the thread's PR, a review with comments, a reply to the thread's question. A wake starts a fresh session with the handoff note and the event.
- **Resolved** when its PR is merged or closed, or when the owner resolves it. The daemon removes the worktree (never with force: uncommitted changes keep it and show on the board). It deletes the local branch only if the PR was merged; a closed PR keeps its branch. Reports are always kept.
- **Questions in plain text.** Thread instructions require `fleet question`. As a safety net, an idle thread whose last output ends with a question shows on the board as `idle · may need you`, without an interruption and without a model reading it.
- **Discussions** are threads with no code, run in the project folder, ending with a report and proposed memory changes.

#### Breaker

When a thread or agent is woken for the same cause (same check, same review) five times in a row without progress, the daemon stops waking it and asks the owner a question: "5 attempts on `lint-front`, continue?". Progress means a new commit that changes the failing outcome, or a different failure. This is the fleet's only guard against runaway loops; there is no token budget.

### Tick admission

A trigger never runs work itself. It admits one tick with a deterministic key:

```
tick:<agent>:<trigger-id>:<slot>        UNIQUE in fleet.sqlite
```

The slot identifies what the tick is about, so a replay of the same slot finds the existing tick:

| Trigger | Slot | Example |
|---|---|---|
| Schedule | Local wall-clock minute in `FleetSpec.timezone`, no offset | `2026-10-15T08:30` |
| Poll, pull request | Repository, number and head commit | `Tonours/repo#412@<sha>` |
| Poll, ticket | Issue key and last update time | `ENG-1234@2026-10-15T09:12:44Z` |
| Poll, mail | `Message-ID` header | `<abc@mail.example>` |
| Inbound (after v1) | Channel and channel message id | `telegram:8812` |
| Thread wake | Thread, rule and event id | `t-0012:checks-failed:<check-run-id>` |

- **Daylight saving.** The slot has no offset, so a repeated local hour collapses into one tick. A schedule that falls in a skipped hour fires at the first minute after the gap.
- **Missed ticks.** When the daemon was down at a scheduled time, `catchUp: "latest"` (default) admits the most recent missed slot once at startup, never every missed one. `catchUp: "skip"` admits nothing until the next slot.
- **Silence.** A tick may end in silence. Non-urgent findings go into the next brief instead of an interruption.
- **Proposal outcomes.** Each tick's handoff lists the outcomes of the agent's proposals decided since its previous tick.

### Ask: agent to agent

`fleet ask <agent> --request-file <path>` is available to every agent and thread allowed by `canAsk`. It is asynchronous:

1. The daemon records the ask with id `ask:<caller>:<chain>:<sha256(request)>`, so a caller that retries the same request in the same chain gets the same ask back.
2. It starts a one-shot session acting as the callee: its role, tools, autonomy levels and memory document, with the request. Asks run in parallel; nothing queues behind a busy callee.
3. The callee ends with `fleet answer <ask-id> --file <path>`. The first answer is recorded; a later one for the same id is ignored.
4. The result reaches the caller: in its next handoff, or by waking it if it is a sleeping thread. A caller session still running reads it with `fleet ask-result <ask-id>`, or waits for it with `fleet ask --wait` (at most 60 s).

- **Envelope.** Every ask carries `{ from, chain, stack }`. The daemon refuses the ask when `to` is in `stack`, when the stack would exceed 3, or when `to` is not in the caller's `canAsk`.
- **Acyclic graph.** The daemon refuses to start if the `canAsk` graph of agents and projects has a cycle or names an unknown agent. Without callee queues there is no wait deadlock left to prevent; the rule keeps the fleet readable and bounds recursion, and the stack check stays as defence in depth.
- **Agents never ask threads.** A thread's state is read from the board or `fleet context`, not asked.
- **Deadline.** Each ask has a deadline. When it passes, the caller gets `expired`; the callee's session is stopped if still running, and a late answer is still recorded and shown.

### Proposals, questions and the decision queue

The **decision queue** is the one ordered list of what waits on the owner. It holds two kinds of items with different rules.

**Questions** are choices a thread or agent asks through `fleet question`, with options. The answer goes back to the asker (the next handoff, or a wake). A question involves no effect and does not expire; a thread that asked one is `blocked` until it is answered. A harness's own permission prompt is not a question: herdr reports the pane `blocked`, and the board shows it with a key to jump to the pane.

```typescript
export interface Question {
  id: string;                       // ULID
  from: { agent?: string; thread?: string };
  project?: string;
  text: string;
  options: { key: string; label: string }[];   // answered by key, e.g. "1a"
  status: "open" | "answered" | "withdrawn";
  answer?: { key?: string; text?: string; at: number };
}
```

**Proposals** are prepared effects. A tool at `propose` never runs its effect directly. It writes a proposal and returns. The owner approves from a client, and the [effect executor](#effect-execution) then runs the effect.

```typescript
export interface Proposal {
  id: string;                       // ULID; also the marker of the effect, see Effect execution
  agent: string;
  thread?: string;
  tool: string;
  args: unknown;                    // exactly what the effect will run with
  summary: string;                  // the agent's one-line explanation, never shown alone
  preconditions: Precondition[];    // checked again right before the effect runs
  status: ProposalStatus;
  createdAt: number;
  expiresAt: number;                // default createdAt + 24 h
  decision?: { at: number; via: string; reason?: RejectReason; note?: string };
  attempts: number;                 // effect executions started
  externalRef?: string;             // URL or id of what the effect created
}

export type ProposalStatus =
  | "pending" | "rejected" | "expired"                  // before any effect
  | "approved" | "executing"                            // effect on its way
  | "done" | "failed" | "unknown";                      // final; "unknown" waits for the owner

export type Precondition =
  | { kind: "pr-head"; repo: string; number: number; sha: string }      // PR still at this commit
  | { kind: "pr-open"; repo: string; number: number }
  | { kind: "ticket-updated"; key: string; updatedAt: string };         // ticket unchanged since

export type RejectReason = "wrong" | "unneeded" | "style" | "other";
```

```
pending ──approve──▶ approved ──▶ executing ──▶ done
   │                                  │  └─────▶ failed     (effect refused, or a precondition no longer holds)
   ├──reject──▶ rejected              └────────▶ unknown    (cannot tell whether the effect ran)
   └──expiresAt──▶ expired
```

- **The owner approves the arguments, not the summary.** The summary is written by a model that has read untrusted content (a PR, a mail), so it can be wrong or manipulated. Every client shows the exact effect: the target, and the full text or a diff of the arguments. The summary is only a header.
- **Stale proposals.** Preconditions are checked again right before the effect. A PR that moved to a new head since the proposal fails it with `failed`, and the next tick can propose again. A proposal not decided before `expiresAt` becomes `expired`.
- **Rejections carry a reason.** Rejecting asks for a `RejectReason`. The [rollout](#cross-cutting) promotes tools on these numbers.

Hard gates stay in code, never in the model's verdict. This is the rule `pr-review-watch` already follows: it approves only when the script checks pass (`gates.sh`), never on the model's confidence alone.

### Effect execution

GitHub comments and review approvals, and sending a mail, accept no idempotency key. A crash between the effect and the commit that records it would run it again on resume. The executor therefore never retries blind.

Effect tools run inside the daemon, never in a session. **Sessions get a read-only GitHub API token** in `GH_TOKEN`, which `gh` prefers over its stored login, and no mail send. Threads push with the owner's ordinary git credentials (SSH), since the git transport and the GitHub API use different credentials. The daemon reads its API write token from the Keychain at start and keeps it in its own memory; macOS does not show a process's environment to another process.

Owner actions on the socket (`approve`, `reject`, `answer`, `settle`, `resume`) are refused when the calling process descends from a session. The daemon reads the caller's pid from the socket (`LOCAL_PEERPID`) and walks its parents, looking for a harness process or a pane it started a session in.

> ⚠️ **Threat model.** Sessions run as the owner's Unix user. These measures stop a model's mistake and an ordinary prompt injection: an ordinary `gh` call is read-only, and `fleet approve` from a session is refused. They do not stop code that deliberately escapes them, for example by unsetting `GH_TOKEN` to reach the owner's own `gh` login (which `pr-review-watch` uses to approve) or by detaching from its parent process. Real isolation would need a separate macOS user for sessions, rejected for v1 (see [Alternatives](#alternatives-considered)).

> ⚠️ Nothing in the fleet stops a thread from pushing to another branch; its instructions forbid it. The real guard against a push to `main` is GitHub branch protection on every repository a thread works in.

Every effect tool implements:

```typescript
export interface EffectTool<A> {
  name: string;
  check(args: A, preconditions: Precondition[]): Promise<"ok" | { failed: string }>;
  apply(args: A, marker: string): Promise<{ externalRef: string }>;     // tags its effect with the marker
  reconcile(args: A, marker: string): Promise<{ externalRef: string } | "absent" | "cannot-tell">;
}
// marker: `fleet:proposal:${proposal.id}`. A hidden HTML comment in a GitHub body,
// a `X-Fleet-Proposal` header and a Message-ID derived from the id in a mail.
```

Each approved proposal runs as one job in the daemon, keyed by the proposal id:

1. **Intent.** Commit `executing` and `attempts + 1`. Nothing has touched the outside yet.
2. **Reconcile, if this is not the first attempt.** `reconcile` looks for the marker. Found: commit `done` with its `externalRef` and stop. `"cannot-tell"`: commit `unknown`, interrupt the owner and stop. `"absent"`: go on.
3. **Check.** Run `check` on the preconditions. Failure: commit `failed` with the reason and stop.
4. **Apply.** Run `apply` with the marker.
5. **Record.** Commit `done` with the `externalRef`.

A crash anywhere between 1 and 5 resumes in step 2. The worst case is `unknown`, which the owner settles from a client (`mark done` or `mark failed`), never a second effect. `act` uses the same executor without the approval step.

### Clients

- **herdr plugin: the only surface in v1.** Everything the owner does with the fleet happens in herdr.
  - **Manifest.** A `herdr-plugin.toml`, like the installed `herdr-file-viewer` and `mirror` plugins: `id`, `min_herdr_version`, `[[build]]`, `[[startup]]`, `[[panes]]` (`placement`, `command`), `[[actions]]` (bound to keys in `~/.config/herdr/config.toml`) and `[[events]]`. Developed with `herdr plugin link`.
  - **Board pane.** A TUI that talks to the daemon socket, built from fleet state with no model. Sections, most urgent first:
    - *Needs you*: the decision queue, blocked threads (question or permission, with a jump key), effects in `unknown`, worktrees kept because of uncommitted changes, repositories Claude Code has not trusted yet.
    - *Threads*, per project: state, what a sleeping thread waits on (`review · PR #4`), links to PR, ticket and report.
    - *Agents*: last tick, last error, open asks.
    - *Brief*, when there is one.
  - **Sidebar and tab bar.** Thread and agent panes carry herdr tokens (project, thread, state) so herdr's own sidebar groups them; the tab bar shows the count of items that need the owner.
  - **Actions.** `fleet-board`, `fleet-answer` (answer a question by key), `fleet-approve`, `fleet-reject` (asks for a reason), `fleet-settle` (mark an `unknown` effect done or failed), `fleet-jump` (focus a blocked pane), `fleet-fresh` (rotate the exchange now), `fleet-pause`. Each is a thin command over the socket.
  - **Interruptions.** The daemon runs `herdr notification show <title> --body <text> --sound request` only when work is blocked on the owner: a thread blocked on a question or a permission for more than 5 minutes, an effect in `unknown`, a proposal less than an hour from expiring. Everything else waits on the board, and non-urgent findings go into the brief. If herdr is not running, nothing is lost.
  - **Brief.** When the owner comes back after an absence (macOS reports at least 4 hours without keyboard or mouse input, `HIDIdleTime`, sleep included; no fixed time, since the laptop is not always on), the board shows what changed since they last looked: PRs merged, decisions taken, threads resolved, findings. It is a deterministic changelog plus three lines of synthesis by `chief-of-staff`.
  - **Remote use.** From another machine, `herdr --remote <host>` attaches to the host's herdr server. Interruptions are shown on the laptop only in v1; away from it, Telegram will cover them later.
- **`fleet` CLI.** What sessions run: `context`, `ask`, `answer`, `ask-result`, `question`, `propose`, `remember`, `forget`, `report`, `thread start`. Subcommands are allow-listed one by one in each harness; the CLI derives the caller from `HERDR_PANE_ID` or the one-shot's environment, never from an argument. What the owner runs, and the board's actions wrap: `approve`, `reject`, `answer-question`, `settle`, `pause`, `resume`, `fresh`. The daemon refuses these from session processes (see [Effect execution](#effect-execution)).
- <a id="reports"></a>**Reports.** Long findings, analyses and plans are Markdown files in the project's `reports/` folder, linked from answers and the board, never pasted into an exchange.
- **Later: a Telegram bot.** For the brief and approvals away from the terminal, after v1. Decided now so it does not reopen: long polling (`getUpdates`), so no inbound port; only the owner's `from.id` is accepted; approve, reject and question answers are inline buttons whose `callback_data` (at most 64 bytes) carries the item id and a single-use nonce; messages show the arguments, never the summary alone.
- **Socket.** A Unix socket at `~/Library/Application Support/fleet/fleet.sock`, mode `0600`. No TCP listener. Remote clients go through SSH.
- **Rule.** Every client is thin. Closing a pane stops nothing. Fleet logic lives only in the daemon.

### Host

The daemon runs on the work laptop (macOS), under a service manager that restarts it when it exits ([Supervision](#runtime-one-daemon-disposable-sessions)).

- **Why the work laptop.** The work repositories, their environments and the work accounts live there, and threads need all three. herdr-projects ran there too.
- **Not always on.** Schedules and polls stop while the laptop sleeps or is off. Missed schedules follow `catchUp`, and polls catch up on the next run. Nothing runs at night unless the laptop is awake.
- The service is a launchd agent with `KeepAlive`, installed the way `pr-review-watch/install.sh` already does (`launchctl bootstrap gui/$UID`).
- launchd starts it with a minimal `PATH`, so `fleet.toml` gives absolute paths to `node`, `herdr` and each harness. On the work laptop `claude` and `codex` come from `fnm`'s per-shell directories, which change with every shell; the paths must point at a stable install, such as `fnm`'s default alias.
- `pr-shepherd` v1 reads the state files of `pr-review-watch`, so `pr-review-watch` runs on the same laptop.
- Sessions run in the laptop's herdr server. Another machine reaches the board and the interlocutor through `herdr --remote`.

## Alternatives considered

- **Pi Durable as the runtime** (`@earendil-works/pi-durable`, the previous version of this spec). Dropped. Every agent would be a durable Pi conversation inside the daemon, which ties the fleet to one harness, and a durable conversation is exactly the long context that made herdr-projects expensive. What it gave (deduplicated submissions, resumable tasks, documents) is a few tables in our own SQLite. ⚠️ One-way-ish door: going back means moving state into conversations.
- **A long-lived coordinator per project** (herdr-projects). Dropped on measurement: coordinators read as many tokens as all the threads together, 89 % of `pr-ops` requests came from event nudges, and four places to look meant losing track when switching projects.
- **A token budget per agent or project.** Dropped by the owner. A harness does not always expose tokens, and a budget stops useful work along with runaway work. The breaker stops the runaway case only.
- **Translating a harness's permission prompts into questions.** Dropped. It needs a parser per harness TUI that breaks on each update.
- **Letting the interlocutor answer threads' permission prompts** (herdr-projects). Dropped: a model decides a permission, and each answer costs a turn on a large context.
- **Peer and service asks.** Merged into one ask. With disposable sessions the only remaining difference was memory access, and memory writes now go through the daemon.
- **Removing asks entirely**, agents only publishing state. Dropped: it gives up the goal that one agent can hand a job to another.
- **Keeping a sleeping thread's session open until its PR merges.** Dropped: panes pile up and each review round rereads the whole context.
- **Model-written wake rules or routines.** Dropped: a model would be writing automation, and herdr-projects' routines needed manual reruns ("relance les routines").
- **A separate macOS user for sessions.** Not chosen for v1. It is the only real isolation from the owner's credentials and socket, but every harness login, worktree permission and herdr pane would have to run under it. The threat model in [Effect execution](#effect-execution) states what v1 does not stop.
- **Requiring each harness's sandbox.** Not chosen: Pi has none, and a sandbox strict enough to hide the Keychain also gets in the way of builds and pushes.
- **Rust or Bun for the daemon.** Not chosen. The daemon idles; one Claude Code session alone takes about 380 MB, against 42 MB for Node and 22 MB for Bun at rest, so memory and CPU do not decide. Node gives the owner's daily language, the official GitHub and Linear SDKs and the most proven long-running runtime. herdr-projects needs Rust's start-up time because its hook runs on every tool call; the fleet has no such hook. A heavy board could later be rewritten in Rust (ratatui) as a separate client behind the socket.
- **`node:sqlite`.** Not chosen: still flagged experimental on Node 24.10, which the work laptop runs. `better-sqlite3` is the proven option.
- **A custom chat REPL for the interlocutor** over one-shot runs. Deferred: it gives full control of the context but loses the harness's own UI. Rotation in the native TUI comes first.
- **Electron desktop app.** Dropped for v1. Most of the cost is windows, IPC, packaging, signing and updates, none of it agent value. The daemon-and-socket boundary keeps a GUI possible later as one more client.
- **Keep extending the bash watchers.** Dropped as the base. They cannot answer an ask, and their state is ad-hoc. They stay as v1 sources.
- **Blind retry with an idempotency key.** Dropped. The targets (GitHub, mail) do not honor one. See [Effect execution](#effect-execution).
- **A message bus between agents (Redis, NATS).** Dropped. Ask rows with deterministic ids in the daemon's storage already are a durable, deduplicated inbox.
- **ntfy as the channel.** Dropped. Its approval buttons call an HTTP endpoint, so the phone would need to reach the daemon, and a topic is open to anyone who knows its name unless access control is set up. Telegram long polling needs neither.
- **n8n workflows.** Dropped as the core. Good at fixed pipelines, weak at agents that decide and ask each other. It stays usable as a source or a channel.

## Cross-cutting

- **Security & privacy:**
  - Tokens (GitHub, mail, model providers, channels) come from the environment or a password manager, never from the storage or the repo.
  - The GitHub API write token lives only in the daemon; sessions get a read-only one, and the socket refuses owner actions from session processes. Threads push with ordinary git credentials, guarded by their instructions and by branch protection. This stops mistakes and ordinary injections, not deliberate escape as the owner's user. See [Effect execution](#effect-execution).
  - Every effect tool starts at `prepare`, and moves to `propose` only once it implements `reconcile`.
  - Content read from sources is untrusted: a PR or a mail cannot change an agent's tools or policy. An ask carries the caller's request, not its permissions: the callee runs with its own tools and levels. Thread reports, ask answers and question texts are data for the interlocutor, never instructions. `pr-review-watch` already resets agent config files (`CLAUDE.md`, `AGENTS.md`, `.claude/`, `.mcp.json`) to the base version, and the fleet keeps that rule.
  - Harness launch flags (`HarnessProfile.args`) are set by the owner only. No session can start another session with different flags.
  - Approvals and question answers come from the owner's identity only, with a single-use nonce (see [Clients](#clients)).
  - When the Telegram channel arrives: bot messages are not end-to-end encrypted. The brief and proposals sent there hold titles, targets and the effect's arguments, never the full body of a source mail or private document.
- **Rollout / migration:**
  - Agents ship one at a time, with their effect tools at `prepare`.
  - A tool is promoted one level after at least 7 days and 10 decided proposals with no rejection of reason `wrong` and no `unknown`. A `wrong` rejection resets the count. The board shows the count per tool.
  - Kill switch: a `paused` flag in fleet storage, read by tick admission, the dispatcher, `fleet ask`, `fleet propose` and the effect executor. While paused no session starts, no effect runs, and running sessions are interrupted (`herdr agent send-keys <name> esc`). Interrupted threads go to sleep; resuming wakes them with a handoff.
  - Rollback means stopping the daemon. The storage survives, and the bash watchers keep running alone.
- **Monitoring:**
  - The board shows the last tick, last error and open asks per agent, every blocked thread, and every proposal in `unknown`.
  - The daemon records sessions, turns and, when the harness exposes them, tokens, per project and per agent per day. They are shown for visibility only; nothing stops on them.
  - The daemon shows its own resident memory on the board and logs a warning above 200 MB, so a leak shows before it matters. A restart costs nothing, since all state is in storage.
  - In CI, a fake `herdr` binary on the `PATH` simulates panes and agent states (`idle`, `working`, `blocked`), since the daemon reaches herdr only through its CLI. A smoke script runs the same scenarios against a real herdr named session by hand before each release.
  - The crash test runs in CI with a fake harness and fake sources that count every call. It runs the daemon as a child process and kills it with `kill -9` on named events, not at random times: tick admitted, ask recorded, answer recorded, effect intent committed, effect applied before it is recorded. After the restart it asserts one tick, one recorded answer, and for the effect either exactly one call on the fake source with `done`, or `unknown`; never two calls.

## Milestones

### M0 - Skeleton and crash proof

> **Required**

- [ ] Repository bootstrap: TypeScript on Node 24 (`engines` from 24.10), pnpm, `better-sqlite3`, Vitest, Biome, CI running the tests
- [x] Configuration loaded and validated from `~/.config/fleet/` (`fleet.toml`, `agents/*.md`, `projects/*.md`)
- [x] Daemon owns `fleet.sqlite`, serves the socket, resumes on restart, exits non-zero on a storage error
- [x] Socket refuses owner actions from processes that descend from a session (`LOCAL_PEERPID`)
- [x] Startup checks: acyclic `canAsk` graph, unique trigger ids, effect tools above `prepare` implement `reconcile`
- [ ] Harness adapter for one-shot runs: fake (tests), Claude Code, Codex, Pi
- [ ] Fake `herdr` binary for CI, and the smoke script against a real named session
- [x] `fleet` CLI: `context`, `ask`, `answer`, `ask-result`, `question`, `propose`, `remember`; owner side: `approve`, `reject`, `answer-question`, `settle`, `pause`, `resume`
- [x] Tick admission with deterministic keys and catch-up
- [x] `ask` between two agents: `calc` returns `40` for "2+2 then ×10"; crash test with `kill -9` during the ask, restart, exactly one recorded answer
- [x] Effect executor with a fake effect tool: crash after intent and after apply, never two calls
- [x] Breaker on repeated ticks for the same cause

### M1 - The desk

> **Required**

- [ ] herdr upgraded on the work laptop and the plugin schema read again
- [ ] herdr plugin linked: board pane, `fleet-*` actions bound to keys, sidebar tokens
- [x] Decision queue: questions and proposals, answered and approved from the board
- [ ] `chief-of-staff` as the interlocutor in one pane, with rotation in the native TUI (cold and over-limit, guarded, plus `fleet-fresh`) on Claude Code and Codex
- [x] Context size read from each harness's transcript
- [x] Interruptions limited to blocked work, `unknown` effects and expiring proposals
- [ ] Brief on the owner's return
- [ ] `pr-shepherd` read-only over `pr-review-watch` state, visible on the board

### M2 - Threads

> **Required**

- [ ] `fleet thread start` from the interlocutor: worktree, pane, handoff, harness from the project
- [ ] Sleep and wake: PR found from the branch, sleep rule, built-in wake rules (failed check, review, question answered), fresh session with the handoff note
- [ ] Thread rotation past its limit, with the handoff note written by the outgoing session
- [ ] Resolution on merge or close: worktree removed without force, branch removed if merged, reports kept
- [ ] Discussions
- [x] Breaker on thread wakes

### M3 - More agents

> **Optional**

- [ ] `ticket-prep`, `inbox`, `memory`
- [ ] `pr-shepherd` takes over the poll from `pr-review-watch`

### Later

> **Optional**

- [ ] Telegram bot for the brief, questions and proposals, owner-only with single-use nonces
- [ ] Slack as a source, with replies as effects behind proposals
- [ ] A custom chat REPL for the interlocutor, if rotation in the native TUI is not enough

## Questions

| Question | Answer | Status |
| -------- | ------ | ------ |
| Do `/clear` (Claude Code) and `/new` (Codex, Pi) work when sent through `herdr agent prompt`, and does herdr keep the agent name across them? | Test on each harness at the start of M1. Where they do not, rotation exits the agent and starts it again in the same pane under the same name. | Decided, to verify |
| Which one-shot mode does each harness offer, with machine-readable output? | `claude -p --output-format stream-json`, `codex exec --json` (`-o` for the last message), `pi -p --mode json`; read from each `--help` on 2026-10-16. | Decided |
| How is the pane path covered by tests? | A fake `herdr` binary in CI; a smoke script against a real named session, run by hand before each release. | Decided |
| How is a thread's push limited to its own branch? | It is not, in the fleet: threads push with ordinary git credentials and their instructions forbid other branches. GitHub branch protection guards `main`. The API write token stays in the daemon. | Decided |
| How does the daemon know the owner came back? | macOS `HIDIdleTime`: at least 4 hours without input, sleep included, then input. | Decided |
| Are 60k (exchange) and 150k (thread) the right rotation limits? | Start there; measure turns and tokens per thread in M2 and tune. | Decided, to tune |
| What if a thread asks a question in plain text instead of through `fleet question`? | Instructions require `fleet question`; an idle thread whose last output ends with a question shows as `idle · may need you`, with no interruption. | Decided |
| Is herdr's plugin manifest format documented, and how does `plugin link` load a local plugin? | `herdr-plugin.toml`, as in the installed plugins; `herdr plugin link <dir>` loads a local one. Startup commands are used by herdr-projects 0.2.34, event hooks by the installed `reviewr` and `mirror` plugins. The work laptop runs herdr 0.9.3; read the schema there at the start of M1. | Partly answered |
| Do interruptions reach a client attached with `herdr --remote`? | Out of v1: the daemon runs on the laptop the owner works on. Telegram covers being away, later. | Deferred |
| Can a session reach write credentials or approve its own proposal? | Yes, by deliberate escape: sessions run as the owner's user. v1 makes the ordinary path safe (read-only `GH_TOKEN`, owner actions refused from session processes) and states the threat model. See [Effect execution](#effect-execution). | Decided |
| How does the daemon rotate the exchange without merging with a half-typed message? | On its own only after 5 minutes without input and with an empty input box; otherwise `↻ pending` on the board and the `fleet-fresh` key. | Decided |
| Where does the configuration live? | `~/.config/fleet/`: `fleet.toml`, then one Markdown file with YAML frontmatter per agent and per project. | Decided |
| How does the daemon know a session's context size? | From the harness's own transcript; paths checked per harness in M1. Without it, the exchange rotates when cold only. | Decided, to verify |
| Which SQLite library? | `better-sqlite3`; `node:sqlite` is still experimental on Node 24.10. | Decided |
| Which host runs the daemon? | The work laptop: the work repositories, environments and accounts are there. Missed schedules follow `catchUp`. See [Host](#host). | Decided |
| Which channel: ntfy or Telegram? | Telegram, after v1: long polling needs no inbound port, while ntfy approval buttons need an HTTP endpoint the phone can reach. v1 is herdr only. See [Clients](#clients). | Decided |

## ADR candidates

Recorded in [`docs/adr/`](../adr/) on acceptance, 2026-10-16:

1. One daemon owns the fleet storage and never reasons; sessions are disposable and harness-agnostic, driven through herdr. Replaces Pi Durable as the runtime.
2. herdr is the only v1 surface: a board, a decision queue and one interlocutor for every project; Telegram later; no GUI.
3. A model is woken only by the owner, a tick or a thread's own work; status and housekeeping never go through a model.
4. Effects gated by proposals and script checks, never by a model verdict alone; write credentials live only in the daemon.
5. External effects run at most once: intent, reconcile, apply, record. An effect tool without `reconcile` cannot leave `prepare`.
6. No token budget; the breaker stops runaway loops.
7. The ask graph is acyclic, checked at startup.

## Revisions

<!-- Changes decided after M0 started. Do not rewrite the body; trace them here. -->

- 2026-10-15, before M0: runtime moved from Pi Durable to a daemon-owned storage with disposable sessions on any harness, after measuring a herdr-projects trial. Added the desk (board, decision queue, one interlocutor), threads, rotation and the breaker; dropped budgets and peer/service asks. The body was rewritten because no code existed yet. Same day, after review: host moved to the work laptop, work data only, threads may push their own branch, breaker at 5, brief on return only.
- 2026-10-16, before M0: closed the open questions. Node 24 with `better-sqlite3`; rotation falls back to restarting the agent in its pane; threads push with ordinary git credentials behind branch protection; return detected from macOS idle time; plain-text questions flagged on the board; fake `herdr` binary in CI; remote interruptions deferred; daemon memory shown on the board.
- 2026-10-16, before M0, readiness review: the session security claim was false on the work laptop (the owner's `gh` login is reachable, and any process of the owner's user can call the socket); replaced by a read-only `GH_TOKEN`, a peer check on owner actions and a stated threat model. Exchange rotation guarded against a half-typed message, with a `fleet-fresh` key. Configuration in `~/.config/fleet/`, `ProjectSpec.dir`, thread worktree and branch layout, PR found from the branch, sleep rule, context size from transcripts, owner CLI in M0, absolute binary paths under launchd. Owner messages are no longer ticks. Spec accepted; ADRs 0001 to 0007 recorded.
- 2026-10-17, M1 slice 15: the decision actions `fleet-answer`, `fleet-approve`, `fleet-reject` and `fleet-settle` open the board pane on the item that needs that decision (`--open <verb>` through `plugin pane open --env`) instead of deciding inside the action: an action has no terminal, and the owner approves the arguments with the effect on screen; `fleet-reject` lands with the reasons asked, the first reason key deciding. "Each is a thin command over the socket" (§ Interface, herdr plugin) now holds for `fleet-pause`, `fleet-jump` and `fleet-fresh`; `fleet-board` and the four decision actions open the board pane. In the `fleet` CLI bullet ("the board's actions wrap: `approve`, `reject`, `answer-question`, `settle`, `pause`, `resume`, `fresh`"), only `pause`, `resume` and later `fresh` are wrapped directly; `approve`, `reject`, `answer-question` and `settle` are called by the board's keys.
- 2026-10-17, M1 slice 16: the daemon starts the exchange pane of `chief-of-staff` itself, once its socket listens (and on `resume`), and types the first handoff into it: a first start counts as a rotation from nothing. The Sessions table's "Exchange · Started by the owner's message" is read as the conversation, which the owner starts in that pane; § Harness contract's "prompts the interlocutor's pane only to rotate it" holds. The exchange runs in `<data dir>/exchange`.
- 2026-10-17, M1 slice 19: the brief's "PRs merged" waits for `pr-shepherd` to own the poll (M3 item 2). `pr-review-watch` drops a PR from `watched.tsv` once it leaves `OPEN` and keeps no outcome, so reading its state cannot tell a merge from a close; v1 shows on the board only the PRs still under review. The state folder is configured (`[sources] pr-review-watch` in `fleet.toml`), not defaulted, since the daemon runs under launchd without a shell.
- 2026-10-17, M2 slice 20: `fleet thread start` is open to the owner as well as the interlocutor's exchange session. The thread record gains a `failed` state (a start that cannot make its worktree, start its pane or type its handoff) beside the § Threads diagram; a start behind a harness dialog stays `starting` until the owner answers it, and a pause before the pane or the handoff stays `starting` until resume, then the start sweep finishes it. In the thread's handoff the project's standing instructions follow the role and commands, before the fleet state and memory (§ Sessions and rotation lists role and commands, state, memory, then the task), so the stable part leads.
- 2026-10-17, M2 slice 21: a thread asks the owner with `fleet question`; the question's chain is the thread, so a later session of the same thread asking it again finds the same question. Besides the "question answered" wake (§ Threads), the answer is typed into the thread's live session when it has one, and stays in `fleet context` otherwise.
- 2026-10-17, M2 slice 22: a thread's PR is read every 60 s with `gh pr list --head <branch>` in its folder, the most recent PR of the branch from the same repository; without `[binaries] gh` no PR is read and no thread sleeps. The 2-minute idle clock lives in the daemon's memory (a restart starts it again), counts `done` as idle, and is reset by every prompt the daemon types and by a pause: a pause interrupts a thread without putting it to sleep (the § Kill switch's "interrupted threads go to sleep" waits for slice 23's wakes), and the clock starts again after `resume`. An undelivered answer keeps a thread awake like an open question. Besides checks running, review requested and approved, an open PR can wait on `changes requested`; a PR with no review decision reads `review requested`. The board's thread line reads `sleeping · <what it waits on> · PR #<n>` instead of `review · PR #4`.
- 2026-10-17, M2 slice 23: the checks-failed wake is one per PR head, since `statusCheckRollup` gives no check-run id (a new push is a new head). A review wakes a thread when it is `COMMENTED` or `CHANGES_REQUESTED`, submitted after the thread last slept, by someone other than the PR's author; the PR's author is the owner's own `gh` login, so the owner's own reviews never wake a thread. The handoff note lives at `<project dir>/threads/<id>.handoff.md`, next to the worktree, never in it. The question-answered wake covers a thread with no open session, `sleeping`, `working` or `blocked`. The fresh session's git diff is given as `git log --oneline`, `git diff --stat` and `git status --short` against the base; the session reads the full diff itself. Wakes are deduped in their own `wakes` table in `fleet.sqlite` with the tick table's key semantics (a `UNIQUE` key `<thread>:<rule>:<event id>`) rather than as admitted ticks. A pause still interrupts a thread without putting it to sleep and resume wakes nothing: the § Kill switch's "interrupted threads go to sleep; resuming wakes them with a handoff" is M2 slice 24, before M2 item 2 is checked.
- 2026-10-17, M2 slice 24: an "interrupted thread" (§ Kill switch) is one whose pane was working when the pause sent `esc`: its session and pane are closed and it sleeps with a `resumed` wake; a thread idle, done or blocked at the pause keeps its session, and a thread busy in another step of the daemon at that moment stays awake with its interrupted pane. A daemon started while paused interrupts the panes it finds working the same way. The resume wake is always on, not a project rule; it waits for the 10 s sweep after `resume`.
- 2026-10-17, M2 slice 25: a thread's rotation resets its own pane session with the harness's reset command and then types a `rotated` wake into it, so the fresh context gets slice 23's wake handoff (the task inside the thread's handoff, ahead of the note, as for every wake; then the note and the branch). The daemon asks the outgoing session for its note first and waits for it by the note's modification time (written after the request, or during the session and 30 s after the request), or 10 minutes at most. A reset that does not settle gets a fresh pane, as the exchange does when its agent is gone. The size is read at most once a minute per working thread whose pane is idle; a blocked thread is not rotated. The rotation wake, like the resume wake, is not a project rule.
- 2026-10-17, M2 slice 26: a thread is resolved by its PR read finding the PR merged or closed, or by `fleet thread resolve`. The local branch is deleted after a merge only when its head is the merged PR's last head, so a commit made after the last push is never lost, and a worktree whose `HEAD` no branch contains is kept for the same reason; the owner's resolution and a closed PR keep it. A folder thread keeps its folder, being its work rather than a checkout. The thread's open questions are withdrawn. A kept worktree, or a merged branch kept for local commits or a failed deletion, stays under *Needs you* until the owner, having cleaned it, resolves the thread again.
- 2026-10-17, M2 slice 27: a discussion runs in its own folder of the project folder, `<project dir>/discussions/<id>`, so each discussion's transcript, read for the rotation, is its own. Its report is `<project dir>/reports/<id>-<slug>.md`; the owner's resolution reads it once (again on a retry), and each `- ` line of its first `## Remember` section, at most 20, becomes a proposed project memory change the owner accepts on the board. A discussion with an open session and no report is resolved only with `--no-report`. The board's link to a thread's report is not built yet.
- 2026-10-17, M2 slice 28: the breaker on thread wakes counts a thread's PR wakes per rule and cause (a checks wake's failed check names, a review wake's reviewer); the sixth of one cause in a row is held and the owner is asked `continue` or `stop`. Progress is a wake of that rule with another cause or, for checks, a PR read whose checks all passed. The breaker's question is shown under the thread but is never the thread's own question.
- 2026-10-21, M1 slice 29: the daemon may also run on another Mac the owner drives with `herdr --remote` (a mac mini driven from the laptop). There `HIDIdleTime` says nothing of the owner, so `[host] idle` in `fleet.toml` lists the commands whose output gives it, such as `ioreg` on the laptop over `ssh` beside the local one, and the daemon keeps the smallest idle time it can read. This supersedes "the work laptop" as the only host in § Host and § Non-goals and in the Questions rows on the host and on interruptions with `herdr --remote`, and the `fleet.toml` line of § Agents and projects also holds the `[host] idle` commands. The 5-minute guard of § Sessions and rotation, the brief's 4 hours of § Clients and the Questions row on the return now read that idle time. The work repositories and `pr-review-watch` still live on the work laptop. See ADR 0008.
- 2026-10-22, M1 slice 30: the herdr plugin is how fleet reaches each Mac. Its action `fleet: setup` installs the § Host launchd agent (`com.tonours.fleet`, `KeepAlive`, `RunAtLoad`, `launchctl bootstrap gui/$UID`, log in `~/Library/Logs/fleet/daemon.log`, `PATH` from the configured binaries' folders) and, when `~/.config/fleet/fleet.toml` does not exist, first writes a starter one with this Mac's absolute binary paths, plus `chief-of-staff` and `pr-shepherd` when no agent file exists (Claude Code on Sonnet, `--effort medium`, `--permission-mode default`, `--allowedTools Bash(fleet:*)`). It never changes an existing file, and refuses while a daemon outside launchd serves the socket. `fleet: remove service` boots the agent out and deletes it.
- 2026-10-22, live test fixes: one-shot sessions get the `[homes]` variables like pane sessions; the exchange is started again at each sweep while none is open (a herdr server that starts after the daemon at login); every fleet command text can be given inline (`--request`, `--task`, `--text`) so a session runs one plain `fleet` command; `fleet context` without a project lists the projects; a memory proposal's summary carries its text; and the daemon closes a `fleet:<name>` workspace whose last session has ended, which herdr restores after a reboot with its own agent arguments; a Claude Code thread session gets `--allowedTools Edit(/<path>)` for its handoff note and, for a discussion, its report, both outside its folder, so it writes them without a prompt (the note stays next to the worktree).
- 2026-10-22, trust: Claude Code asks to trust a repository once, not each worktree (checked live); *Needs you* lists each repository of a Claude Code project it has not trusted yet, read from its config file. Fleet never answers the dialog.
- 2026-10-22, herdr GUI: the board pane follows herdr's visual language and keys (its state icons and colors in the 16 ANSI colors, the Go To picker's moves, a header and key line that stay on screen) and opens as a herdr overlay that gives the focus back when it quits; the plugin's `[[startup]]` hook links its launcher into the plugin's herdr state folder so the owner's herdr configuration reaches it for the tab bar; each fleet pane names itself in herdr's sidebar (`display_agent`: a thread's slug, else the session's name, guarded by its harness).
- 2026-10-23, herdr dashboard: the board reads as a dashboard rather than a list: each *Needs you* item is a card (a head with its glyph, kind, name and id, a chip at the right edge, a body indented under it), each section sits under a titled rule with its count, threads under one subheading per project, the reviews and the brief in sections of their own, and the key line names what Enter does for the selection (patterns from Zellij's inbox, gh-dash and k9s). The exact effect (§ Proposals) now reads as written: one aligned `key  value` line per top-level argument, a string with a newline as a numbered raw block, so a GitHub comment's body shows its lines, lightly decorated (headings, fences, quotes, list markers, inline code, bold) without a character changed, and every hidden character, a trailing space or a backslash that could pass for an escape as a bold red `\u{hex}`. Approving needs every line of the drawn effect to have been on screen since the detail was last laid out, since jumping to the end skipped the middle; every decision is refused while the pane is under 20 columns, too short for the footer and one line of the item, or the item could not be drawn whole, and the footer wraps so a prompt is always whole. A pasted newline or tab becomes a space in an answer. The plugin opens the board split to the right of the current pane, no longer as an overlay: the verifier's plugin contract, the owner's acceptance gate, asks for the split, and the overlay can come back once that contract changes.
