---
status: accepted
date: 2026-12-29
tags: [factory, chief, desktop]
affected_components: [crates/fleet/src/daemon, app/desktop]
---

# The Chief writes an order and the owner starts it

The owner speaks mostly to the Chief, and the Chief knew nothing of the orders: `order-show` took the owner's terminal only. It could neither say where an order was nor help to write the next one.

**The Chief reads the orders.** `order-show` now also takes the chief's exchange pane and its active Desktop turn, the two that already act for the owner ([ADR 0047](0047-fleet-desktop-centers-on-an-actionable-chief-of-staff-and-three-spaces.md)). A specialist, a coordinator, a worker and a run for a Slack message stay refused. Starting, retrying and abandoning an order stay with the owner alone ([ADR 0055](0055-an-order-carries-one-change-to-its-merge-on-recorded-evidence.md)).

**It writes an order as text.** A block `ordre` in its reply holds the project, its repo when it has several, the name and the whole request. Desktop shows it whole with **Lancer**, which sends exactly what shows as the owner's own `desktop-order`. A block that is not closed offers nothing, since a reply that is being written or was cut holds only a part of the request. Only the conversation of the Chief draws such a block: the same text from an agent, a PR or a file stays text.

**The daemon keeps no draft.** A draft that became an order is found again by its project, its name and the first line of its request. A window that no longer lists that order still starts no second one: `desktop-order` answers the same request with the order it became, open or delivered. A request delivered once stays delivered, whatever was started and given up after it: only a terminal has it done once more. A request whose orders were all given up starts again, under its name and the first free of `-r2`, `-r3`: its first agent and its branch stay as they are, and the record says which name was asked.

**A word leads to an order.** Its id between backticks, with a phase when the reply speaks of one step, becomes a link that says its title. An older one, in no list of the window, is read once its link is used. Speaking of an order to the Chief uses the reference that a PR or a decision already has over the message field.

## Considered options

- **Let the Chief start orders.** Rejected by the owner: a request read in an issue or a PR could become work without them.
- **A proposal in the daemon**, as for memory. Rejected: a table, an expiry and a second list to clear, for a text that the conversation already keeps.
- **The list of orders in every prompt of the Chief.** Rejected: it costs each message, and one read command gives it when a message is about the factory.

## Consequences

- The mandate of the Desktop Chief grew, so its policy version moves: the owner confirms the profile of the Chief once more.
- An older daemon leaves the Chief without orders, and an older window shows the block as code.
- A request with a code block inside would end its own block. The Chief is told to write none.
