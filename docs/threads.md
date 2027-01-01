# Threads and discussions

A thread carries one task in its own git worktree and herdr pane, from the first commit to the merged PR. A discussion is a thread with no code, which ends with a report.

## Start a thread

```
fleet thread start <project> --slug <slug> (--task <text> | --task-file <path>)
  [--repo <path> | --discussion] [--branch <type>/<ticket>-<slug> | --pr <number|url>]
  [--model <model>] [--effort <level>] [--harness <claude|codex|pi> | --profile <name> [--implement-profile <name>]] [--plan]
  [--queue <name>]
```

Who may call it: you, the interlocutor's exchange or its one-shot that answers your own Slack message ([Slack](slack.md#talk-to-fleet)), a [specialist](agents.md#specialists)'s session, which starts a top-level thread with no cap, or a coordinator thread's own pane, which starts a [worker](#worker-threads). Every other session is refused with `thread start refused: only the owner or chief-of-staff starts a thread`. You and those two chief sessions start a thread on a Linear ticket without the intake approval; every other caller needs it, and so does a `--queue` start replayed once its chief session has ended ([Linear](linear.md)).

| Option | Rule |
| --- | --- |
| `--slug` | `^[a-z0-9][a-z0-9-]{0,29}$`, unique among the project's live threads and the resolved ones that keep something. See [below](#slug-and-ticket). |
| `--task` | 1 byte to 128 KiB, inline or from a file. |
| `--repo` | One of the project's `repos`. Required when it has two or more. With one, that one is used. With none, the thread works in a plain folder. One exception: a specialist's own session starting the worker of a Linear ticket fleet handed it, in the intake project, passes the repo it owns, which the intake project (it has no repos) does not list; any other start naming a repo outside the project is refused. |
| `--branch` | Names the branch instead of `fleet/<id>-<slug>`. See below. |
| `--pr` | Starts the thread on the branch of an open PR. See below. |
| `--model` | Replaces the project's model, in every session of the thread. On Pi it names its provider (`zai/glm-5.3`): a bare model is refused, since Pi refuses one that several authenticated providers serve. |
| `--effort` | Sets the reasoning effort: `--effort` for Claude Code, `model_reasoning_effort` for Codex, `--thinking` for Pi. |
| `--harness` | Runs the thread on another harness than the project's `threadHarness`: `claude`, `codex` or `pi`, with no model or args of the project's profile. It needs `[binaries] <harness>` in `fleet.toml`: `harness pi needs [binaries] pi in fleet.toml`. |
| `--profile` | Runs the thread on a [profile](configuration.md#profiles) of `fleet.toml`, with its kind, model and args. `--model` and `--effort` still override them. Refused with `--harness` (`give --profile or --harness, not both: a profile names its harness`) and for a name `fleet.toml` lacks (`profile <name> is not in fleet.toml [profiles]`). |
| `--implement-profile` | Makes the thread a [relay](#the-relay): it plans on `--profile` and implements on this profile. Refused without `--profile`, with `--discussion`, `--plan` or `--model`, for the `--profile` itself, a name `fleet.toml` lacks or a kind with no binary, and when no `[relay] adversaries` profile has a model family other than the plan profile's. |
| `--discussion` | Starts a [discussion](#discussions). Takes no `--repo`. With `--pr`, the discussion gets the PR checked out ([review a PR](#review-a-pr-in-a-discussion)). |
| `--done` | A condition that ends the thread, at most 4096 bytes. The launch prompt (and every handover) says `Done when: <condition>`, and tells the thread to run `fleet thread done --evidence <text>` when it holds and the thread has no open PR ([done claim](#done-claim)). |
| `--plan` | Adds the [plan gate](#the-plan-gate). Only you, the interlocutor's exchange and a specialist: `thread start refused: only the owner or chief-of-staff starts a thread with --plan` from a thread. |

#### Slug and ticket

- A slug is taken by a thread that is not resolved: `thread start refused: <project>/<slug> is already a live thread (<id>)`.
- A resolved thread that keeps its worktree, its review checkout or its branch still holds its slug: `thread start refused: <project>/<slug> is held by resolved thread <id> (<kept reason>): start it under another slug`. Once nothing is kept, the slug can be used again.
- A kept worktree with no commit beyond its base, as after a failed start, does not hold the slug. The start removes that worktree first, with the checks of a [resolve](#resolve) except the handoff note and origin ones. If it has uncommitted changes or its folder is gone, it is kept and the start is refused as above. A `--queue` start removes nothing when it is queued, only when it runs.
- One live top-level thread per ticket, across projects. A start is refused when its branch (`<type>/<team>-<n>…`) or its slug (`<team>-<n>…`, as the Linear intake's `eng-1760`) names a ticket that another thread already names: `thread start refused: ticket ENG-1760 is already on thread <project>/<slug> (<id>): ask it, hand it over or resolve it first`. A caller that cannot do that (a specialist, for a thread it did not start) is told instead ``ask chief-of-staff or the owner with `fleet question` first``.
- The ticket rule covers the teams set in a project's `[linear]`. It leaves out workers, discussions and failed threads, `pr-<n>` names (even on a team `PR`), and a PR thread's `<repo>-<n>-ci`, `-review` or `-council` slug.

#### On a new branch

`--branch` must match `<type>/<ticket>-<slug>` in under 50 characters: `type` is `feat`, `fix`, `chore`, `docs`, `refactor`, `test`, `perf`, `build`, `ci`, `style` or `revert`, and the slug part has one to three words (`feat/eng-1776-story-scope`). It needs a repo and `[binaries] gh`.

- Before it creates the worktree, the daemon checks with `gh` that no PR, open or closed, already uses that branch, since it would resolve the new thread. The thread is already recorded then, so a hit fails it: `branch <name> already has PR #<n>`.
- A local branch of that name is resumed: the worktree checks it out (`thread <id>: resuming the existing branch <name>`) instead of creating it from the base. A resolved thread's worktree on it is removed first, as for `--pr` (when the start runs, not when it is queued).
- Checked out anywhere else, the start is refused and nothing is recorded: `branch <name> is checked out by thread <project>/<slug> (<id>) at <path>: resolve that thread first`, `… at <path> (the repo's own checkout): switch it to another branch first` or `… at <path> (not a fleet thread): finish or remove that worktree first`, each ending `, or start with another --branch`.
- Held by a thread on [another machine](configuration.md#several-machines), the start is refused too, with `--pr` as well: `thread start refused: branch <name> is held by thread <project>/<slug> on another machine: steer that thread or resolve it first`. Once that thread is over, the next start on the branch takes what it pushed on origin, when the branch is not here.

#### On an open PR

`--pr <number|url>`, and `Handle feedback` and `Fix CI` in [Slack](slack.md#your-prs), start a thread on the branch of an open PR instead. It needs a repo and `[binaries] gh`. With the PR's GitHub URL, the daemon picks the project repo whose `origin` is the URL's `<owner>/<repo>`, so a project with several repos needs no `--repo` ([CLI](cli.md#fleet-thread-start)). The daemon checks with `gh pr view` that the PR is open, not from a fork, and on `--branch` when given (it reads the branch otherwise), then creates the worktree on the branch tracking `origin/<branch>`. It refuses a branch checked out in the clone or in a live thread's worktree, and one whose local copy holds commits that are not on origin. A resolved thread's worktree on that branch is removed first, with the same rules as when it [resolves](#resolve): it is kept, and the start refused, when it has uncommitted changes, commits on no branch, or plans it cannot save. A branch held by a live thread is refused with that thread's name: `branch <name> is checked out by thread <project>/<slug> (<id>) at <dir>: resolve that thread first`. The owner, the interlocutor's exchange and a specialist start a thread on a PR; a thread does not.

#### When the thread changes branch

A thread that checks out another branch in its worktree is followed, unless it was started on a PR, so the PR of that branch wakes, sleeps and resolves it (`thread <id> follows branch <name>`). The daemon records the new branch at the next PR read when:

- the recorded branch has no open PR;
- the new branch has an open PR, not from a fork;
- no other thread of the repo that is not resolved, failed included, records it.

A refused start records nothing, and neither does a start while the fleet is paused or the daemon stops. A preparation that fails later, such as a branch that already has a PR, fails the recorded thread.

### What happens

1. The thread is recorded `starting`, with an id like `t` and 9 base32 characters.
2. With a repo, the daemon finds the default branch from `origin/HEAD`, fetches it, and creates the worktree in `<project dir>/threads/<id>` on the new branch. When the project dir holds whitespace (as in the default folder of macOS, `~/Library/Application Support/fleet`), the worktree goes to `~/.local/share/fleet/threads/<project>/<id>` instead (`$FLEET_DATA_DIR/worktrees` when `FLEET_DATA_DIR` names another folder than the default), so commit hooks that split paths on spaces work. The handoff note sits next to the worktree; discussions and reports stay in the project dir. A thread keeps the folder it started in. Without a repo, it creates that folder.
3. It starts a pane session named `<id>` in that folder, in herdr, with the project's `threadHarness` (or the thread's `--harness`). A Claude Code pane gets `--name "fleet:<project>/<slug>"`, the title Remote Control lists (typed again with `/rename` after each `/clear`), unless the profile names it, and `--disallowedTools "Bash(herdr agent start:*)" "Bash(hc run:*)" "Bash(hc label:*)" "Bash(hc connect:*)"`.
   The pane opens as a tab, labelled with the worker's slug, in the workspace of its topic (the root thread's open session, else a sibling's). Without one, a new workspace opens, labelled with the root's label (`fleet:<project>/<slug>`).
4. It types the handoff without waiting for the reply.
5. The thread is `working`, and the command prints `{ thread, outcome: "started", session, dir, branch, base }`. It waits up to 300 s.
6. For a repo thread whose project sets `setup`, the daemon starts that command as a job of the thread ([Project setup](#project-setup)).

Every pane the daemon starts for a thread has `FLEET_THREAD=<thread id>` in its environment, next to `FLEET_SESSION_ID`. A thread suffixes with it a test database or any resource two threads must not share.

The handoff tells the thread:

- who it is, where it works, and on which branch from which base;
- one task only: commit and push its own branch without asking, open its PR when ready, never merge the PR. To bring an open PR up to date it merges the base branch in, never rebases, since a force-push drops the PR's approvals. It asks with `fleet question` before a push to another branch or a force-push, saying it drops the approvals; a force-push you asked for in its pane needs no question and uses `--force-with-lease`;
- read the state with `fleet context <project>`, and work only in its folder;
- decide itself what is reversible and inside its task (a name, an approach, a test, a refactor the task needs), and write each choice and its reason in its handoff note and PR;
- ask with `fleet question` only what is irreversible, outside its task, or leaves the machine beyond its branch and PR, then stop and wait;
- write the question alone on its first line, one sentence of at most 120 characters that ends with `?`. What it changes comes next, within the first 300 characters. An option is a short title, and what it costs goes on a second line. The daemon refuses nothing here: it is how a question reads at a glance;
- run commands through its harness so that harness's sandbox and permission policy remain in force; `fleet run` is owner-terminal only ([Run a long command](#run-a-long-command));
- never watch its PR or its checks (`gh pr checks --watch`, `gh run watch`, a `sleep` or `until` loop around `gh pr checks` or `gh pr view`, Monitor or a schedule on them): end its turn after a push, since fleet wakes it. A Claude thread also has a hook that denies these, and a Pi thread the `fleet-guard` extension that asks the same hook (`fleet hook`, [CLI](cli.md#fleet-hook));
- these rules win over a workflow or skill that runs an effect without asking, such as an Etabli contract that merges or deploys directly ([ADR 0004](adr/0004-effects-gated-by-proposals-credentials-in-daemon.md));
- keep its handoff note at `<thread dir>.handoff.md`, next to its worktree or folder (what's done, tried and dropped, left); with a root `PLAN.md` in its folder, the plan's `## Notes / Handoff` is the full handoff, and the note gives the plan's status and next step and points to it;
- for a repo thread, that `$FLEET_THREAD` is its id, to suffix a test database or any shared resource with;
- when the project sets `setup`, in the start handoff only: the setup runs as a job, fleet wakes it when it ends, so it installs no dependencies or git hooks itself and waits for that wake before it runs tests or commits; if it failed, the log says why and the thread reruns `env FLEET_REPO=<repo> sh -c 'cd <worktree> && <setup>'` (each part shell-quoted) through its harness;
- start no pane or agent session itself (`herdr agent start`, `hc run`), since fleet does not see them; in-session subagents (Claude Code's `Agent` tool) and one-shot runs (`pi -p`, `codex exec`) stay its own, adversary and reviewer passes included;
- then the project's instructions, state and memory, and the task.

A work thread's state lists itself, its parent and its workers, including a
parent or active workers in other projects. Already-listed failed or kept
workers stay visible for recovery. Tickets and PR reviews are limited to those
threads; review-watch counters still describe the global watch. Questions,
asks and standing instructions stay complete within the existing project
snapshot. Memory holds the newest entries that fit 8 KiB, skipping any
too large for what is left, and says how many are left out; `fleet context
--memory` prints the newest 100 entries, and the message names how many older
ones that window leaves out. Open questions and asks involving its workers are
also included across projects. Discussions keep the project-wide view. A
proposal that the thread may neither decide nor recall shows that it waits,
without its arguments.
Read `fleet context <project>` for other project work, or `fleet context` for
cross-project details; the command's complete response is unchanged.

Some outcomes:

- `outcome: "blocked"`: the harness shows a dialog, such as Claude Code's folder trust prompt. Answer it in the pane.
- `outcome: "paused"`: a pause came before the pane or the handoff.
- `outcome: "pending"`: another machine of the [balancer](configuration.md#several-machines) has the thread and is still starting it.
- A failure sets the thread `failed` with its error and returns it. A failure before the folder is ready removes the worktree that start made, and the branch it created while that branch still points at its base; an older branch stays. After the folder is ready, what git made stays, for a [handover](#hand-a-worker-over) that restarts it. For example, `cannot find the default branch of <repo>: …; run git remote set-head origin --auto`.

A sweep every 10 s finishes the starts a crash or a pause interrupted.

## Worker threads

Every top-level thread (or discussion) that no [specialist](agents.md#specialists) started is a coordinator: a thread is one coordinator and its workers. A security thread, for example, starts one worker per ticket with `fleet thread start`, from its own pane, and chains Claude and Pi on each ticket with [`fleet thread handover`](#hand-a-worker-over). Each worker gets its worktree, its PR read, its wakes and its row in `fleet topo`. The coordinator reads their state in `fleet context` (`self.workers` lists them in every project) instead of watching their panes.

A coordinator acts as the owner ([ADR 0019](adr/0019-the-chief-and-coordinators-decide-for-the-owner.md), which amends [ADR 0017](adr/0017-coordinator-threads-share-the-interlocutors-rights.md)):

- it starts workers in any project, each with its own `--harness`, `--model` and `--effort`;
- it hands its own workers over, never itself or another coordinator's;
- it runs the owner's commands (`approve`, `reject`, `answer-question`, `settle`, `escalate`, `project add`, `config put`, `config remove`), and a proposal it makes is approved at creation ([Configuration](configuration.md#from-the-interlocutor)). Only its open pane session counts ([The interlocutor](interlocutor.md#what-it-may-do)).

A worker, and a coordinator whose session ended or was replaced, is refused.

A worker is refused:

- as a discussion;
- from a worker (workers start no thread);
- from a thread that [another machine](configuration.md#several-machines) placed here: it does the work itself;
- from a thread neither `working` nor `blocked`;
- past 8 open workers (queue it with `--queue` instead, see [Queue thread starts](#queue-thread-starts)).

A discussion that drafts a [Slack ticket](slack.md) starts no thread at all: `thread start refused: thread <id> drafts a ticket and starts no thread`.

A worker in another project sits in its own project's group in `fleet topo`, and its worker update line reads `<project>/<slug>`.

### Hand a worker over

```
fleet thread handover <thread> (--step <text> | --step-file <path>)
  [--harness <claude|codex|pi> | --profile <name>] [--model <model>] [--effort <level>]
fleet thread handover <thread> --cancel
```

Ends the worker's session and starts a fresh one in the same folder and branch, on another harness if you ask, for the worker's next step. A ticket can run Claude to plan, Pi to implement, then Claude to review, in one worktree. `<thread>` is an id, `<project>/<slug>` or a slug. Prints `{ thread, harness, profile, session }`; `session` is `null` when the new pane did not start, and the sweep tries again.

- Who may call it: you, any open session of the interlocutor (exchange or one-shot), the worker's own coordinator, or a specialist on a thread its sessions started.
- `--step` (1 byte to 128 KiB) is typed in full into the new session's handoff, after the task: `Your current step, handed to you by your coordinator (it replaces any earlier step):`. It stays the thread's step for every later wake or rotation, until the next handover.
- `--harness` defaults to the thread's harness. `--profile` moves the thread to a profile with its model and args; `--harness` alone moves it to that bare kind and drops its profile; with neither, the thread keeps its profile. `--model` and `--effort` replace the thread's (a Pi model names its provider, as for `start`). Left out, the thread keeps its own when neither `--harness` nor `--profile` is given; with one of them, the project's apply on the project's harness, else the harness's own default.
- The new session starts from the handoff note and the git state, so the worker keeps its note current. Its handoff says so.
- A `failed` thread whose folder was ready is restarted: it goes back to `sleeping` without its error, and the handover starts its next session. Use it after a session that could not start, with another harness or model; a handover with neither `--harness`, `--profile` nor `--model` retries the stored model. One that failed before (`thread <id> failed before its folder was ready`) is refused.

It is refused, and changes nothing, when:

- the thread is not `working`, `blocked`, `sleeping` or `failed`;
- the fleet is paused, even while the pane is read, or the daemon is stopping;
- the new handoff with its wake is too long;
- the screen cannot be read to check the input box;
- the thread already has a handover waiting (`thread <id> already has a handover waiting (<handover id>)`). That check comes after the caller and thread-state checks, so a caller who may not hand the thread over never learns of it.

A handover that meets one of six other reasons is recorded instead of refused, and the thread is left as it is. The call answers `{ deferred: <handover id>, waitsOn: <reason> }` and `fleet thread handover` prints that the handover is waiting and exits 0. The row is kept with the step, harness, profile, model and effort asked for, its author (you, the chief of staff, a specialist and its agent, or a coordinator and its thread) and its state, `waiting`. The reasons, as `waitsOn` says them:

- `pane-busy`: its pane is not idle;
- `input`: its input box holds a draft;
- `background`: a Claude pane still runs background work, such as a shell its turn left running (`1 shell still running in the background`);
- `question`: it waits on a question;
- `answer`: an answer is not yet typed into it;
- `in-flight`: another call still holds it after 30 s (`thread <id> is busy; try again` before), or an ask it has not answered was typed into it less than 30 s ago, whatever its pane shows. This also holds after a daemon restart. The deferred handover checks again on the next sweep.

The relay's handovers and the fallback handback are never recorded: they keep their own refusals. So do the relaunch of a failed thread, the watchdog's handover and a source event step: none of them waits, and each cancels the handover waiting for its thread.

A waiting handover has this life, and ends in exactly one state:

- **applied**: the sweep applies it at the first pass where the thread is free, from the thread's state then, in one transaction with the handover itself. It keeps the step, harness, profile, model and effort recorded. A paused fleet or a stopping daemon applies nothing; the wait goes on.
- **expired**: 30 minutes after the request, even while the fleet is paused. It keeps the reason it last waited on, and a handover whose bound passes while the sweep is applying it expires too and is never applied.
- **cancelled**, with its reason in `error`:
  - `cancelled by <label>`: `fleet thread handover <thread> --cancel`, for anyone who may hand that thread over (you, the interlocutor, the thread's coordinator, a specialist that started it), whoever recorded it, even while the fleet is paused. The call answers `{ cancelled: <handover id> }` and the command prints it. Another caller gets the refusal of a handover, before the row is looked up. A thread with nothing waiting answers `thread <id> has no handover waiting`. `--cancel` takes no other option;
  - `the thread is resolved`: `fleet thread resolve`, in the same write;
  - `another handover was applied`: any other handover of the thread (a relaunch, the watchdog, an event step, the fallback or a primary's return);
  - the author's identity is gone: a specialist that no longer started the thread, a coordinator that is gone, resolved or failed, or no longer the thread's coordinator; the thread is gone, or its project; or it failed before its folder was ready.

`fleet context` lists the waiting handovers and those ended in the last 24 hours under `handovers`: `{ id, thread, by, state, waitsOn, expiresAt, error }`, `by` being `owner`, `chief-of-staff`, `specialist:<agent>` or `thread:<id>`. A reader sees the ones of the threads it may read, within the project when one is given. See [ADR 0033](adr/0033-a-handover-waits-for-a-free-thread.md).

On Pi, a draft between the editor rules holds the handover. On hc, Fleet recognizes an empty stock editor from the rules and Pi's footer in the plain-text screen. If the model column does not fit or the footer is missing, Fleet waits for a readable editor.

A crash between ending the old session and starting the new one is finished by the next sweep.

A `working` thread with no open session (no session reference, a missing session row, or one ended or crashed) on 2 sweeps in a row is relaunched: a `resumed` wake gives it a new session with its handoff, note and git state. The third loss within a day fails it with `session lost`; `fleet thread handover` restarts it, as any `failed` thread. A step in flight, a handover or a pending wake other than a relaunch holds it, so a relaunch whose new session dies before its handoff still counts; a `blocked` thread is left alone. The daily count survives a handover. A pending review of another author's PR is not relaunched: it [starts again by itself](slack.md#review-verdicts-in-the-thread).

### Worker updates

A worker whose coordinator is resolved or failed is an orphan, and is treated as a top-level thread: its question goes to the decider and the owner, never to the coordinator, `fleet answer-question` answers it, the board and the notifications show it on its own, and its handoff says the coordinator is gone and that `fleet question` reaches the owner. Fleet adopts no orphan.

The daemon tells the coordinator when its workers change. On the 10 s sweep, it compares each worker's actionable state with the one it last told. Every change goes into one prompt:

```
fleet: worker update
- api-scope: PR #7 ready for review
- ui-scope: question <question-id> "Which endpoint?"
Read them in `fleet context <project>`; do not poll their panes.
```

- Only these changes reach the coordinator: a question for the coordinator, a PR opened, ready for review, merged or closed, a worker that is idle in its pane with no open PR, failed, resolved. CI transitions (`checks running`, `checks failed`, `awaiting review`), a worker going to sleep or back, a question for the owner and idle with an open PR do not; the update that is sent still names the PR state.
- It is typed only into an open coordinator pane that is `idle` or `done`, with an empty input box. Otherwise it waits.
- A sleeping coordinator gets one `worker` wake per changed worker instead, unless its project turns that rule off.
- It is a latest-state sync: a state that came and went meanwhile is folded into the next update. A plain `working` worker is never reported, and a worker counts as idle in its pane only once it has stayed idle for 2 minutes, so short pauses between turns are not reported.
- Idle in its pane is told once per worker session and branch head. A worker that goes busy or blocked and idle again in the same session, with no new commit, is not told again and does not wake a sleeping coordinator. A new commit, a handover or a wake tells it again.

The topic is a coordinator and its workers, named by its ticket (`IDENT title`) or its slug. Its `prReady` marker informs worker updates and the board. Owner notifications come from the separate [PR watch](slack.md#your-prs), which also checks unresolved review threads, and the validator verdict on another author's PR.

### Questions for the coordinator

A worker's `fleet question` goes to its coordinator by default, and a question from a thread a specialist started goes to that specialist ([Agents](agents.md#its-threads-questions)). It is recorded like any question, marked `"coordinator": true` in `fleet context`, and the worker update reads `question <id> for you "…"`. The coordinator decides it as the owner would, from fleet, its memory, Linear, GitHub and the code, and answers with `fleet answer-worker <id> --key <key>` (or `--text <text>`); the daemon types the answer into the worker as it would yours. When none of them holds the answer, it escalates it with `fleet escalate <id> --text <text> (--recommend <key> | --recommend-text <text>)`, and the question reaches you ([The decider](interlocutor.md#the-decider)).

- Only the coordinator's live session may answer (for a thread a specialist started, any session of that specialist): `answer-worker refused: session <id> is not the coordinator of thread <worker>` otherwise.
- A question that is not a worker's for its coordinator is refused: `answer-worker refused: question <id> is not a worker's question for its coordinator`.
- The decider does not take these questions; the coordinator does. Once the coordinator is resolved or failed, a worker's question goes to the decider like any other.
- You can still answer any of them, with `fleet answer-question`.

The decisions are [ADR 0015](adr/0015-threads-decide-in-task-choices-coordinators-answer-their-workers.md) and [ADR 0019](adr/0019-the-chief-and-coordinators-decide-for-the-owner.md).

A coordinator can also ask one of its own workers something with `fleet ask thread <worker>` ([below](#ask-a-thread)).

## Queue thread starts

![Animated diagram: a queue with cap 1 starts task 1 while task 2 waits; with hold off, task 1 sleeping on its PR frees the slot so task 2 starts at once; with fleet queue hold pool on, task 2 sleeping keeps its slot held while task 3 waits until task 2 resolves.](../assets/docs/queue-hold.gif)

`fleet thread start ... --queue <name>` records the start instead of running it, and replies `{ queued, queue, ahead }`: the item's id (`q` then 9 characters), its queue, and how many items of that queue wait before it. No thread exists yet. The daemon starts the items of each queue first in, first out: at once when a start is queued, when a thread that holds a slot ends or sleeps, and when `fleet queue max` or `hold` changes, and at the end of each thread sweep (10 s) for the rest. Those that fit in the free slots start side by side, in one queue and across queues, so a slow agent holds none of the others. In one repository the worktrees are made and removed one at a time, and the starts that wait for its base share one fetch. No start waits while a cleanup asks origin. An item waits for a start in progress on its ticket, or on its branch in the same repo, also when that one began during the item's checks.

- A queue name is 1 to 64 characters, a letter or digit then letters, digits, `.`, `_` or `-`. A queue exists as long as it has items; nothing creates it.
- A project's `queue` key ([Configuration](configuration.md#projects)) queues its starts without `--queue`: a start with no `--queue` and no `--pr` goes to that queue and replies like one, with no way to start it directly.
- A slot is held by the thread a queued start became while that thread is `starting`, `working` or `blocked`. A `sleeping`, `resolved` or `failed` thread frees it, and a thread woken back to `working` holds it again. In a held queue a `sleeping` thread keeps its slot: only `resolved` and `failed` free it. A queue starts its next item only while fewer than its cap of slots are held.
- The cap is 1 by default. `fleet queue max <name> <n>` sets it from 1 to 8, for anyone who may start a thread. It paces starts; it is not a right, and a thread started directly never counts against it.
- `fleet queue hold <name> on|off` sets whether a sleeping thread keeps its slot, off by default, for the same callers ([ADR 0044](adr/0044-a-held-queue-keeps-a-sleeping-threads-slot.md)). Use it when a slot stands for something the thread keeps while it sleeps, like a machine of a pool.
- Whoever may start a thread may queue one, with the same refusals at queue time, except a coordinator's 8 open workers: a coordinator at 8 queues a ninth, and that item waits until one of its workers ends. `--queue` takes no `--pr`, and a slug already queued in the project is refused (`thread start refused: <project>/<slug> is already queued (<id>)`). Queuing is refused while the fleet is paused, like a start, and once 100 starts are queued in all (``thread start refused: 100 starts are already queued; `fleet queue remove <id>` frees a place``).
- The item keeps the starter recorded at queue time: the thread it starts has that creator and that coordinator, as if started then, even when the session that queued it has ended. Who may act on the thread is the same as for a direct start.
- Before each start, fleet checks that the starter may still start it. A worker's item is `cancelled` when its coordinator is `resolved`, `failed` or `starting` (`coordinator <id> is <state>`), gone (`coordinator <id> is gone`) or no longer a coordinator; a sleeping coordinator still gets its worker. A specialist's item is `cancelled` once that agent is no longer a specialist of the fleet (`specialist <agent> is no longer in the fleet`). An item whose queuing session is no longer recorded is `cancelled` too (`its starter's session is gone`). Your own items are never cancelled this way.
- A start refused before its thread is recorded (its slug or its ticket taken by a live thread meanwhile, for example) ends the item `failed` with the refusal. The queue goes on with its next item. Once the thread is recorded the item is `started` for good: a preparation that fails after that (a branch that already has a PR, for example) fails the thread, which frees the slot and shows in `fleet context` like any failed thread, not in `fleet queue`.
- `fleet queue remove <item-id>` cancels an item still `queued`: you and the interlocutor any, a coordinator its own workers' items, a specialist the items its sessions queued.
- A pause holds every queue: nothing starts until `fleet resume`. An item stays `queued` until its thread row is written, whatever stops the daemon; it is then `started` for good and its thread recovers like a direct start's. A queued start is never started twice and never started again.
- `fleet queue` lists the items (no task text): every `queued` one and the `started` ones whose thread holds a slot, then the `failed` or `cancelled` ones of the last 24 hours. You and the interlocutor also see them under `queue` in `fleet context`.
- A queue stalls while its slots are held by threads that stay `working`, `blocked`, `starting` on an unanswered harness dialog, or `sleeping` in a held queue: `fleet queue` names those threads. Resolve a `working`, `blocked` or `sleeping` one, answer or close the pane of a `starting` one (a closed pane fails it at the next sweep), turn hold off with `fleet queue hold <name> off`, or raise the cap.

## Questions

A thread asks with `fleet question`, like an agent. A top-level thread's question goes to the [decider](interlocutor.md#the-decider), and a discussion's is escalated at once. Only an escalated question shows in *Needs you*. Escalation or 15 minutes without an answer triggers a notification (`fleet: question for you · <topic>`). The question belongs to the thread, so a later session of the same thread asking the same question gets the same record.

- When a session asks a new question, the open questions earlier sessions of the thread left are withdrawn: the new session knows where the work stands. A session's own questions stay open together, with those it asked again.
- A `working` thread with an open question becomes `blocked`, then `working` again once it is answered.
- The answer is typed into the thread's pane: `Your question <id> was answered: <key> (<label>)`, then the question.
- A sleeping thread, or one with no session, is woken for it instead ([below](#sleep-and-wake)).
- An answer that could not be typed (a pause, herdr down, a dialog in the pane) is retried every 10 s, also after a restart.
- A thread takes back a question that no longer matters with `fleet withdraw-question <id>`: it is withdrawn, the thread is `working` again unless another question stays open, and nothing is typed. Only the thread's own live session may (`withdraw-question refused: …` otherwise), and never a breaker question. Asking the same question again reopens it.

### The plan gate

A thread started with `--plan` (or `start --plan` in [Slack](slack.md#talk-to-fleet)) is told in its handoff to write its plan in its handoff note and ask `fleet question --plan --text <the plan in short> --option go=Go --option change=Change` before it edits any file, then to stop until the answer is typed in its pane.

- A plan question is answered only by the owner, in the CLI or from Slack: `answer-question refused: question <id> is a plan review; only the owner answers it` for the interlocutor, a coordinator and the decider.
- The gate is not repeated once the thread has an answered plan question, whatever the answer: later handoffs and wakes omit the `Plan gate:` line.
- `--plan` is accepted only from a thread started with `--plan`, from its live session: `question refused: --plan is for a thread started with --plan` otherwise.
- The question is escalated to you at creation, skipping the decider and the coordinator. It shows as `Plan review: ` followed by the plan, and reaches [Slack](slack.md#what-you-get) like any escalated question. Answer `go`, another option or a text, as for any question.
- A plan question still open two hours after its escalation gets one reminder, sent once through the same owner notification as the escalation (title `fleet: still waiting for you`). The idle ladder's sweep records the reminder, so a daemon restart does not repeat it, and no second one follows. A paused fleet records none until it resumes.
- The gate is a rule in the prompt and a question only you can answer. Nothing blocks a file edit.

### The relay

A relay plans on one profile and implements on another, to keep the costly model for the plan and the grilling:

```sh
fleet thread start <project> --slug <slug> --task-file <task> --profile fable-medium --implement-profile sonnet-medium
```

The thread plans only: its prompt tells it to write the root `PLAN.md`, grill you in its pane when the task asks, and end its turn at `- Status: READY`. It also tells it to leave a READY `PLAN.md` alone until the findings come, to tell you the adversary now runs and that `fleet context <project>` shows its phase, and to send you to `fleet answer-question` when you answer a relay question in its pane. The daemon does the rest, at its sweep, while the pane is idle (or the thread sleeps):

1. It reads `PLAN.md` without following a symlink: the first line that starts with `- Status:` decides, and counts only when it is exactly `DRAFT`, `CHALLENGED` or `READY`. A file over 256 KiB or not UTF-8 counts as no plan.
2. On a READY plan it has not judged yet, it runs one plan adversary: the first `[relay] adversaries` profile ([Configuration](configuration.md#relay)) whose model family is none of the thread's authors (every profile it ran on since it last entered planning, fallbacks included). The adversary is a one-shot in the thread folder, read-only except on Codex, given the plan text, and ends with `verdict: approve` or `verdict: contest`. It contests only for a blocking finding; its minor findings ride along with an approval. With no eligible adversary the relay logs once and waits.
3. A verdict counts only for the plan text it judged: a plan changed since, or an author that joined the adversary's family meanwhile, sends the relay back to planning.
4. `contest`: a contest with no findings counts as a failed run. Otherwise the findings are typed into the planner's pane (round 1 of 2), cut to 7,000 UTF-16 units. The second contest asks you `pass`, `change` or `stop` instead (a project relay with `go: auto` hands over).
5. `approve`: it asks you `go`, `change` or `stop`. Only you answer it, like a plan question: it is escalated at creation, the thread is not `blocked` and cannot withdraw it, and the answer is not typed into the pane. The question gives the adversary's summary before the plan's goal. A plan changed while it is open withdraws it.
6. `go` hands the thread over to the implement profile, with a step saying the plan passed that adversary on that plan's sha256, followed by its minor findings. `pass` hands it over with a step saying you waived the adversary, and the implementer then runs one. Either applies only if `PLAN.md` still has the judged text; the implementer checks that sha256 again before editing. `change`, or a text alone, is typed into the planner's pane. `stop` ends the relay and leaves the thread on its profile.
7. While it implements, a `PLAN.md` the implementer set to CHALLENGED hands the thread back to the plan profile, and the whole condition applies again. The third hand-back asks you `continue` or `stop`; the thread keeps implementing while the question waits, and an answer that is text alone gets the question asked again.

When the relay does not converge, it asks you:

- **6 adversary runs with a verdict and no go**: `pass`, `change` or `stop` on the READY plan, with the adversary's last findings (chain `relay:runs:`). `change` with your text amends the plan and gives the adversary 6 new runs. A hand-back to the planner resets the count too.
- **3 failed runs in a row**: `retry`, `pass` or `stop`, with the last error (chain `relay:failed:`). A crash, a timeout, a spawn error or a contest with no findings gives no verdict and spends no run: the plan is judged again. This count lives in the daemon and restarts with it.

While the adversary runs, a tab `relay:<profile>` in the thread's workspace follows it: its messages and the commands it starts, without their output. The tab only shows the run. Closing it does not stop the adversary, and a tab that cannot open is logged as `relay: no tab for …`. A sleeping thread has no workspace, so no tab. Once the run ends, the [cleanup pass](operations.md#herdr-workspaces) closes the tab within about two minutes. The same text stays in `<thread folder>.adversary.log`, which the next run starts over and which goes with the worktree.

What else touches a relay:

- A question withdrawn because the plan changed restarts the contest count.
- A planner past its context limit is not rotated while the relay judges or asks: `thread <id>: rotation waits: its relay is judging` (or `asking`). A note request typed before then, by an earlier daemon, is dropped; the size check asks again once the relay moves on.
- A manual handover, a fallback or a primary's return never changes the relay's phase.
- A paused fleet does nothing. A restart while the adversary runs returns the relay to planning and spends no run, so the plan is judged again.
- A failed thread has its open relay question withdrawn; once retried, its plan is judged again.

Each relay thread in `fleet context` carries a `relay` object: `phase`, `adversary`, `runs` and `runCap`, `contests` and `contestCap`, and the open `question`. The relay's questions show there with chains `relay:go:`, `relay:contested:`, `relay:runs:`, `relay:failed:` and `relay:returns:`.

#### A project relay

A project's `relay` key ([Configuration](configuration.md#projects)) makes the relay the default for its code threads:

```yaml
relay: { planProfile: opus-medium, implementProfile: sonnet-medium, go: auto }
```

A start in that project that passes none of `--profile`, `--harness`, `--model`, `--implement-profile`, `--pr`, `--plan` or `--discussion` gets `--profile <planProfile> --implement-profile <implementProfile>`, then the same checks as a relay asked by hand: with no eligible adversary, the start is refused. Any of those flags keeps the start as given, so `--model` is how a start skips the relay. `--effort` is kept for the first plan session; after a handover, either way, each session runs its profile's own model and effort.

With `go: auto`, the relay hands over without asking you, with the same print and family checks as step 6:

- **`approve`** hands the thread over at once: `thread <id> relay: plan adversary <name> approved; handed over without asking (project relay go: auto)`.
- **The second contest** hands over too, with the adversary's last findings in the step, logged with `contested twice; its findings go to the implementer` in place of `approved`. The step says they apply to the final plan's sha256: the implementer folds the valid ones, gives its reason for each one it rejects in `## Review Changes`, and sets the plan to CHALLENGED when one blocks it.
- **The run cap and the third hand-back** still ask you.

Findings past 8 KiB, or past the room the wake leaves under its 256 KiB limit, are cut to the start that fits, followed by the path of `<dir>.relay-findings.md`. That file sits beside the handoff note and holds them whole, also past the 32 KiB fleet stores, under a first line naming the adversary run. A reply an older daemon cut at 32 KiB is labeled as such. When even that path does not fit, the handover is refused and the relay waits: `the wake leaves <n> bytes for the adversary findings, too few for the path of their file`.

The key is read when the verdict is applied, so it also covers a relay started by hand in that project.

On [another machine](configuration.md#several-machines), the thread keeps the `go` it left with. The whole relay runs there, the adversary included, and its questions show among yours.

## PRs

With `[binaries] gh`, the daemon reads the threads' PRs every 60 s (every 5 minutes for a quiet sleeping thread, never while paused), with the daemon's own `gh` login. The thread's PR is the newest one from the same repository; forks are ignored.

To save API calls, the open PRs it already knows are checked together, up to 40 per `gh api graphql` call. That call only confirms that a PR has not changed since its thread last read it. After a start, the last read is the one the database holds. For a thread without a PR, it only confirms that its branch still has none. A branch that has one, open or not, and a PR with a new commit, wait, failed check, decision or review get their own read in the same pass, and only that read wakes, sleeps or ends a thread.

These get their own read every time (`gh pr list --head <branch>`, or `gh pr view` for an assigned PR):

- a thread whose PR was never read, or whose known PR is closed or merged;
- a thread without a PR whose worktree is on another branch than the recorded one;
- a thread idle long enough to sleep, or with a wake or a review to follow;
- a PR the shared call cannot answer;
- a branch followed in a checkout that no longer points at the PR's repository, or that has remotes on several repositories;
- a PR followed by its branch when the daemon's environment sets `GH_REPO` or `GH_HOST`, or when a remote of the checkout is on another host (`ssh.github.com` included).

A group that fails halves the size of the next ones, which doubles again after ten passes without a failure. When GitHub is out of reach, the group's one call counts as the read of each of its PRs, and the next pass reads them again.

A sleeping thread is read every 5 minutes instead, unless its checks are running or a wake waits for it. A merge or a review on a sleeping thread's PR can take up to 5 minutes to show. When GitHub answers with its API rate limit, the daemon stops its own PR reads for 15 minutes ([Operations](operations.md#logs)).

An open PR waits on one of:

| Wait | Meaning |
| --- | --- |
| `checks running` | A check has not completed. |
| `checks failed` | A check failed. |
| `draft` | The PR is a draft. |
| `awaiting review` | Checks green, no review decision. |
| `changes requested` | A reviewer asked for changes. |
| `approved, waiting for a merge` | Ready for you to merge. |

When the daemon finds the PR open, out of draft, with all checks green and no review decision yet, its head is marked ready (`prReady` in `fleet context`). A read from an awake thread can keep the previous marker until the fuller read after it sleeps. This marker is separate from the owner's `PR #<n> ready for review` notification: the [owner PR watch](slack.md#your-prs) requires green checks and no unresolved review thread from someone else, and for a PR of another author a conforming validator verdict.

Without `gh`, threads do not read their PRs and never sleep. The log says so once at start.

## Sleep and wake

A sleeping thread burns nothing. It goes to sleep when all of these hold:

- it is `working`, and its pane has been `idle` or `done` for 2 minutes;
- its PR is open, and the PR's head is its branch's head;
- it has no open question, no undelivered answer, no pending wake and no worker's question to answer.

The daemon then closes the thread's session and pane, whatever its harness, and logs `thread <id> sleeping: PR #<n> <what it waits on>`. No pane stays open and no context is cleared: a wake starts a fresh pane from the handoff note. When the PR head is not the branch head, it stays awake (`thread <id> stays awake: the PR head … is not the branch head …`).

You can put a resting thread to sleep yourself with [`fleet thread sleep <id>`](cli.md#fleet-thread-sleep-thread), or from the Fleet window, PR or not; it is logged `thread <id> sleeping: the owner put it to sleep`. A `fleet thread steer` wakes it, as a click on it in the window does.

A coordinator with live workers sleeps the same way once its pane has been idle for 2 minutes, with no open question, no undelivered answer and no pending wake, logged `thread <id> sleeping: waits on its workers`. It needs a top-level thread (not a discussion) with no branch, at least one worker not resolved or failed, and the project's `worker` and `question-answered` wake rules on. A worker change, a question or an answer wakes it.

A sleeping thread wakes on these rules:

| Rule | Event | Turn off |
| --- | --- | --- |
| `checks-failed` | A check failed on the PR head; a cancelled check alone does not count. Once per head: a new push can wake it again. | `rules: { checks-failed: false }` |
| `checks-passed` | The checks are green on the head of a PR that is still a draft. Once per head. The thread never watches its CI: it ends its turn and this wake comes. | `rules: { checks-passed: false }` |
| `review-commented` | A repository peer (owner, member or collaborator) or a bot other than the PR's author submitted a review with comments or changes requested. Reviews from anyone else stay visible as feedback events but never wake the worker. | `rules: { review-commented: false }` |
| `question-answered` | You answered its question while it had no session. | `rules: { question-answered: false }` |
| `worker` | One of its workers changed while it slept. | `rules: { worker: false }` |
| `resumed` | The pause put it to sleep, and you resumed; or its turn stopped on a usage limit that has reset ([below](#a-usage-limit)). | always on |
| `rotated` | Its context passed its limit ([below](#rotation)). | always on |
| `asked` | The interlocutor asked it something ([below](#ask-a-thread)). | always on |
| `job-done` | A `fleet run` command started for it ended ([below](#run-a-long-command)). | always on |
| `turn-failed` | Its Pi turn stopped on an API error ([below](#a-turn-that-failed)). | always on |

A wake starts a fresh pane named `<id>` and types the wake handoff: the thread's handoff, `You are woken for:` with one line per event, its handoff note, and for a branch the output of `git log`, `git diff --stat` and `git status` against its base. The thread is then `working`, logged `thread <id> woken: <rules>`.

The 10 s sweep starts up to 4 waiting wakes side by side, oldest thread first, and starts the next one as soon as one ends. It does not wait for them, so an agent that does not come up holds no other thread. A thread whose last start failed goes after the others. With 4 starts in flight, the asks, answers and handovers that the sweep finds wait for one to end. Meanwhile the sweep neither ends such a thread, nor hands it over, nor moves its relay on, as if its agent were starting; after a pause or a restart too, until the first try. A steer, an answer, a handover or a job result that just came in starts its thread at once, above the 4 if needed.

Keep the note concise: objective, decisions, progress, checks, blockers and next
action, with paths to detailed evidence instead of copied logs or transcripts.
The complete wake prompt is capped at 256 KiB. Notes up to 64 KiB are included
whole when the complete prompt fits. A larger note is left on disk and normally
replaced by an instruction to read it in full, in chunks if needed, before
continuing. If the complete prompt exceeds 256 KiB, the daemon instead uses
short read/run pointers for the note and branch output, regardless of note size.
If this compact prompt is still too large, the wake is refused. The note file
is not truncated by either path.

- A `checks-failed` or `checks-passed` wake not delivered yet is dropped once the PR moves to another head.
- The handoff is typed only into an `idle` or `done` pane. A dialog waits for you: `thread <id>: the agent shows a dialog; answer it, then the daemon types the wake`.
- A failed wake is logged once (`thread <id>: cannot wake: <error>`) and retried every 10 s. When its session has failed to start for 10 minutes and at least 3 times, the thread fails: `cannot start its session after <n> attempts: <error>`. `herdr server is not running` does not count. When the failed start had opened a pane, the error ends with its last lines, up to their last 500 characters (`<error>; the pane shows: <line> / <line>`), so the harness's own message, such as a refused model, shows. The frames of a Node, Bun or Rust stack are left out of these lines, so the one that names the error stays. A delivered wake, a handover, a daemon restart or 2 minutes without a failure (a pause) starts the count again.
- A thread with a wake pending never sleeps.

### Idle ladder

![Animated diagram: an idle thread gets a nudge, 30 minutes later a fresh session, 30 minutes later one question that the decider takes; at most one of each a day.](../assets/docs/idle-ladder.gif)

A `working` thread, not a discussion, whose pane stays `idle` or `done` climbs three steps, 30 minutes apart ([ADR 0039](adr/0039-the-daemon-hands-the-chief-what-it-cannot-settle.md)). It must have no open question, no usage-limit wait, no PR wait and no breaker hold. The project's `idle-ladder` rule must be on (default), and the fleet not paused. The daemon checks every 60 s.

1. Nudge: the daemon types one fixed text into the pane (`ladder: thread <id> nudged`). It is not an owner decision.
2. Handover: the thread is handed over to a fresh session whose step says what was tried (`ladder: thread <id> handed over`). It is skipped when the watchdog recovered the thread in the last 24 hours. A handover that fails goes straight to the question, which names the failure.
3. Question: the daemon records one question from the thread, chain `ladder`, not escalated. The [decider](interlocutor.md#the-decider) takes it, and its fallback escalates it if it is left open.

The step never goes back within 24 hours: a thread that works again and idles again resumes at the next step, so it gets at most one nudge, one handover and one question a day. The row (table `ladder`) is dropped when the thread resolves, or after 24 hours with no idle episode.

A thread whose [done claim](#done-claim) is open waits like any thread with an open question; once the chief answers, the ladder starts over.

A discussion gets no nudge and no handover. When its pane is `idle` or `done` for 30 minutes, it is `working` with no `done` mark, it has a non-empty report, and it has no open question, the daemon records one question from it, chain `report`, not escalated. It says the discussion seems finished and offers `fleet thread resolve <id> --reason done`, or an answer that continues it. The question id carries the day, so a discussion gets at most one a day.

### Done claim

A thread that is not a discussion and has no open PR ends by claiming it is done: `fleet thread done --evidence "<what proves it>"`, from its own open session while it is `working` or `blocked`. Evidence is 1 to 4096 bytes. The daemon stores it and records one question from the thread to the chief, chain `done`, with the `--done` condition and the evidence. A new claim while one is open updates the evidence and raises no second question. The chief checks it, then runs `fleet thread resolve <id> --reason done`, or answers with what is missing, which types the answer into the pane. A thread with an open PR is refused: its PR ends it. A discussion is refused too: it ends with its report.

A thread that [another machine](configuration.md#several-machines) placed here claims it the same way. The chief of the machine that runs it checks the claim. Without one there, the claim goes to the owner, among the questions of the machine that placed it.

### A mode switch

After `fleet mode <name>` ([Configuration](configuration.md#modes)), a thread whose session was started under another mode, and whose launch differs under the new one, moves at its next wake: when its pane is `idle` or `done`, the daemon ends that session (`thread <id>: session <session> ends: the mode switch changes its launch`) and the wake starts a fresh pane from the handoff note, on the new harness or account. A busy pane, or an idle one with typed input or background work on its screen (`thread <id>: session <session> kept until the next wake: <why>`), is kept: the wake goes to it, and a later wake moves it. The thread's record, branch and note stay as they are. When the new mode changes the kind of a thread's profile, the daemon resets the thread's model and effort to the profile's at its start; a start held on a mode that cannot load leaves them as they are.

### A PR follow-up profile

A project's `followUpProfile` names a `[profiles]` entry, such as a cheaper model, for work that only answers its PR. A wake runs on it when it starts a new pane and every one of its rules is `review-commented`, `checks-failed` or `checks-passed`. Any other rule in that wake keeps the thread's own profile. The choice holds for the session the wake starts: a later wake typed into that live session, of any rule, stays on it. The log reads `thread <id> woken: <rules> on profile <name>` when the wake starts the session and types its handoff at once.

The profile replaces the thread's harness for that session only, with its own model, effort and args: the thread's `--model` and `--effort` do not apply. Rotation and the context limit stay the thread's. It is skipped when its kind is not the thread's harness, when its usage-limit family is not the one the thread runs (a pi model of another provider, or a pi model with no `<provider>/`, read from `model` or a `--model` in the args), and while the thread runs on a [fallback profile](#a-fallback-profile), so a usage limit it hits marks the thread's own family. The session is labelled with the follow-up profile, so `fleet cost` counts its tokens there. Give it the project's `--settings` args, since it does not inherit `threadHarness.args`.

A thread started from a PR event, by the `Handle feedback`, `Fix CI` or `Fix conflicts` buttons in [Slack](slack.md#your-prs) or by an [automation](automations.md#conflicts), starts on this profile too, whatever its kind, and keeps it afterwards. `fleet thread start --pr` does not: it takes `--profile`.

## Run a long command

`fleet run --thread <thread> -- <command> [args...]`, from the owner's terminal outside every Fleet pane, hands a long command to the daemon and returns `{ job, log }` at once. Fleet runs the command for the named thread and wakes that thread when it ends, even after a rotation or a sleep. Model sessions run commands through their harness instead; the daemon refuses their `run` calls before it handles command arguments, including calls from sessions delegated other owner actions. That gate reads the caller's process ancestry, so a session child that breaks its parent chain and is reparented to init is classified as the owner again and still passes. Every owner-only command shares this gap on macOS, where Fleet does not close it yet. On Linux such a child is refused while its environment names the open session ([ADR 0053](adr/0053-on-linux-the-owner-is-told-by-ancestry-and-environment.md)).

- The command is the argv after `--`, with no shell (`fleet run --thread <thread> -- sh -c '<script>'` for one). Its cwd is the owner's terminal cwd, which must be inside the target thread's folder once both are resolved (`run refused: <cwd> is outside thread <id>'s folder <dir>`). Its environment is exactly the owner's terminal environment, plus `FLEET_JOB_ID` on Linux, so it carries no `FLEET_THREAD`, unlike a thread's own commands. Its stdin is empty; stdout and stderr are appended to `<data dir>/jobs/<job>.log` (the folder is mode 0700). It is a daemon child in its own process group.
- Refused: every Fleet session, a missing or ambiguous target thread, a thread that is not working, blocked or sleeping, an empty command, and any run while the fleet is paused (`the fleet is paused`). A pause does not kill a job already running.
- While the job runs, a process under it or in its process group is never taken for the owner or a session: `fleet` calls from it are refused as `caller is fleet job <job>`. A process that leaves the group (`setsid`) is still refused while its parent chain reaches the job's leader.
- When the command exits, fleet kills what is left of its group and wakes the thread (rule `job-done`, always on) with `job <job> (`<command>`) exited <code> after <n> min; log <path>`, then the last 10 lines of the log, each cut to 160 characters. Unlike a PR wake, a `job-done` wake is delivered whatever session it names.
- A job still running after 3 hours has its group killed: `killed after 3 h`.
- `fleet run --thread <thread> --resource <name> -- <command>` runs the command only while no other job of that resource runs, across threads: a bench or a device two jobs must not share. The name is 1 to 64 characters, a letter or digit then letters, digits, `.`, `_` or `-` (`run refused: invalid resource <name>`). The reply adds `queued`: `0` when the job started, else the number of jobs of that resource ahead of it, with log `job <job> of thread <id>: <command> queued for <resource>`. Waiting jobs start first in, first out when the job ahead ends; a pause holds them until `fleet resume`. A waiting job whose thread no longer runs is dropped (`job <job> of thread <id>: dropped, its thread no longer runs`); one that cannot start wakes its thread with `job <job> (`<command>`) could not start: <error>`. `fleet job stop` on a waiting job drops it and wakes the thread with `job <job> (`<command>`) stopped by request before it started`; a resolve drops it with no wake, and a daemon stop with the stop wake below. A waiting job leaves `<data dir>/jobs/<job>.waiting` (thread and resource); after a crash, the next start wakes the thread with `job <job> waiting for <resource> ended with the daemon before it started; run it again` and removes the record.
- Resolving the thread kills its jobs and waits for them before the worktree goes, with no wake.
- Jobs are not kept across a daemon restart: stopping the daemon kills them and wakes each thread with `job <job> (`<command>`) ended: the daemon stopped; run it again`.
- Each running job leaves `<data dir>/jobs/<job>.pid` (leader pid, start time and thread); after a daemon crash, the next start kills a leftover group whose leader still has that start time, logs it, wakes the thread with `job <job> ended with the daemon, its result unknown; run it again; log <path>`, and removes the record.
- Logs stay in `<data dir>/jobs`; fleet does not prune them.

### Project setup

A project's `setup` key ([Configuration](configuration.md#projects)) is a shell command for a fresh worktree. Once the start handoff is delivered and the thread is `working` (on the start call, or on a later sweep when the start waited on a dialog), fleet runs `sh -c <setup>` in the worktree as a job of the thread.

- **Environment**: the daemon's, with a pane's additions (the enriched `PATH`, the configured homes), plus `FLEET_THREAD=<thread id>` and `FLEET_REPO=<the project repo>`.
- **End**: it wakes the thread like any job, with the exit code (`127` for a missing command) and the log tail. A daemon stop ends it with the stop wake above. A setup that cannot be spawned logs `thread <id>: setup cannot start: <error>` and wakes the thread with a `job-done` wake saying so.
- **Again**: a wake runs setup again when Fleet recorded a cache purge for that thread. A thread that failed before its start handoff gets its setup on its next handover, with a `setup-notice` wake saying so.
- **Never**: discussions, folder threads, rotations and panes that fail to start run no setup.

Fleet records each setup it starts under `<data dir>/jobs/<thread>.setup`, and the thread's resolve removes that record. A start whose handoff cannot be sent fails the thread and closes the pane session it opened, so no pane or open session row stays behind.

### Worktree files

Set `worktree.sleepCaches` on a project with a setup that restores the listed files. Fleet only detaches ignored files or directories whose path matches the list and contains no tracked files. A normal sleep needs a confirmed pane close and no running, queued or stopping Fleet job that uses the worktree. A daemon pause, an interrupted sleep or a pane that already exited without close confirmation leaves the caches alone. Setup runs as a job on the next wake after a purge. Wait for the job result before using the restored files. If the project no longer has a setup at that wake, the wake tells the thread to reinstall its dependencies itself.

Set `worktree.envFiles` to use local templates such as `.env` or `.env.local`. Fleet copies regular ignored templates from the repository checkout into each new worktree as private files. After a purge it can fill in missing copies when setup runs again. An existing copy takes precedence. At resolution Fleet preserves a copy if it differs from the current template or the template is unavailable.

Set `worktree.yarnClassicCache` to the absolute path returned by `yarn cache dir` for Yarn 1. On macOS, after a successful setup job Fleet checks for files that match the stock cache and can share APFS data blocks with it. Each worktree retains its own files and generated postinstall output. Keep the cache on the worktree's volume and wait for the setup result before changing dependencies. Fleet skips files it cannot share safely. A Fleet job still running in the worktree when setup exits skips sharing. While the sharing pass runs, Fleet refuses new jobs in that worktree. The configured setup result is reported normally.

## Activity and failed turns

`fleet context` gives each thread with an open session `activity`: `{ tool, running, at, stalled }`, read from its transcript (Claude and Pi). `tool` is the newest main-chain tool call as `<name>: <summary>` (the input's `command`, `description`, `file_path`, `pattern`, `prompt` or `url`, cut to 120 characters), `running` is true while no tool result follows it, and `at` is the transcript's last write. `tool` is `<name>` alone while the thread has a [private message](cli.md#fleet-inbox-operation---file-reply-file) to answer. `stalled` is true when the thread's `pane` is `working` and `at` is more than 10 minutes old: the chief reads the pane and tells you which tool or subagent hangs. `activity` is `null` without an open session or a readable transcript. Each thread also lists its `jobs`: a running one as `{ job, command, startedAt, log }`, with `resource` when it has one, and a waiting one as `{ job, command, resource, queuedAt, log }` ([Run a long command](#run-a-long-command)).

### A turn that failed

A `working` or `blocked` Pi thread whose pane is restful and whose newest assistant entry stopped on an API error (`stopReason: error`, a rate limit for example), with no user entry after it, gets a `turn-failed` wake once that entry is 5 minutes old: `your last turn stopped on an API error at <at> (<message>); continue the task from where it stopped`. An owner interrupt (`aborted`) never counts. After 3 such wakes in an hour fleet records no more and logs `thread <id>: its turns keep failing on API errors (<message>); the owner continues it`. A pending wake holds a rotation, and the check runs before it.

### A usage limit

A Claude or Pi turn can stop on a provider's usage limit: a 5-hour window, a weekly or monthly limit, credits. fleet reads it from the newest assistant entry when its message names a usage limit, a hit limit (`You've hit your limit`), a spend limit, an exhausted capacity, an exceeded current quota or an insufficient balance: on Claude Code an API error entry with `error: rate_limit`, on Pi a `stopReason: error`. A plain `429` (`Rate limit reached for requests`, `overloaded`, a per-minute quota) is not a limit: on Pi it takes the failed-turn path above.

fleet reads the reset from the message: `resets 3pm (Europe/Paris)` or `resets 12:30am (…)` is the next such time after the stop, `resets Oct 5 at 9am (…)` that date, `reset after 1h49m1s` the stop plus that duration. Any other limit retries an hour after the stop. Until the reset, `fleet context` gives the thread `limitedUntil`, the board shows `Limited until <HH:MM>` (with the day when the reset is a day or more away) while its pane is idle or the thread sleeps, a coordinator reads `stopped on a usage limit until <time>` instead of `idle in its pane`, in a worker update even when it was told the worker was idle at the same head, and the log says `thread <id> stopped on a usage limit until <time>`. Once the reset has passed, fleet records one `resumed` wake for that stop: `your turn stopped on a usage limit that reset at <time>; continue the task from where it stopped`. It is typed into the thread's pane, or into a fresh pane if the thread fell asleep meanwhile. A limit stop is not a failed turn, so the cap of 3 does not count it. If the limit still holds, the new stop gets its own wake at its own reset, up to 4 limit wakes per thread in 24 hours. Past that, fleet drops the mark and logs `thread <id>: it keeps stopping on usage limits (<message>); the owner continues it`, so a limit that never lifts (a balance) stops spending turns. A turn that runs past the stop, because you or the agent went on, drops the mark.

### Coordinator quota fallback

The owner, or the chief on the owner's instruction, can opt one coordinator into the profiles in [coordinator-profiles.toml](coordinator-profiles.toml), after merging them into `fleet.toml` and loading the configuration:

```sh
fleet thread start intake --slug security --task-file /path/to/task.md --profile coordinator-sonnet
```

Use an existing project in place of `intake`. On a recognized usage-limit stop, the existing fallback mechanism hands this coordinator over to Pi `zai/glm-5.3` with `--thinking high`, preserving its task, step, handoff note and worker relationships. It returns to its primary after reset at a safe boundary. An ordinary tool error does not switch providers. Without `--profile coordinator-sonnet`, this opt-in fallback does not apply.

For a deliberate manual switch of an existing idle coordinator, the owner or chief can use:

```sh
fleet thread handover intake/security --profile coordinator-glm --step-file /path/to/current-step.md
```

This manual switch has no quota reset timer; hand it back explicitly with `--profile coordinator-sonnet`. A coordinator never hands itself over. Existing workers retain their own profiles, and a new worker without `--profile` still takes its project's `threadHarness`. A Claude account limit may therefore leave Claude workers limited even while their coordinator runs on Pi. The fallback is subject to provider availability and is not a measurement of coordination quality or savings.

### A fallback profile

A thread that runs on a [profile](configuration.md#profiles) with a `fallback` list does not wait for the reset. fleet hands it over to the first fallback that is free and independent:

- A family is the provider: `anthropic` for Claude, `openai` for Codex, the `<provider>` of a Pi `<provider>/<model>`. A Pi session with no model has a family fleet cannot name, which counts as every family.
- Free: no live thread is waiting on a usage limit of that family, and no thread on a fallback has a primary of that family whose limit has not reset. A Claude limit holds for the whole account, so another Claude profile is not free.
- Independent: no sibling (another thread of the same coordinator: a recipe writer, a reviewer) ran a session of that family. A thread with no coordinator has no siblings.

The handover keeps the thread's step and types `your turn stopped on a usage limit of profile <P> until <time>; handed over to profile <F>: this is a fresh session; continue the task from where it stopped`. The log says `thread <id> stopped on a usage limit of <P>; handed over to <F> until <primary> resets at <time>`. A thread on a fallback that stops on a limit again picks from the fallbacks after it in its primary's list, never one it already left, and once its primary has reset it goes back there instead. With no usable fallback, it waits for the reset as above, and the log says once `thread <id>: no fallback of <P> is free and independent; it waits for the reset at <time>`.

Once the primary's limit has reset, a working or blocked thread whose pane is at rest is handed over back to its primary (`the usage limit of profile <P> reset at <time>; back on profile <P>: ...`). A sleeping thread gets its primary as its profile, and its next wake runs it. The log says `thread <id> back on <P> after the reset`. A thread that fell asleep on its fallback's limit also gets a `resumed` wake. A handback refused (a busy pane, an open question) waits for the next sweep, and the log says once `thread <id>: cannot hand it back to <P> yet: <why>`. A handover of your own ends the fallback. A thread past the 4 limit wakes a day does not fall back: the owner continues it. A primary removed from `fleet.toml` meanwhile leaves the thread where it is: `thread <id>: its primary profile <P> is gone; it stays on <F>`.

## Pause

`fleet pause` sends `esc` to every working pane. A thread whose agent was working at that moment goes to sleep: its session and pane close, logged `thread <id> sleeping: interrupted by the pause`. After `fleet resume`, it wakes with the `resumed` event in a fresh pane.

The walk over the panes stops at a `fleet resume`: while the fleet stays resumed, a pane that works after the resume is never sent `esc` by the earlier pause.

A thread whose pane was idle, done or blocked keeps its session. A daemon started while paused does the same with the working panes it finds. Folder threads sleep the same way.

## Rotation

![Animated diagram: a Claude thread stays under 150k tokens while compacting three times; at 3 of 3, fleet asks for the handoff note, runs /clear to reset the compaction count to 0, and types the handoff note back into the fresh context.](../assets/docs/compaction-rotation.gif)

A thread's context has a limit of 150k tokens, or the `contextLimit` of its effective harness: its named profile's, or else its project's inline `threadHarness` ([Configuration](configuration.md#profiles); 40k for a Pi profile on a local provider). The figures below show the default. On the 10 s sweep, the daemon reads the size of each idle `working` or `blocked` thread at most once a minute, from its harness transcript. A Claude thread that has compacted 3 times in its current context is rotated the same way even under the limit, since repeated compactions keep summaries of summaries; the log then reads `over the limit (compacted 3 times)`. The count covers the last 16 MiB of the transcript and restarts with each reset. Past the limit, it waits until that transcript has not moved for 10 minutes, so a rotation never cuts a conversation you are having with the thread (`thread <id>: rotation waits: its transcript moved in the last 10 min`). Then:

1. It asks for the handoff note: `Your context is past its limit (<n>k > 150k). Write your handoff note to <note path> now: …`
2. Once the note is written and the pane idle again (or after 10 minutes in any case), it sends the reset command (`/clear` or `/new`).
3. It types the wake handoff with the `rotated` event, the note and the branch into the same pane.

A thread that already wrote its note in this context, at most 30 s before its transcript's last write, skips step 1: its note covers its last turn, so the daemon resets at once (`thread <id> rotates: over the limit (<n>k > 150k); its handoff note is fresh`). If that reset meets a dialog, the next sweep checks the size, the quiet time and the note again.

A thread with an open question rotates too: the `rotated` event repeats the question and how to withdraw it if it is stale, and the thread stays `blocked`. A pane that shows a dialog is never reset: when herdr refuses the reset for a dialog, the rotation waits for a later sweep. The daemon remembers that it asked for the note across a restart and across a postponed reset, so it asks once; an answer that lands meanwhile cancels that rotation, and the next sweep asks again if the context is still past its limit.

After a `/clear`, a Claude pane gets `/rename <its title>`; a rename that fails is logged and the handoff follows.

If the reset does not settle, it starts a fresh pane instead. A draft in the input box holds both steps (`thread <id>: rotation waits: the input box is not empty`). So does background work a Claude turn left running, since `/clear` kills it: the turn line ends with `· 1 shell still running` and the log says `thread <id>: rotation waits: 1 shell still running in the background`. A Pi thread waits for an empty editor too; Pi leaves no background shell, so only the draft check applies.

A rotation that resets the pane keeps that process's harness args; a fresh pane starts from the thread's profile as `fleet.toml` has it at the last daemon start.

A discussion rotates the same way, never because it went cold.

## Breakers

Breakers stop loops and ask you before going on. Each asks a question with the options `continue` and `stop`.

| Breaker | Trips when | Question |
| --- | --- | --- |
| Rotation | 3 rotations in 30 minutes. | `thread <id> rotated 3 times in 30 min (last <n>k), keep rotating?` |
| PR wakes | The five newest handoffs of one rule have the same cause as a sixth wake: the same failed checks, or the same reviewer. Wakes typed in one handoff count once, and a wake joining a pending handoff counts nothing. | `5 attempts on checks <names> without progress (thread <id>), continue?` (or `reviews by <reviewer>`) |
| PR review relaunch | A `review-commented` wake by a reviewer whose newest delivered handoff started at the same PR head: the thread pushed nothing since. It asks at once, without waiting for the fifth handoff, unless the thread is still working on that answer. A new push re-arms it. Checks wakes are not concerned. | `<reviewer> relaunched on PR #<n> with no new commit since the last answer (thread <id>), continue?` |

- `continue` allows 3 more rotations, or counts only the wakes after your answer.
- `stop`, or an answer with only a text, holds that rotation or that cause for good. Nothing is asked about it again.
- A held PR wake is not recorded, so the thread stays asleep. Another cause, or checks that all pass, is progress.
- The PR wake breaker's question never blocks the thread and is not typed into its pane. It is an ordinary question of the thread, so once the decider escalates it, or it stays open for 15 minutes, [Slack](slack.md#what-you-get) posts it like any other. This caps the CI-fix wakes of a thread.

## Time budget

A thread that is not a discussion, resolved or failed has a budget of 4 hours of pane session time. The daemon sums the time its pane sessions overlapped since the thread started, or since its last `Extend`. Past 4 hours it raises an owner event `Thread over budget` (a herdr notification `fleet: thread over budget · <slug>`, and a [Slack](slack.md#what-you-get) message) with `Extend` and `Resolve`. Nothing stops the thread. A discussion has no budget, and the event closes by itself when the thread resolves or fails.

- `Extend` sets the budget start to now and closes the event with `Extended`; the next event comes after 4 more hours of pane time.
- The event closes when the thread resolves.
- Pane sessions record no token usage, so time is the measure.

## Token alert

![Animated diagram: fresh tokens from a working thread fill a daily meter while cache reads do not count; crossing 5M sends you one alert with Dismiss while the thread keeps working unthrottled; the daily counter resets at local midnight without repeating after dismiss or restart.](../assets/docs/spend-alert.gif)

Once per local day, a thread that is not a discussion, resolved or failed, and whose pane sessions overlap the current local day, is measured: the fresh tokens its pane sessions spent since local midnight, read from the harness transcripts (input without cache reads, plus output; plan adversary sessions are not counted). When the measure passes `[alerts] thread_tokens_per_day` ([Configuration](configuration.md#fleettoml)), the daemon raises one owner event `Thread over its daily token threshold` (a herdr notification `fleet: thread over its daily tokens · <slug>`, and a [Slack](slack.md#what-you-get) message) with `Dismiss`. Nothing stops or throttles the thread. `0` turns the alert off. See [ADR 0043](adr/0043-thread-spend-alert.md).

- The check runs at most every 10 minutes. A transcript read that hits its size cap is marked `partial` in the event.
- A sweep waits for one transcript read per folder that still has a thread not yet alerted today. A transcript past the per-file read cap is read only up to the cap, so the tail of today can be missed; the daemon log names such partial reads once per thread and day.
- A thread raises at most one such event per local day, also after a dismissal and after a restart.
- The event closes when the thread resolves, fails or is gone, and when the local day ends.

## Ask a thread

The interlocutor asks a live thread from its exchange, and a coordinator asks one of its own workers from its pane:

```
fleet ask thread <thread> (--request <text> | --request-file <path>) [--wait]
```

`<thread>` is a thread id, `<project>/<slug>` or a bare slug of a live thread; a slug two live threads share is refused with both listed. A specialist asks the threads its sessions started. It may also ask existing code threads whose recorded repository has a GitHub origin assigned to that specialist in `specialist.repos`, regardless of creator or project. The origin is matched case-insensitively; each repository can be assigned to only one specialist, and duplicate assignments prevent startup. A missing or unreadable local origin grants no extra permission. The recorded path must be the repository root; origins inherited from a parent repository or global Git configuration grant no permission. This grants no additional thread control or private source access; requests and ordinary answers may relay source data. Any other caller is refused: ``ask thread refused: only chief-of-staff, the thread's specialist or its coordinator asks a thread; a thread asks its coordinator or the owner with `fleet question` and reads other threads in `fleet context` ``. The asks a thread sent show in its own `fleet context` (`self.asks`), open or answered in the last 24 hours.

The thread must be `working`, `blocked` or `sleeping`. On the 10 s sweep, fleet types `fleet: ask <ask-id> from chief-of-staff:` (or `from <project>/<slug>` for a coordinator, `from <name>` for a specialist) and the request into the thread's pane, once it is `idle` or `done` with an empty input box. A request over 6000 characters is cut to its first 2000, with a pointer to `fleet ask-result <ask-id>`. A sleeping thread gets an `asked` wake.

Only that thread's session answers, with `fleet answer <ask-id>`. The ask expires when the thread resolves.

## Resolve

A thread is resolved:

- when its PR is `MERGED` or `CLOSED`;
- or when you run `fleet thread resolve <thread>` (an id, `<project>/<slug>` or a slug), also while paused.

The daemon ends its session, withdraws its open questions, then cleans up without ever forcing:

- **Worktree**. Fleet verifies the checkout's HEAD against the refs freshly advertised by `origin`: its `HEAD`, the thread's branch, the recorded base branch and the known PR's head ref. A commit pushed only to another branch does not count. Fleet also requires a nonempty handoff note next to the worktree. These checks also apply when the owner runs resolve. Fleet keeps worktrees with uncommitted changes, unknown ignored files or local environment overrides. It also keeps worktrees with assume-unchanged or skip-worktree entries, including sparse checkouts whose flags prevent a complete inspection. Configured regenerable paths and ignored caches (`node_modules` at any depth, `packages/*/dist`, `target`, `.nx`, `.husky/_`) can go with the worktree when they contain no tracked, unignored or local environment files. Untracked root Markdown reports are first copied next to the handoff note as `<id>.<file>`. A conflicting saved report keeps the worktree. Fleet also preserves ignored Etabli plans:
  - an ignored root `PLAN.md` is first saved as `<id>.plan.md` next to the handoff note, over an older copy. One it cannot copy safely keeps the worktree: `worktree kept: PLAN.md is not a regular file`, `… is over 1048576 bytes`, or a disk error;
  - each ignored plan archive in `docs/plan/` is first copied to the repo's own `docs/plan/`, never over a different file. One it cannot copy safely keeps the worktree and says why: `worktree kept: docs/plan/<file> differs from the repo's`, `… is not a regular file`, `… is over 1048576 bytes`, `… is not a plan archive` (a name other than `<letters, digits, . _ ->.md`), or `… is not ignored in <repo>`. A name that is not UTF-8 (`worktree kept: docs/plan holds a name that is not UTF-8`), a repo `docs/plan` that is a symbolic link (git's `fatal: pathspec 'docs/plan/<file>' is beyond a symbolic link`) or resolves outside the repo (`worktree kept: <repo>/docs/plan leaves the repo`), or a git or disk error keeps it too. A `.DS_Store` there is left out.
- **Removal**: a worktree git lists is first renamed to `<id>.<ms>.removing` next to it, so `git worktree remove` only drops git's entry and a git timeout cannot leave it half deleted. Once moved, it is read again: work that came meanwhile puts it back and keeps it. If its folder was made again in the meantime, it stays at `<id>.<ms>.removing` and the reason gives its address (`worktree kept: worktree left at <path>`). It is then renamed to `<id>.<ms>.deleting` and deleted in the background, with any other `<id>.<ms>.deleting` left in that folder by a stopped daemon. A rename that fails keeps it in place (`cleanup failed: cannot move it aside: <error>`). A failed `git worktree remove` puts it back and keeps it with git's error, unless git no longer lists it, which counts as removed. A worktree left at `<id>.<ms>.removing`, by a stopped daemon or a failed put-back, is put back at the next cleanup, then checked like any worktree.
- **Cleanup errors**: an inspection, identity or removal failure reads `cleanup failed: <reason>` (shown as `Cleanup failed` in `fleet topo`), rather than claiming that work was saved. Cleanup git errors use the C locale. Identity checks still refuse bare directories, symlinks and another repository; fleet never changes `core.bare` to make cleanup succeed.
- **Branch**: after a merge, the local branch is deleted when its head is the PR's last head. A branch with later commits is kept. A closed PR or your own resolution keeps it.
- **Folder thread**: the folder is kept.

The handoff note and the project's `reports/` remain after cleanup. When local files need review, the remote cannot verify HEAD or the handoff is missing, the board shows why Fleet kept the worktree, and `kept` in `fleet context` says the same. The reason names the condition: `HEAD is not verified on origin`, `handoff note missing or unreadable`, `uncommitted changes`, `contains a submodule` (one that was initialised), `contains a mount point`, `worktree changed during cleanup`, `ignored local files: <path>` or `local environment file: <path>` (the first ignored path that blocks), `cannot confirm the pane stopped`, `a job still uses the worktree`. A remote authentication or timeout error remains visible if its retries are exhausted. If Fleet cannot confirm the pane stopped or a job still uses the checkout, run resolve again after the processes stop.

A resolved thread that kept something is cleaned again, depending on why it kept it:

- A `cleanup failed:` worktree or a branch kept by a git or disk error, or a worktree fleet could not move aside, is cleaned again every 10 min, up to 3 attempts (`threads.kept_attempts`, `kept_retry_at`).
- At daemon startup, legacy transient `worktree kept:` errors are reclassified as `cleanup failed:`. Existing cleanup failures get one recheck on the next sweep, including exhausted errors; this consumes remaining retry budget without resetting it. A restart before that sweep keeps the recheck available. A missing parent folder postpones the recheck, and further sweeps do not repeat it once the budget is exhausted. Dirty work, detached commits and plans are checked again before any removal.
- Reasons the decider can repair, such as a plan archive problem or recoverable Git error, go once to the [decider](interlocutor.md#the-decider). It fixes the cause when that is safe and runs `fleet thread resolve <id>` again.
- What it cannot fix stays for you, under *Failed / stopped* in `fleet topo`, not *Needs you*. Clean it up yourself, then run `fleet thread resolve <id>` again to remove what's left. The log says `decider: thread <id> left to the owner: <kept>: <why>`.
- To drop a kept worktree you do not want, run `fleet thread resolve <id> --discard` (you or the interlocutor, on a resolved thread only). It needs the worktree on the thread's own branch (otherwise `checked-out branch changed`) and removes it even when HEAD is not verified on origin, the handoff note is missing or ignored local files remain, which are deleted with it. It still keeps a worktree with uncommitted changes, plans it cannot save, an unconfirmed pane or a job still using it, and says why. The branch is never deleted by it, so unpushed commits stay on the branch.
- A kept worktree whose folder is gone, while the folder that held it is still there, is cleaned again every 10 min whatever the reason: deleting the folder yourself is enough. A missing parent folder, such as an unmounted volume, keeps it as it is.

`fleet thread resolve` refuses a `starting` thread. On a thread busy in another step (a PR read, a wake, a sleep), it and `fleet thread handover` wait up to 30 s for that step, then act on the thread as the step left it; past 30 s `fleet thread resolve` answers `thread <id> is busy; try again`, while a handover is recorded and answers `{ deferred, waitsOn: "in-flight" }` (see [Hand a worker over](#hand-a-worker-over)). On a thread already resolved with nothing kept, it changes nothing and answers its resolution with `"already": true`. That holds for a slug too, when no live thread has it, so cleaning up twice is safe.

## Discussions

A discussion is a thread with no code, where you work through a design in its pane:

```
fleet thread start <project> --slug <slug> --task <text> --discussion
```

- It runs in `<project dir>/discussions/<id>`, with no repository and no branch, so it never follows a PR (even with `--pr`, see below). A pause still puts it to sleep.
- Its handoff says it changes no code. It reads with its tools (`gh`, Linear, logs, the web), writes to Linear or GitHub only when you ask, in the pane or in its task, and names tickets, PRs and log queries by full URL.
- A decision it needs, in a turn you started by typing in its pane, it asks there (`AskUserQuestion` in Claude Code). In a turn fleet started, it goes through `fleet question`, since you may not be watching the pane.
- When it is over, it writes a report at `<project dir>/reports/<id>-<slug>.md`, ending with a `## Remember` section of `- ` lines, one per fact the project's memory should keep.

### Review a PR in a discussion

```
fleet thread start <project> --slug <slug> --task <text> --discussion --pr <number|url>
```

To review a PR or answer a question about one, start a discussion on it instead of a thread: a thread on the PR holds its branch. It needs a top-level discussion of a project with a repo and `[binaries] gh`. The repo is picked as `--pr` does: a PR URL's `<owner>/<repo>` must match the `origin` of one of the project's repos, and a bare number needs a project with exactly one repo (`--pr <number> needs a PR URL in a project with several repos`). The daemon reads the PR with `gh pr view` for its state, fork flag, URL and head sha only, and refuses a closed PR or a fork as `--pr` does. It fetches nothing into the project repo and ignores any live thread on the PR's branch.

Once the discussion's folder exists, the daemon makes `<dir>/repo`: `git clone --shared` of the project repo (without a checkout), its `origin` set to the project repo's `origin` URL, push disabled (`git remote set-url --push origin no-push`), marked as its review checkout (`git config fleet.review <thread id>`), `git fetch origin pull/<n>/head`, then a detached checkout of the head sha `gh` returned (it fails if the PR moved in between). A failed clone or fetch removes `<dir>/repo` and fails the discussion with the git error. If something is mounted in that folder, it stays and the error says so. The task gets a line saying where the PR is checked out, that the discussion never commits in it and posts on GitHub only if its task says so. The discussion records no branch and no PR: no PR read, wake or sleep. Resolving it removes `<dir>/repo` (found by its `fleet.review` mark naming this discussion; a clone the agent made itself stays) and keeps the rest of the folder. A worker cannot start a discussion.

### Ending a discussion

Two ways:

- **It ends itself**: once the report is written, its session runs `fleet thread done` (refused without the report: `write the report to <path> first`). The next sweep that finds its pane idle or gone resolves it.
- **You end it**: `fleet thread resolve <id>`. With the session still open, a missing report is refused (`thread <id> has no report at <path>; write it, or pass --no-report`).

On resolution, each distinct `- ` line under `## Remember` becomes a pending `fleet.remember` proposal for the project's memory, 20 at most. Approve or reject each with `fleet approve <id>` or `fleet reject <id> --reason <reason>`. An approved line is in the later handoffs of the project's threads while it is among the newest that fit 8 KiB, and in `fleet context --memory` after that. A second resolve never proposes twice.

The folder and the report are kept.

## Token cost

`fleet thread cost <thread>` prints `{ thread, asOf, sessions, adversaries, byStage, byProfile, total, status }`. Each count is `{ input, cached, output, total }`: `input` holds every input token, cache reads and writes included, `cached` the cache reads, and `total` is `input + output`. The owner, the chief and a thread's own coordinator, specialist and session read it; any other caller is refused.

- A pane session's tokens come from the Claude, Codex or Pi transcripts of its folder. Fleet's session ids are not the harness's, so a call counts for the session whose window `[started_at, ended_at)` holds its time; where windows touch, the latest-started session takes it. Windows stop at `asOf`. Claude calls are counted once per message id, subagents included, print-mode runs left out; Codex counts the increase of each cumulative total; `codex exec` rollouts are left out.
- `adversaries` lists the plan adversary runs of a [relay](#the-relay), with the tokens their one-shot reported.
- Each session records its profile and stage when it starts: `plan` while a relay plans, judges, amends or asks, `implement` once it implements, `adversary` for a plan adversary, none without a relay. Sessions from before this field, or with no profile, group under `unknown` in `byStage` and `byProfile`.
- `status`, on each session and for the whole thread (the worst of them): `complete`, `partial` (a transcript over 256 MiB, unreadable, or left unread past the 1 GiB a request reads), or `missing` (no transcript line in the window, no harness home, or an adversary run with no tokens).

The daily retention prune keeps plan adversary sessions while their thread exists.

## On the board and in fleet context

The board groups threads by topic and stage, one row per topic with one plain fact ([The board](board.md)). `fleet topo [<topic>]` prints the same list without a model, and [`fleet control`](control.md) shows it in the terminal cockpit. A resolved thread that kept something sits under *Failed / stopped*.

`fleet context` lists the live threads and the resolved ones that kept something. [state.md](../skills/fleet/references/state.md) describes each field.

Thread and discussion sessions cannot run `fleet ask` or `fleet propose`. Their `fleet remember` proposes a line for the thread's project, as the thread's own lesson ([CLI](cli.md#fleet-remember---text-text----text-file-path---project----shared)).

## Steer work and follow source updates

Give an active thread a new direction from your terminal outside Fleet panes, the chief's exchange pane or your Slack DM to the chief:

```sh
fleet thread steer <thread> --request 'Use the existing parser instead'
fleet job stop <job-id>
```

Your direction becomes a durable owner request. Fleet types it at once when
the pane can take it and nothing older waits for the thread; otherwise the next
10 s sweep tries again. While the agent works, whatever waits for the thread is
typed as soon as it rests: on `hc` Fleet is [told when](hc.md#connections), on
herdr the sweep sees it. For 30 s after the typing, or until its agent answers,
Fleet hands the thread over to no other session, does not reset its context and
refuses to put it to sleep, whatever its pane shows. Only a pause of the fleet
still puts it to sleep at once. A working Claude thread can
receive it after Fleet checks that its input box is empty, the session is still
current and Fleet is not paused. Blocked and unknown panes refuse input. Other
harnesses keep idle delivery. A steer from the chief's Slack run comes from
`chief-of-staff` and waits for an idle pane. The specialist that started a thread and a coordinator, for its own
workers, steer it too: the request is signed with their label (`from` is `specialist:<name>` or `thread:<id>`, decision `<label> steer`, never `owner`),
typed only into a restful pane, a working Claude pane included, and refused while Fleet is paused
([ADR 0031](adr/0031-a-threads-controller-steers-it.md)). Any other session is refused (``thread steer refused: only the owner, chief-of-staff, the specialist that started the thread or its coordinator steers it``);
a worker is stopped earlier by the owner-action gate.
A thread runs `fleet ask` only for an agent its project's `canAsk` lists; any other is refused with ``thread <id> may not ask <agent>: project <p> does not list it in canAsk; use `fleet question` ``.

`job stop` stops a background job whose thread you control. Its one completion
wake includes the log path. Resolving the thread takes precedence over that wake.

Use `fleet thread follow` to receive Slack, GitHub or Linear context, and
`fleet thread handback` to stop following. Subscriptions survive rotation and
restarts. They grant no new effect rights. With `fleet context --thread <thread>`,
you can inspect source links, recipient asks and recent sessions.

[Source routing and progress observation](superagent.md) has key formats,
permissions and the independent watchdog. [Acting Ahead](superagent.md#acting-ahead)
prepares a private correction candidate in a native executor, separate from an
ordinary thread's branch and PR lifecycle.
