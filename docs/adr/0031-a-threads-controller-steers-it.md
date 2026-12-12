---
date: 2026-11-18
status: accepted
---

# 31. A thread's controller steers it

Status: accepted, 2026-11-18. Amends ADR 0030 and the owner-only `thread steer` of ADR 0011.

`fleet thread steer` was the owner's, plus the chief of staff. A specialist that started a thread, or a coordinator running its workers, had only `fleet ask thread`, which asks a question and waits for an answer. Redirecting a thread in flight meant going through the owner.

## Decisions

- **The controller steers, and signs.** The specialist that started a thread and a coordinator, for its own workers, may `fleet thread steer` it. The ask is recorded `from` the author (`specialist:<name>`, or `thread:<id>` for a coordinator, so no agent name can sign as `owner`) and the source event's decision is `<from> steer`, never `owner`. The source stays `owner`: it names the channel, not the author, and nothing that reads a source event routes on it for a steer, which is born done.
- **Delivered at rest only.** The steer is typed only into a restful pane with an empty input box, never a working Claude pane: that exception stays the owner's. It is refused while Fleet is paused, like the chief's relayed steer. The typed text names the author.
- **One rule decides who controls.** `actor_controls` takes the acting identity and the target thread; `controls_thread` and `thread steer` share it, and a later `thread resolve` can use it.
- **Everyone else is refused.** A specialist on a thread it did not start, a thread on its repos included, a coordinator on another thread or on itself, and the chief's untrusted one-shot get ``thread steer refused: only the owner, chief-of-staff, the specialist that started the thread or its coordinator steers it``. A worker never reaches the handler: the owner-action gate refuses it first, unchanged.

## Considered Options

- **Type it into a working Claude pane, like the owner.** Rejected: the owner reads the pane and chooses the moment; a controller's steer would cut a turn short.
- **A new source for each author.** Rejected: nothing reads the source of a done event, and the author is already in `from` and the decision.
- **Let a specialist steer the threads on its repos.** Rejected: it did not start them, and ADR 0030 keeps it an asker there.

## Consequences

- A controller's direction waits for the pane to rest, so it can land after the turn it meant to redirect.
- The `thread-steer` access stays owner-gated at the socket: a specialist or coordinator session already passes that gate, and a worker keeps its refusal.
- The ask row of a controller steer is read like any other thread ask: by who reads the thread, or the author.
- A specialist's steer is stored from `specialist:<name>`, so listings keyed on the bare agent name (`fleet asks --agent`, a project's asks in `fleet context`, the open-ask check before an agent is removed) do not count it.
