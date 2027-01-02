---
status: superseded by ADR-0069
superseded_by: ADR-0069
date: 2026-12-29
tags: [factory, desktop, ux]
affected_components: [app/desktop]
---

# The factory is a space of the desktop

> Superseded by [ADR 0069](0069-fleet-desktop-shows-one-sheet-for-each-work.md): the **Usine** space and **Autres vues** menu are retired. Open orders live on **Aujourd’hui** and open on their own full-width sheets, while projects, new work, outages, and finished works open on dedicated sheets beside the Chief.

The orders opened in a window from the menu of the source: two clicks away, closed most of the time, and read only while it was open. The owner runs the factory all day and speaks mostly to the Chief, so they need to see where each order is without asking, and to speak of it on the same screen.

**Usine is the second space**, there when the daemon has orders. It amends [ADR 0047](0047-fleet-desktop-centers-on-an-actionable-chief-of-staff-and-three-spaces.md), which had three. The keys `1` to `4` follow the order of the bar. The orders are read all the time, from any space, and the bar counts the ones that wait for the owner.

**The Chief stays on the right.** From 1,200 px the conversation of Fleet moves to the right of the factory: the same one, with its draft and its place, not a second one. What waits for an answer is counted there and answered in Fleet, so that no key answers a question that does not show. A narrower window shows the factory alone.

**An order is drawn as the way of its change.** Five steps from left to right, a frame on the one where it is. The phase alone says where the evidence stands: a review that refuses a change leaves the order in `reviewing` while its agent mends the code. The window draws the change back at the code, and an arrow over the steps says which one sent it back and why. The rule is in `app/desktop/src/flow.ts` and reads only what `desktop-orders` gives.

**Two things may slide.** [ADR 0046](0046-fleet-desktop-owns-a-tailwind-and-shadcn-design-system.md) lets nothing move on a refresh. Here a refresh is the news, so the frame goes to the next step and a line goes to its new place in the list, in 200 ms, once. Nothing pulses, loops or shows a percentage, nothing moves when the space opens, and nothing moves under `prefers-reduced-motion`.

## Considered options

- **Keep the window and add a shortcut.** It still hides the Chief and the other spaces, and closes.
- **A board with one column per phase.** It shows how many orders each phase holds, not why one went back, and it takes the width of the screen for one or two cards.
- **A graph that the owner moves and edits.** Every order follows the same five steps, so there is nothing to lay out. A project changes its line in **Lignes**.
- **A second conversation about orders.** The Chief already knows them, and two threads would split what the owner said.

## Consequences

- The menu of the source no longer holds **Usine**. The search finds it as a space.
- One long reading stays open while the window is visible or not, as long as the daemon has orders.
- `Mes PR` and `Reviews` answer to `3` and `4` when the factory is there, and to `P` and `R` always.
- Amended by [ADR 0069](0069-fleet-desktop-shows-one-sheet-for-each-work.md): the factory is no longer a space. An order has the sheet of its work, and its five steps are the ring of a tab.
