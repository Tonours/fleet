---
date: 2026-12-01
date_source: first git publication
status: superseded by ADR-0019
superseded_by: ADR-0019
---

# The owner decides in the exchange through Claude Code's permission prompt

> Superseded by [ADR 0019](0019-the-chief-and-coordinators-decide-for-the-owner.md). The chief now decides without a permission prompt, and `--shows` is optional. The lock below is historical.

The owner wanted to approve proposals and answer questions while talking to the interlocutor, often from the phone through Remote Control, instead of opening the board. The exchange could already run `fleet approve`, and only its handoff kept it from doing so on a prompt-injected instruction. A decision from the exchange now needs a click in Claude Code's own permission prompt, and the command in that prompt names what is decided. The interlocutor shows the decision with AskUserQuestion, then runs `fleet approve <id> --shows "<line>"` or `fleet answer-question <id> … --shows "<line>"`, the line copied from `fleet context`; the daemon applies it only when the line matches the item exactly. The daemon starts a Claude exchange with `--settings` holding ask rules for `fleet approve`, `fleet answer-question` and `fleet settle`, which Claude Code evaluates before any allow rule, and a PreToolUse hook, `fleet hook`, that denies a decision written in any other form; the settings force hooks on and block Bash when the hook fails, since the owner's own allow rules would otherwise run a quoted decision without a prompt. It refuses decisions from an exchange whose recorded harness args would let a command through without that prompt.

## Considered Options

- AskUserQuestion alone: the model reads the answer and runs the command, so an injected model can skip the question.
- MCP elicitation: the form comes from the server, not the model, but Remote Control does not relay it to the phone (checked live).
- A hook that answers `ask`: its reason shows only in the terminal, and a matching ask rule already prompts.
- `Bash(fleet:*)` with an ask rule: a quoted or chained `fleet 'approve'` slips past the rule (checked live).

## Consequences

- Only memory proposals and questions whose line fits in 300 plain characters can be decided from the exchange; any other proposal, and every settle, stays on the board.
- An existing `agents/chief-of-staff.md` with `Bash(fleet:*)` must be changed, and its exchange pane closed, before the exchange can decide.
- A Codex or Pi exchange cannot decide, and a Claude Code mod handling `tool.check` or a `PermissionRequest` hook in the owner's settings can approve over an ask rule: the daemon cannot see it.
- Superseded by ADR 0019: the interlocutor decides without a permission prompt, `--shows` is optional and checked when given, and the exchange no longer restarts to lock decisions.
