---
date: 2026-12-01
date_source: first git publication
status: accepted
---

# A model is woken only by the owner, a tick or a thread's own work

Status, bookkeeping and housekeeping never go through a model: the board and `fleet context` are built from fleet state, and wake rules are built into the daemon. Ticks, thread events and ask results never prompt the interlocutor. In the herdr-projects trial, 89 % of one coordinator's requests came from event nudges and 39 % from progress self-reports, each rereading ~300k tokens.

## Consequences

Model-written automation (routines, wake rules) is out. New wake rules are code, switched on or off per project.

See [ADR 0021](0021-opt-in-source-routing-and-independent-progress-observation.md) for opt-in source routing, owner steering of thread panes and independent progress observation.

Amended by [ADR 0039](0039-the-daemon-hands-the-chief-what-it-cannot-settle.md): an idle thread the ladder could not restart becomes a question from that thread to the decider, at most once a day per thread.

Amended by [ADR 0019](0019-the-chief-and-coordinators-decide-for-the-owner.md): a one-shot decider run takes the eligible decisions that wait for the owner (a specialist's definition change is normally marked for the owner directly and skips it). The brief also has a model synthesis (`crates/fleet/src/daemon/brief.rs`); the board and `fleet context` are still built without a model.
