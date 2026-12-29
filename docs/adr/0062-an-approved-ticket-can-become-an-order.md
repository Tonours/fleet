---
status: accepted
date: 2026-12-29
tags: [factory, linear, slack]
affected_components: [crates/fleet/src/daemon, crates/fleet/src/config]
---

# An approved ticket can become an order

Work reaches Fleet through Linear and Slack, where it is triaged and approved. The factory took only what the owner typed or what the Chief wrote. The same ticket went to a coordinator, whose worker leaves none of the evidence an order asks for.

**The intake stays, and only its end changes.** Triage, the question, trust and the limit of 4 tickets are the same. A ticket rated `standard`, neither a security one nor a mission, starts as an order of the project that takes orders and holds its repository.

**A team asks for it.** `orders: true` in the `linear` key of its project. By default nothing changes for a team that already works with coordinators.

**The owner's go names the order.** The approval is bound to `order:<project>`, as it is to a specialist. A go given for a coordinator starts no order, and the reverse. No agent starts one, as before ([ADR 0055](0055-an-order-carries-one-change-to-its-merge-on-recorded-evidence.md)): `@fleet fix` is the owner's own go ([ADR 0051](0051-a-slack-fix-is-the-owners-go-for-a-linear-ticket.md)). That go names a ticket and not where it goes, so for its 2 hours it answers the question of an order as it does that of a specialist.

**The ticket follows the thread of the order.** It closes with it, by the rules that a worker already has. A ticket that is canceled or given to someone else stops the thread, and the daemon abandons the order.

## Considered options

- **Every ticket becomes an order.** Rejected: a high-risk or security ticket has a path of its own, with a plan and authors that an order does not ask for.
- **On as soon as a project takes orders.** Rejected: it would move live tickets of a team to another way of working without anyone choosing it.
- **The coordinator starts the order.** Rejected: an agent would start one, and a coordinator would have nothing left to coordinate.

## Consequences

- An order goes before the specialist of a repository. Who wants the specialist leaves `orders` off.
- Abandoning such an order leaves its ticket `started` until its thread is resolved, as with any thread.
- Text from Linear is the request of an order. It is marked as data, and the plan, the reviews and the owner's merge stand between it and `main`.
