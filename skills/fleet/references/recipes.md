# Recipes

Run each step as one plain `fleet` command per shell call. Write a long text to a file with your file tools first. Read `fleet context` before you write anything.

## Tell the owner where things stand

1. `fleet context` (or `fleet context <project>`).
2. Report in this order: what needs the owner (see `state.md`, *What waits for a decision*), threads by state with their PR, agents whose `lastTick.outcome` is not `ok`, and `paused` when true.
   Or run `fleet topo [<topic>]` and relay its text as is. For a live view, point the owner to `fleet control`.
3. Name threads by `<project>/<slug>`, never by their `t…` id. Quote proposal and question ids exactly, so the owner can act on them.

## Start a thread on a task

Caller: the owner (when they asked for it), the interlocutor's exchange, a specialist, or a coordinator thread for a worker. The chief's one-shot may too, for the owner's own Slack message or Desktop chat turn.

1. `fleet context <project>`: check the project exists, its `repos`, and that no live thread already carries this task.
2. Write the task to a file: the goal, the acceptance criteria, links, what not to touch. The thread sees nothing else of this conversation.
3. `fleet thread start <project> --slug <slug> --task-file <path>`, adding:
   - `--repo <path>` when the project has two or more repos;
   - `--branch <type>/<ticket>-<slug>` to name the branch after a ticket (`feat/eng-1776-story-scope`);
   - `--pr <number|url>` instead to work on an open PR (its CI, feedback or conflicts) on its own branch, never a thread told to check that branch out;
   - `--discussion` instead for a design talk with no code; `--discussion --pr <number|url>` to review an open PR or answer a question about it: the PR's head is checked out detached in `<dir>/repo` with push disabled, and no thread holds its branch;
   - `--model <model>` and `--effort <level>` only when asked;
   - `--profile <name>` to run it on a `fleet.toml` profile (its kind, model and args), or `--harness <claude|codex|pi>` for a bare harness, never both;
   - `--plan` (owner or interlocutor only) when the owner wants to approve the plan first: the thread asks `fleet question --plan` before any edit;
   - `--queue <name>` to start it once a slot of that queue frees (`fleet queue max <name> <n>` sets its cap; `fleet queue hold <name> on|off` keeps a sleeping thread's slot until it resolves or fails).

   A project with a `queue` key queues every plain start (no `--queue` or `--pr`) in that queue automatically. A project with a `relay` key runs a plain start (none of `--harness`, `--profile`, `--model`, `--implement-profile`, `--pr`, `--discussion`, `--plan`) as a relay on its two profiles. A project with `followUpProfile` runs a PR follow-up wake on that profile only when the thread is eligible (the PR follow-up rules in `commands.md`); `--pr` starts take `--profile` instead.
4. The JSON says `outcome`: `started`, `blocked` (a harness dialog to answer in the pane), or `paused`. A topic gets one herdr workspace, `fleet:<project>/<slug>` of its top-level thread. A worker opens as a tab in its coordinator's workspace.

## Split a ticket into PRs (coordinator thread)

1. Plan the PRs: one behavior each, in merge order.
2. For each: write its task file, then `fleet thread start <project> --slug <slug> --task-file <path> --branch <type>/<ticket>-<slug>`.
3. Never poll and never watch the worker panes. Fleet types `fleet: worker update` for actionable worker changes; CI transitions alone do not send one. When you have nothing to do, end your turn. A coordinator thread with no branch sleeps on its workers and a wake brings it back. Read `self.workers` of `fleet context` (the workers carry `parent` = your id) and their notes at `<dir>.handoff.md`. Failed and resolved workers are absent from `self.workers`: use the worker update for their outcomes. The project's `threads` still lists failed workers and resolved ones with saved work.
4. Answer a worker's question yourself (see *Decisions*). Escalate it only when nothing you can read holds the answer. Keep your own handoff note current.

A worker may sit in another project: `fleet thread start <other-project> …` works the same, and `self.workers` of `fleet context` lists all of yours. At most 8 are open.

## Chain Claude and Pi on one ticket (coordinator thread)

For example a security thread: one worker per ticket, Claude plans, Pi implements, Claude reviews, in the worker's one worktree.

1. `fleet thread start <project> --slug <ticket> --task-file <task> --branch fix/<ticket>-<slug> --harness claude`, the task saying to plan first and write the plan in the handoff note.
2. Wait for its `fleet: worker update` saying it is idle, then read its handoff note.
3. Write the next step to a file: implement the plan in the handoff note, run the checks, push.
4. `fleet thread handover <ticket> --step-file <step> --harness pi` (add `--model`/`--effort` when needed). Fleet ends the Claude session and starts Pi in the same folder and branch, from the note and the git state.
5. Once Pi is idle again: `fleet thread handover <ticket> --step-file <review-step> --harness claude` to review and open the PR.

With profiles in `fleet.toml`, use `--profile <name>` instead of `--harness` in steps 1, 4 and 5: the profile carries the model, effort and args, and a later edit of the profile reaches the worker's next session.

## Plan on one profile, implement on another (relay)

Caller: the owner, or the interlocutor when the owner asked for it.

1. Check `fleet config show` has the plan and implement profiles and a `[relay] adversaries` profile of another model family than the plan profile's.
2. `fleet thread start <project> --slug <slug> --task-file <task> --profile <plan-profile> --implement-profile <implement-profile>`, or a plain start in a project whose `relay` key names both profiles. No `--plan` and no `--model`: the relay asks the owner's go itself (unless the project's `relay` has `go: auto`), and the model lives in the profile.
3. Do not hand it over yourself. Fleet runs the plan adversary on each READY plan, types contested findings into the pane, asks the owner `go`, `change` or `stop` on an approved plan (with `go: auto`, it hands it over without asking) and `pass`, `change` or `stop` after a second contest (with `go: auto`, it hands it over with the findings), then hands it over. Each relay thread in `fleet context` shows its `relay` phase and adversary: `judging` means a verdict is still to apply while the adversary runs; check the daemon log for its `judges plan` line. A run a daemon restart cuts returns the relay to planning and spends no run. After 3 failed adversary runs in a row, fleet asks you `retry`, `pass` or `stop` with the last error (chain `relay:failed:`); after 6 runs that gave a verdict with no go, `pass`, `change` or `stop` with the last findings (`change` resets the 6-run cap). Only the owner answers the questions fleet opens: relay them as is.
4. The implementer sets `PLAN.md` to CHALLENGED when a decision the plan does not settle blocks it; fleet hands the thread back to the plan profile.

