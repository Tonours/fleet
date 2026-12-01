# A model is woken only by the owner, a tick or a thread's own work

Status, bookkeeping and housekeeping never go through a model: the board and `fleet context` are built from fleet state, and wake rules are built into the daemon. Ticks, thread events and ask results never prompt the interlocutor. In the herdr-projects trial, 89 % of one coordinator's requests came from event nudges and 39 % from progress self-reports, each rereading ~300k tokens.

## Consequences

Model-written automation (routines, wake rules) is out. New wake rules are code, switched on or off per project.

See [ADR 0021](0021-opt-in-source-routing-and-independent-progress-observation.md) for opt-in source routing, owner steering of thread panes and independent progress observation.
