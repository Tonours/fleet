---
date: 2026-12-09
status: accepted
---

# Named profiles make every session harness-neutral, and a fallback never breaks model-family independence

Status: accepted, 2026-12-09 (proposed 2026-11-03). Built: named `[profiles]` in `fleet.toml`, `--profile` on thread start and handover, the load-time check that a profile has the skills a task needs, usage-limit detection from transcripts and per-profile fallback lists that keep the model family independent. Not built: one profile per specialist role (recipe, review).

Fleet runs Pi threads, but in practice it is built around Claude Code:

- task text hard-codes Claude slash commands (`/plan-implement`, `/pr-council-review` in `daemon/linear.rs`);
- `--harness pi` drops the project profile's model and args;
- the polling guard (`fleet hook`) and the command allowlists (`--allowedTools`) exist for Claude only;
- 15 Claude skills fleet relies on have no Pi copy (`pr-council-review`, `employer-backend-suite`, `security-audit` among them);
- every configuration on the owner's Mac is `kind: claude`.

The owner wants to spread models and tokens across providers and swap them easily. So every session (specialists, threads, the chief and the decider) gets its harness from a **named profile** in `fleet.toml`: kind, model, effort and args. A specialist names one profile per role: its own session, plan, implement, recipe and review. A swap is one line, and `--profile` replaces `--harness` without losing args.

## Skills

- Playbooks name skills neutrally, and fleet turns a skill into the harness's own invocation.
- Fleet refuses, at load, a profile that lacks a skill a step requires.
- One source (etabli) is synced to `~/.claude/skills` and `~/.pi/agent/skills`. The missing skills fleet uses are ported first.

## Parity before owner rights

A session with owner rights (a specialist, the chief, the decider) may run on Pi only after a `fleet-guard` Pi extension has been checked against a real Pi run. The extension reproduces `fleet hook` and the profile's allowlist. For the chief, this includes the Slack and Linear tools it reaches over MCP. Pi workers keep running as they do today.

## Fallback

Each role has a primary and a fallback profile. When a provider hits its usage limit (5-hour window, weekly limit or credits), read from the transcript, the step is handed over to the first fallback that keeps the model families recorded in PLAN.md independent: the authors, the recipe writer and the reviewer. If none does, the step sleeps until the reset. The role returns to its primary after the reset. The board shows tokens per provider and per specialist.

## Considered Options

- **One harness per specialist.** Simpler, but it cannot spread a single task's tokens across providers.
- **The specialist picks a profile per thread.** Flexible, but it moves a cost and safety choice into a model.
- **Silent fallback to Claude when a Pi skill is missing.** Rejected: it hides a parity gap and puts the load back on one provider.
- **Fallback over family.** Rejected: it would quietly void the independence that the security path and the bench recipes rely on.
- **Keep the chief and the decider on Claude.** The owner chose to make them swappable in the same work, under the same parity rule.

## Consequences

- The `--harness` flag and `threadHarness` become aliases of a profile, so existing project files keep working.
- Usage-limit detection must cover each provider Pi uses. Today only Claude's message is covered.
- The Pi MCP adapter (`~/.pi/agent/mcp.json`) has not yet been checked to give the chief its current Slack and Linear tools. Moving the chief to Pi waits on that check.
