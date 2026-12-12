---
date: 2026-11-18
status: accepted
---

# 33. A handover waits for a free thread

Status: accepted, 2026-11-18.

A handover to a thread that was mid-step (pane not idle, a draft in its input box, background work, an open question, an answer not yet typed, another call holding it) was refused, and the caller had to poll and run it again. A coordinator or the interlocutor rarely knows when the worker is free, and a refused handover leaves no trace of what was asked.

## Decisions

- **Record instead of refuse.** For six reasons, `pane-busy`, `input`, `background`, `question`, `answer` and `in-flight`, `thread-handover` writes a `deferred_handovers` row (step, harness, profile, model, effort, author, `waitsOn`) and answers `{ deferred, waitsOn }`; the CLI says the handover is waiting and exits 0. Every other refusal (caller, thread state, paused fleet, size, unreadable screen) stays a refusal, and a thread has at most one waiting row.
- **The sweep applies it.** At the first pass where the thread is free and the fleet is not paused, the sweep applies the row from the thread's state then. The row turns `applied` and the handover is written in one transaction, so a crash leaves either both or neither.
- **30 minutes.** A row expires 30 minutes after the request, keeping the reason it last waited on. The clock runs while the fleet is paused, and the commit itself refuses a row past its bound, so an application that awaits the pane cannot land after it.
- **The author is checked again.** The caller rule ran when the handover was requested; at application it runs from the identity recorded with the row, not from a session that may have ended. A specialist must still have started the thread, a coordinator must still exist, be live and coordinate it. Otherwise the row is cancelled with the reason.
- **Internal callers never defer.** The relaunch of a failed thread, the watchdog and a source event step act now or refuse as before; so do the relay and the fallback handback. Each cancels the row waiting for the thread when it lands.
- **Cancellation.** `fleet thread handover <thread> --cancel` by anyone who may hand that thread over, even while the fleet is paused; resolving the thread; any other handover applied to it; a gone author, thread or project. The reason is kept in `error`.
- **Visible.** `fleet context` lists waiting rows and those ended in the last 24 hours to a reader of the thread.

## Considered Options

- **Keep refusing.** Rejected: the caller polls, and nothing says what was asked or when it lapsed.
- **Queue without a bound.** Rejected: a handover meant for the thread of 10 minutes ago would land on whatever it became; 30 minutes bounds that.
- **Apply on the author's session ending.** Rejected: a one-shot session ends before the thread is free; the identity, not the session, authorises.
- **Let internal callers wait too.** Rejected: a relaunch, a watchdog rescue or an event step are about the thread now; a later application would act on stale intent.

## Consequences

- A busy thread no longer fails a handover; a caller that needs the result reads `fleet context` or the thread.
- This amends [ADR 0017](0017-coordinator-threads-share-the-interlocutors-rights.md): a handover of a busy thread is recorded and waits, no longer refused.
- Cancel and expiry leave the thread untouched.
- A second handover of a thread with a waiting row is refused until it ends.
