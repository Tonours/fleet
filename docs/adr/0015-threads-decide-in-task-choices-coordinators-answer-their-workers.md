---
date: 2026-12-01
date_source: first git publication
status: accepted
---

# Threads decide in-task choices, and coordinators answer their workers

The owner wanted fewer validations: threads asked about names, approaches and tests, worker questions all went to the owner even when the coordinator knew the answer, and a long or quoted question could only be decided on the board. A thread's handoff now tells it to decide what is reversible and inside its task, and to write each choice and its reason in its handoff note and PR; it asks the owner only what is irreversible, outside its task, or leaves the machine beyond its branch and PR. A worker hands a question about its part to its coordinator with `fleet question --coordinator`, and the coordinator answers it with `fleet answer-worker`, a separate session method that answers only a question handed to it by one of its own workers. A question's `shows` line is the whole question flattened to one plain line, cut at 300 characters, so most questions can be decided from the exchange. An exchange whose args do not lock decisions while its agent file would restarts itself once idle, instead of waiting for the owner to close its pane.

## Considered Options

- Let the coordinator run `fleet answer-question` on its workers' questions: the socket would have to tell a coordinator's call from the owner's, and every owner question of the worker would be open to it.
- Show only the question's first line: the rest of the text may change what the option means, and the owner would allow a decision without seeing it.
- Auto-approve proposals: they are effects, and ADR 0004 keeps every effect behind the owner's approval.
- Restart the exchange as soon as a decision is refused: it would cut a turn in progress and lose the conversation.

## Consequences

- The owner can still answer every question, handed or not, on the board or with `fleet answer-question`.
- A flattened line shows `'` for `"` and `` ` ``, and `·` for `$` and `\`, and a cut line ends with `…`: the id and the option stay bound, but the owner reads the full text in `fleet context` before deciding a cut or marked one.
- A new question from a later session of a thread withdraws the open questions earlier sessions left, except those it asked again.
- Claude threads run with `--disallowedTools "Bash(herdr agent start:*)"` and a `--name` that Remote Control lists; Codex and Pi threads get neither.
- A restart types the end of the previous exchange after the handoff, like a rotation. A Codex or Pi exchange never restarts for the lock.
- Amended by ADR 0019: a coordinator answers as the owner would and escalates only what nobody holds; a worker's `fleet question` goes to its coordinator by default.
- Amended by ADR 0023: Claude threads also deny `Bash(hc run:*)`, the herdr-core way to start an agent, `Bash(hc label:*)`, which rewrites who a terminal is, and `Bash(hc connect:*)`, which reaches every hc method past these prefixes, on herdr and on hc. Prefix rules are a guard, not a sandbox: a thread runs as the owner.
