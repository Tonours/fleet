---
date: 2026-12-01
date_source: first git publication
status: accepted
---

# Opt-in source routing and independent progress observation

Amends ADR 0003 (opt-in source events only) and ADR 0020 (owner steering of thread panes).

Existing housekeeping remains model-free. ADR 0003's default is unchanged.
Explicit source policies may opt GitHub/Linear into observation or delivery.
Slack implicit links are opt-in; old Ready-post replies still go to the chief by
default. Worker Slack subscriptions must bind a daemon-owned root of their own
thread; owner/chief-controlled routing has explicit caller checks. Source text is
scoped to its recipients and controllers across recall and asks.

Subscriptions bypass the model; only unmatched admitted auto events are batched
for a tool-less evaluator. It returns validated routing data, without the chief's
identity or authority to execute commands. Existing source-owned wakes retain
precedence. Admission and subscriptions never constitute an effect mandate.

An independent watchdog reads Fleet state without migrating or writing it and
keeps its own durable observations. Model judgments are advisory. A narrow owner
socket method revalidates the current snapshot, pause, thread lifecycle and
breakers before escalation or explicitly enabled recovery. Existing breaker stop
answers remain binding. The process shares the operator's OS trust boundary;
this decision does not claim account or credential isolation.

Owner requests may steer working Claude thread panes after guarded input checks;
they do not type into the exchange pane (ADR 0020). Explicit job cancellation
keeps the existing once-per-job completion key, with thread resolution winning
any cancellation race.

The shipped boundary and opt-in commands are documented in [superagent.md](../superagent.md).
Native speculative execution and explicit owner publication are defined in
[ADR 0022](0022-native-shadow-candidates-require-explicit-owner-publication.md).
Inbound webhooks and remote executors remain separate work. No performance claim is inferred from the DeepSeek article's measurements.