A handover to a worker that is busy, not idle, holds a draft, runs background work or waits on a question is recorded, not refused: the sweep applies it once the worker is free, and drops it after 30 minutes. `--cancel` ends it.

## Follow up on a thread (interlocutor)

1. `fleet context`: read the thread's `state` and `pane`.
2. `fleet ask thread <project>/<slug> --request-file <path> --wait` for a working, blocked or sleeping thread. Fleet types it once the pane is idle with an empty input box, or wakes a sleeping thread with it.
3. Without an answer within 60 s, `fleet ask-result <ask-id>` later.
4. To come back to it later, `fleet followup add --text <what to check> --at 2h` (or `--on checks --thread <project>/<slug>` once its CI settles, `--on resolved` when it ends). It returns as a question to the chief; `fleet followup list` shows what is pending.

## Ask another agent (agent session)

1. Check `canAsk` in your session instructions; the owner or interlocutor can inspect the source with `fleet config show agents/<you>.md`.
2. `fleet ask <agent> --request-file <path> --wait`, then `fleet ask-result <ask-id>` when the wait ends first.
3. Answer the ask you were started for with `fleet answer <ask-id> --file <path>`: only the first answer counts.

## Ask the owner

1. Write a question the owner can answer without context: what you found, the choice, your recommendation. Decide alone what is reversible and inside your task.
2. `fleet question --text-file <path> --option a=<label> --option b=<label>`.
3. Stop and wait. A worker's question goes to its coordinator while that one is open. Any other, an orphan's included (its coordinator is resolved or failed), goes to the decider, which escalates it to the owner only if it cannot answer; the interlocutor's and a discussion's go straight to the owner. In a pane, the answer is typed into it. Elsewhere it shows in `self.questions` of `fleet context`. You never answer your own question.

## Change a project or add an agent

1. From the owner or interlocutor, `fleet config show projects/<slug>.md` (or `agents/<name>.md`). A coordinator cannot read owner-wide configuration and needs the reviewed replacement content supplied to it.
2. Write the whole new file with your file tools.
3. `fleet config put projects/<slug>.md --from <path>`. From the owner it writes the file. From the interlocutor or a coordinator thread it records a proposal approved at creation, then writes. Read the `restart` result: `reloaded`, `unchanged`, `restarting` or the reason the change could not take effect.
4. A new project from scratch: `fleet project add <slug> --goal <text> --harness <claude|codex|pi> --instructions-file <path> --repo <path>`.

## End work

- A thread with a PR resolves itself when the PR merges or closes.
- A thread with no PR claims it is done from its own session: `fleet thread done --evidence "<what proves it>"`. The chief checks it, then resolves it or answers with what is missing.
- A thread with no PR, or a stuck one: the owner, the interlocutor, the specialist that started it or its coordinator runs `fleet thread resolve <project>/<slug> [--reason done|superseded|abandoned|moot]`.
- A resolved thread whose cleanup hit a git or disk error gets up to 3 retries, every 10 minutes. Saved changes or commits go straight to the decider. `fleet thread resolve` on it again cleans what it kept once the cause is fixed; the owner or chief may pass `--discard` to drop a worktree kept for an unverified HEAD, missing handoff note or ignored local files (uncommitted changes are still kept).
- A discussion: write its report, then its own session runs `fleet thread done`; the owner may also resolve it.

## Decisions

Approving, rejecting, settling and answering are the owner's. The interlocutor and the coordinators make them for the owner. From the owner's terminal, print the exact command, or point at `fleet topo`, which ends with each pending item and its command, or at `fleet control`, where the owner decides with a `y` confirmation:

- `fleet approve <proposal-id>`, after reading its `args` in `fleet context`;
- `fleet reject <proposal-id> --reason <wrong|unneeded|style|other> [--note <text>]`;
- `fleet settle <proposal-id> <done|failed>` for an effect in `unknown`, once its real outcome is checked;
- `fleet answer-question <question-id> --key <key> --text <reason>`: the option, and the reason in one sentence, which the owner reads. `--text <answer>` alone when no option fits.

A coordinator thread answers the questions its workers ask, because they go to it by default: `fleet answer-worker <question-id> --key <key>` (or `--text <text>`), from its own session. Those questions carry `"coordinator": true` in `fleet context`. When none of fleet, its memory, Linear, GitHub and the code holds the answer, it escalates the question: `fleet escalate <question-id> --text <the question rephrased for the owner> (--recommend <key> | --recommend-text <text>)`. `--recommend` must be one of the question's option keys. It asks one of its workers with `fleet ask thread <slug> --request <text> --wait`. The asks it sent show in its own `self.asks`. A worker's question goes to the decider instead once its coordinator is resolved or failed.

The interlocutor runs these commands itself, from the exchange or in a decider run (`--shows` is optional). It escalates only a question none of the sources answers, once. It leaves a proposal, an unknown effect or a worktree it cannot settle for the owner.
