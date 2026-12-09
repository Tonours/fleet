# 42. Fleet keeps what the harnesses do not give

Date: 2026-12-09

Status: accepted

## Context

Claude Projects (public beta) now has a coordinating conversation that starts
threads, each with a session, a branch and a PR, groups them by state and keeps
a project memory. Claude Code reacts to PR review comments and CI failures
through auto-fix. Codex runs cloud tasks and resumes cloud threads. Each
harness also lists and steers its own parallel sessions. Part of Fleet's
coordinator and thread model is now native to one harness at a time, and
nothing in the repository said why Fleet stays.

What the native features do not cover, as of 2026-12-09:

- They serve one harness each. Projects threads are Claude sessions, run in the
  cloud or on the machine through Remote Control.
- They have no proposal gate: a native session pushes or comments on its own
  authority.
- They have no decider, no Slack surface and no kill switch over every session.
- GitHub sends no webhook when a base branch advances and a PR starts to
  conflict, so auto-fix cannot react to it. Fleet polls the PR (`CONFLICTING`)
  and raises a `conflict` event ([Automations](../automations.md#conflicts)).

## Decision

Fleet keeps five properties, and the choice to stay on Fleet rests on them:

1. **Several harnesses.** Claude, Codex and Pi run behind named profiles and
   pane runtime adapters ([ADR 0025](0025-named-profiles-make-every-session-harness-neutral.md),
   [ADR 0034](0034-pane-runtimes-are-adapters.md)).
2. **Gated effects.** A session writes a proposal, the owner or a delegate
   approves its exact arguments, and the daemon runs the effect
   ([ADR 0004](0004-effects-gated-by-proposals-credentials-in-daemon.md)).
3. **At most once.** An effect is never retried blind and ends `unknown` when
   it cannot be reconciled ([ADR 0005](0005-effects-run-at-most-once.md)).
4. **Local.** The daemon, its state and the sessions run on the owner's Mac
   ([ADR 0001](0001-daemon-owns-state-sessions-are-disposable.md)).
5. **A kill switch.** `fleet pause` stops every tick, ask, effect and wake
   ([CLI](../cli.md#fleet-pause-and-fleet-resume)).

Fleet does not build a coordination feature that Claude Projects already
provides to Claude sessions: a project view, project memory, resolved-thread
bookkeeping or a Claude-only thread list. A change that adds one needs an ADR
that says what the harness lacks.

Fleet keeps its own wake on PR events (checks, review, conflict). It is the only
one for Codex and Pi threads, and the only one that sees a conflict.

**One repairer per PR.** A PR that a Fleet thread or an automation rule follows
must not also have native auto-fix, a native PR babysitter or a Projects thread
acting on it. Two repairers push competing fixes to one branch. Fleet never
turns a native auto-fix on, and the owner turns it off on PRs Fleet follows.
Fleet cannot see the native toggle, so this is a rule of use, not a check.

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
