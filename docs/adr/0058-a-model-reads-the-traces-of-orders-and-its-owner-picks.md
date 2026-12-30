---
status: accepted
date: 2026-12-29
tags: [factory, authority, desktop]
affected_components: [crates/fleet/src/daemon/orders/study.rs, crates/fleet/src/storage/db/studies.rs, app/desktop/src/FactoryStudy.tsx]
---

# A model reads the traces of orders and its owner picks

Fleet counts the troubles it has a rule for ([ADR 0057](0057-a-line-learns-only-by-its-owner.md)). It does not see an agent that looks for the same command in five orders, a brief that misleads each reader, or a test that everyone runs twice. That is in the traces of the agents, which nobody reads. The owner wants the factory to improve from them, and to keep the decision.

**A model reads, once for ten orders.** When ten closed orders were read by no study, Fleet runs Etabli's `scripts/factory-study` on them. The owner can ask for one before. The script condenses the traces on this machine, takes known secrets, e-mail addresses and the login of this machine out, and asks the model that Etabli names for it. The names of other people can stay. A study that fails is not asked for again before another order closes.

**It names three improvements at most, each with its proof.** An improvement has a cause, a request ready to give to an agent, a way to see that it helped, and quotes. The script drops the ones whose quotes are not in the traces.

**A study says what it read before what it proposes.** It counts its orders by project, by tool, and by how much of their traces was read: all of it condensed, a part, or the record of the order alone. An improvement names its study and the orders it quotes, so advice that comes from one project or one tool shows as such. The counts say what the model was given, not how well it read. What a study did not keep is unknown, never zero.

**Nothing starts without the owner.** A proposal waits in the window. The owner starts it or sets it aside, once. Fleet then carries it as any other work: an order where the project takes them, else a thread that opens a PR. The owner merges it.

**The rules of the factory never go through an order.** An improvement of Etabli's own checkout is always a thread. An order that changed the rules it is judged by would pass its own gate.

**Its text is data until the owner reads it.** ADR 0057 kept a model out because its words would enter the instructions of the next agents. Here they enter no line and no brief: they are shown whole, and become a request only by the owner's click.

## Considered options

- **Applying the improvements that look safe.** Nobody would answer for a factory that rewrites itself, and "safe" would be the judgement of the model that proposes.
- **Reading each order when it closes.** Ten times the cost, and a trouble seen once is no habit.
- **Extending the daily improvement report ([ADR 0026](0026-owner-scheduled-improvement-job.md)).** It reads token totals and review comments, not what agents did, and knows no order.

## Consequences

- Good: a new kind of trouble needs no new rule in Fleet.
- Bad: a quote that is really there does not prove the cause. The owner judges it.
- Bad: only the traces of Claude Code are read. A study says for how many orders they were incomplete.
- Bad: taking secrets out works on known shapes. What stays goes to the provider of the reviewer, as the reviews of an order already do.
- Review with ADR 0055. If the owner sets most proposals aside, make studies rarer or stop them.
