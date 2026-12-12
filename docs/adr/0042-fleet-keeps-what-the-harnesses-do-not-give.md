---
date: 2026-12-09
status: accepted
---

# 42. Fleet keeps what the harnesses do not give

Date: 2026-12-09

Status: accepted

## Context

Claude Projects (public beta) now has a coordinating conversation that starts
threads, each with a session and, for repository work, a branch and, when the
task calls for one, a PR, groups them by state and keeps a project memory.
Claude Code reacts to PR review comments and CI failures through auto-fix. Codex runs cloud tasks and resumes cloud threads. Each
harness also lists and steers its own parallel sessions. Part of Fleet's
coordinator and thread model is now native to one harness at a time, and
nothing in the repository said why Fleet stays.

What the native features do not cover, as of 2026-12-09:

- They serve one harness each. Projects threads are Claude sessions, run in the
  cloud or on the machine through Remote Control.
- They have no persisted proposal gate. A native session pushes or comments on
  its own authority, behind the harness's command approvals (a local Projects
  thread in manual mode asks before `git push`).
- They have no decider and no kill switch over every session. Some have a Slack
  integration of their own (Codex cloud tasks); none gives one set of Slack
  controls across harnesses.
- GitHub sends no webhook when a base branch advances and a PR starts to
  conflict, so personal auto-fix cannot react to it. Fleet polls the PR
  (`CONFLICTING`) and raises a `conflict` event for a PR that turns
  conflicting after Fleet first sees it; a PR already conflicting at first
  sight is a baseline and starts with `Fix conflicts` in Slack
  ([Automations](../automations.md#conflicts)). Claude PR Steward also watches
  for conflicts and can merge the base into the branch.

## Decision

Fleet keeps five properties, and the choice to stay on Fleet rests on them:

1. **Several harnesses.** Claude, Codex and Pi run behind named profiles and
   pane runtime adapters ([ADR 0025](0025-named-profiles-make-every-session-harness-neutral.md),
   [ADR 0034](0034-pane-runtimes-are-adapters.md)).
2. **Gated effects.** A session writes a proposal and the daemon runs the
   effect after the approval its configuration asks for: the owner or a
   delegate approves the exact arguments of an effect set to `propose`, and an
   effect set to `act`, or proposed by an owner-authorized proposer, is
   recorded already approved. A thread still pushes its own branch and replies
   to reviews directly. The built-in effect registry is empty today
   (`tools/registry.rs:110`): the gate and executor are infrastructure that
   registered effects and the reserved configuration and memory proposals use
   ([ADR 0004](0004-effects-gated-by-proposals-credentials-in-daemon.md)).
3. **At most once.** An effect is never retried blind and ends `unknown` when
   it cannot be reconciled ([ADR 0005](0005-effects-run-at-most-once.md)).
4. **Local.** The daemon, its state and the sessions run on the owner's Mac
   ([ADR 0001](0001-daemon-owns-state-sessions-are-disposable.md)).
5. **A kill switch.** `fleet pause` stops anything new from being dispatched:
   ticks, asks, effects and wakes. An effect already applying can finish, and
   the owner's explicit approval of a reserved local change still applies it
   ([CLI](../cli.md#fleet-pause-and-fleet-resume)).

Fleet does not build a coordination feature that Claude Projects already
provides to Claude sessions: a project view, project memory, resolved-thread
bookkeeping or a Claude-only thread list. A change that adds one needs an ADR
that says what the harness lacks.

Fleet keeps its own wake on PR checks and review feedback, and its own
`conflict` dispatch, which starts a thread and waits while another thread holds
the PR's branch. These are the only PR-event wakes for Codex and Pi threads.
Against Claude, only personal auto-fix is blind to conflicts; PR Steward sees
them.

**One repairer per PR.** A PR that a Fleet thread or an automation rule follows
must not also have native auto-fix, Claude PR Steward or a Projects thread
acting on it. Two repairers push competing fixes to one branch. Fleet never
turns a native one on. The owner turns auto-fix off on PRs Fleet follows. Where
PR Steward starts automatically on a new PR, the owner opts out before Fleet
opens the PR, because Fleet follows failed checks from that moment. For a PR
Steward already took, its per-PR stop control applies, including for
conflicts, which Steward also repairs. Fleet cannot see these native toggles, so this is a
rule of use, not a check.

## Consequences

- The README and the docs may name Projects and auto-fix as neighbours. They
  must not promise what only a harness-native feature gives.
- Follow Claude Projects, the Claude Code auto-fix and the Codex cloud changelog
  monthly. When Projects covers local threads over several harnesses with an
  effect gate, this ADR is the one to revisit.
- A daily contract check of the harness CLIs would catch a drifting flag or
  format earlier than production does. It needs a CI workflow, which is a
  separate change.
- The wake breaker of [ADR 0006](0006-no-token-budget-breaker-instead.md) is
  unchanged by this decision.
