---
date: 2026-11-14
status: accepted
---

# 27. The daemon relays a READY plan to an implement profile, after a cross-family adversary and the owner's go

Status: accepted, 2026-11-14.

The owner wants plan and grilling on Fable 5.2 `medium` and the implementation on a cheaper model, to cut token cost. Until now a thread ran on one profile, and moving it to another was a manual `fleet thread handover`. So a thread started with `--profile P --implement-profile I` is a **relay**: the daemon hands it over to I once four conditions hold:

- the root `PLAN.md` says READY;
- a plan adversary that the daemon launches itself, of a model family no author of the plan ran on, approved that exact text;
- the text has not changed since;
- the owner answered `go`, unless the project's `relay` sets `go: auto` (see Amendments).

## Decisions

- **The daemon launches the adversary.** A plan's own claim that it passed review is not trusted. The adversary is a one-shot (read-only for Claude and Pi, with each kind's fixed read-only arguments whatever the profile's `args`; see Amendments for Codex), given the plan text in its prompt, and its verdict counts only for that text's sha256.
- **Independence follows every author.** The relay records the family of every profile the thread runs on while it plans, fallbacks and manual handovers included, and the adversary must conflict with none of them, before dispatch, at apply and at the handover.
- **Only the owner says go, unless the project opted out.** The go is a plan question escalated at creation, on its own `relay:` chain: no decider, coordinator or interlocutor answers it, the thread does not withdraw it, the thread is not `blocked`, and the watchdog does not hold it. The `breaker:` prefix was not reused, since the watchdog holds a thread on a `breaker:` question not answered `continue`.
- **The phase alone governs.** The relay's phase in its own table decides the prompt and the gate; the thread's profile is never read to infer it. A fallback to I, a primary's return, a manual handover or a watchdog recovery neither authorizes, reverts nor stops it.
- **One transaction.** The handover and the phase change are written together, after the last pane read, after checking the print and the independence again.
- **Caps.** 2 contests per owner decision, 6 adversary runs that gave a verdict, 2 hand-backs; past each the owner decides. A failed run is no verdict (see Amendments).

## Amendments

- **2026-12-09, `go: auto`.** A project whose `relay` sets `go: auto` waives the owner's go: an approved plan is handed over at once, and a plan contested twice is handed over with the adversary's last findings in the step. The adversary's approval is still required for the first case. The plan print is checked at the handover in both cases; independence is checked again at the handover only for an approved plan, and at apply for both. Without `go: auto` the decisions above hold.
- **2026-12-09, Codex adversary.** A Codex adversary runs with approvals and sandbox bypassed (`--dangerously-bypass-approvals-and-sandbox`), by the owner's choice: Codex's read-only sandbox never gated MCP tools or owner configuration, so it gave no real guarantee. Only the profile's model and effort are kept; its other arguments are dropped. Claude and Pi adversaries stay read-only.
- **2026-12-09, failed runs.** A run that fails (crash, timeout, spawn error, a reply with no verdict, a contest with no findings) is no verdict and spends none of the 6 runs; only an approve or a contest with findings does, charged when the relay applies it, even if the plan changed meanwhile. After 3 failures in a row, counted in the daemon and restarted with it, the relay asks the owner `retry`, `pass` or `stop` on the `relay:failed:` chain, with the last error in the question. An owner `change` and a hand-back to the planner reset the run count.

## Considered Options

- **The planner hands itself over.** Rejected: a model would decide a cost and review boundary, and could skip the adversary.
- **Trust the plan's `## Review Changes`.** Rejected: unverifiable, and written by the planner.
- **Reuse `--plan`.** Rejected: it gates file edits by prompt, not a handover, and its question is answered in the pane.

## Consequences

- One more table (`relays`) and one more sweep pass; a thread without a relay behaves as before.
- Each adversary run costs a one-shot of another provider; the run cap bounds it.
- The cost saving itself is not measured here; a later plan measures it on real relay threads.
