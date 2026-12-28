---
date: 2026-12-09
status: accepted
---

# Specialists own a domain and dispatch its threads; the chief stays the only mouth unless the owner names an agent

Status: accepted, 2026-12-09 (proposed 2026-11-03). Amended by [ADR 0028](0028-specialists-are-consultants.md) (2026-11-14): specialists no longer own a domain against the chief, they are consultants. Built: specialist definitions with repos and routing, mentions, owner events on a specialist's repos, the opt-in exchange pane, owner-only definition changes, and merging through `generalist`. Not built: the domain proof gates (bench PASS cycles).

The owner dispatches about 40 requests a week by hand: PR feedback, red CI, verify-fixes. Each ticket gets a fresh coordinator that knows nothing of its domain. The specialization that does exist (plan on Claude, security steps on Pi, the rest on Claude, an adversary from a third family) is hard-coded in `daemon/linear.rs` strings. Grok Bot's engineering setup shows the other shape: one bot per code domain, launching and following cloud agents, with an ops bot that fixes the playbooks after each mistake.

Fleet adds a **specialist**: a named, permanent owner of a code domain, defined in its own file. A specialist starts and follows threads and never writes code. It acts as the owner, with a coordinator's rights (ADR 0019), on every project. It runs one-shot, woken by events on its domain, with several events folded into one wake. Its continuity is its own memory document, the shared memory and fleet state.

The first specialists are named by domain or function:

- `backend` and `frontend` (the web app, its micro-frontends and the design system);
- `ops`, which writes no code;
- `generalist`, for unowned work, fleet and etabli included.

## How work reaches a specialist

- **Routing.** First by repo or project: the triage's repo, or a PR's repo. Then by the specialist's one-line routing description, which the chief reads. Otherwise the work goes to `generalist`.
- **The chief delegates first (superseded by ADR 0028: the chief starts threads on any repo).** It no longer starts a code thread in a domain a specialist owns. It passes the raw source text (ticket, comment, message), not its paraphrase. The chief remains the owner's only mouth, except when the owner names an agent (Mentions, below): specialists never message the owner, and their decisions show through `decided_via`.
- **Mentions (amended 2026-11-05).** The owner may name an agent first in a message, `@backend …`, so the chief no longer stands between them. In the Slack DM, the named agent runs once with the thread and answers in it ([Slack](../slack.md#talk-to-fleet)). In the chief's pane, the chief relays the message and the answer as is. Specialists may also ask each other along `canAsk`, where two specialists may list each other (ADR 0007, amended). A specialist still never messages the owner unasked.
- **Intake.** For a routed repo, the specialist replaces the per-ticket coordinator. It starts the worker and chains the steps itself, and the `linear.rs` chain becomes its playbook.
- **Owner events.** Feedback, red CI and a failed thread on a specialist's repos wake that specialist. `start` automations are withdrawn for those repos. The Slack buttons stay.
- **No routines** for domain specialists at first: fleet's events already cover CI, reviews and feedback.

## Proof before ready

A specialist does not mark a PR ready without its domain's proof:

- **Frontend PRs that touch a browser surface:** a PASS bench cycle on the frontend bench, with every acceptance criterion covered in `ac_map`. The recipe is written from the raw ticket, before the code, by a separate worker of another model family. It is pinned in the bench repo, which becomes a fleet project, and auto-merged there once the checker accepts the baseline run. The coding worker may not touch it.
- **Gateway and MCP PRs:** a PASS run on the gateway bench.
- **Other backend PRs:** a repro test that fails before the fix and passes after, plus green CI.
- **Integrations:** council and CI, until its bench has a runner.
- **Serialization:** a bench takes one run at a time, so the owner can use `fleet run --thread <thread> --resource <bench> -- <command>` outside Fleet panes to queue those jobs in the daemon.

## Ops

- Every morning, `ops` holds a 1:1: it reads each specialist's previous day and sends nothing when there is nothing to say.
- It is the only writer of the shared memory. Specialists propose facts to it, and its memory lines go through the decider.
- A change to a specialist's definition (role, routing description, playbook, proof) is a proposal the owner approves, because it changes routing.
  Reaffirmed 2026-11-13: it stays the owner's alone, even with the chief's exchange pane holding the other owner verbs, because a definition carries permissions (`allow`), merge authority included.
- Its report reaches the owner through the chief, and only when a decision is owed.

## Merging

Fleet now merges in one place: PRs on fleet, etabli and the bench repos, through `generalist`, when all of these hold:

- the council is clean;
- CI is green, and at least one GitHub Actions job ran (amended 2026-12-28: skipped checks alone prove nothing);
- the diff is under 400 lines;
- no ADR, hook or guard file is touched, nor (amended 2026-12-28) a file that defines CI, scripts the repository or steers an agent: `.github`, `scripts`, `workflow`, `skills`, `AGENTS.md`, `CLAUDE.md`, `.claude`, `.pi`, `.mcp.json`;
- there is no `hold` label.

Product repos are still never merged by fleet.

## Considered Options

- **Playbooks applied to threads at handover, with no new entity.** This was recommended first. It was rejected because it gives no permanent owner with a domain memory, which is what Grok Bot's guide credits for focus.
- **A permanent top-level discussion per domain.** This reuses the coordinator machinery. It was rejected because a pane coordinator re-reads its context on every nudge (ADR 0003), and its rights are tied to an open pane.
  - **Amended 2026-11-05.** The owner wants to see each specialist and talk to it, as with the chief. Each specialist now also keeps an exchange pane, in its own herdr workspace. Its rights do not depend on the pane: any open session of the specialist has them. The cost is one handoff per start or rotation, and a rotation happens only after the pane has been used. Its ticks are typed into that pane when it is at rest, so you see the specialist work; a tick that finds it busy, and every ask, run one-shot, so the ask graph keeps its cycle check (ADR 0007).
  - **Amended 2026-11-23.** The owner wants the chief to be the only agent with a pane. A specialist's exchange is now opt-in, `specialist.exchange: true`, off by default; without it, its ticks and asks run one-shot and its rights are unchanged, since they never depended on the pane.
- **Persona names (Grok Bot's Baltata, Jenny).** These are deferred: names by domain and function read better in logs and on the board.
- **Shadow mode first.** The owner chose to start every specialist live. Caps (lifted by plan D2), a per-specialist pause and attribution replace the shadow week.

## Consequences

- **Amends ADR 0019.** `thread start`, `answer-worker` and `ask thread` currently require an open pane session. A specialist's one-shot session must be accepted as their caller. This widens the prompt-injection risk ADR 0019 already accepted to every specialist wake.
- **Guardrails per specialist:**
  - ~~most threads started per day~~ (lifted by plan D2);
  - most restarts per PR;
  - the breaker;
  - `fleet pause <specialist>`;
  - `decided_via` on every decision.
- **The 8-open-workers cap.** It applied per specialist, instead of per coordinator. Plan D2 lifted it for specialists; a coordinator thread keeps its 8 open workers.
- **Amends the "fleet never merges" rule** of ADR 0019 and [Linear intake](../linear.md) for the repos listed above.
- **Accepted risk: the shared memory.** It is the "company brain" that both the Hermes office ADR (obvault) and Lauren Tan warned against. One writer limits drift, and whether specialists use it gets measured.
- **What success means.** Fewer owner touches per merged PR, with tokens per merged PR flat or down. Each specialist wake costs a cold read of its role, memory and thread state.
- Harness choice for specialists, the chief and the decider is [ADR 0025](0025-named-profiles-make-every-session-harness-neutral.md).
