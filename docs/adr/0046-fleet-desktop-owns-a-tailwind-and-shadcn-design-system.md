---
status: accepted
date: 2026-12-12
tags: [desktop, design-system, ui]
affected_components: [app/desktop]
---

# Fleet Desktop owns a Tailwind and shadcn design system

The hand-written Desktop stylesheet decided action priority by position (`:last-child`) and used one accent for pending choices, warnings and focus, so emphasis changed whenever markup moved. Fleet Desktop uses Tailwind CSS v4 and shadcn/ui components on Base UI, copied into `app/desktop/src/components/ui` and reviewed as our code. A manual stylesheet keeps the implicit selectors that caused the problem, and Radix is not the base because one library must own focus, Escape and the top layer of every dialog.

## Rules

- At most one filled action per surface. Every button names its variant.
- `--attention` marks a pending choice only. Warnings, errors, success and the focus have their own tokens.
- In Fil, use one attention label above the question. Use a clock and local time when a deadline is documented. Otherwise use the pending-choice icon. A neutral bent arrow introduces a documented consequence below the waiting agents. Neither signal is an action.
- Follow the system theme. There is no theme selector.
- No decorative animation, so `tw-animate-css` is not a dependency.
- CSS must work in Safari 16.4, the engine of the macOS 13.3 floor. This excludes `light-dark()`.

## Consequences

- Good, because hierarchy and state are explicit in the code and can be tested.
- Bad, because Fleet maintains the copied components itself and ships a larger bundle.
- Bad, because macOS versions before 13.3 lose support.

## Amendment: plain greys, thin lines and a soft focus (2026-12-24)

Greys with some blue, five sizes of corner, ten sizes of text, shadows under what does not float and three coloured grounds had piled up over the shadcn base. The owner found the window crowded and too round, and its focus rings too hard.

- Greys have no hue. A colour is a dot, an icon, a word or a line of code, never the ground behind them. Orange is a sign only: its words stay in ink, because orange words would fall under 4.5:1 on a tinted line.
- A list stands on the ground of the page. A tint tells the line in use and the line under the pointer, and it needs that ground to be seen.
- Lines of 1 px divide the window. A shadow says that something floats over the page: a menu, a dialog, a tooltip, the button that leads to the last message.
- Corners are 6 px, 4 px for a button, a key or a line of a menu, 2 px for a dot.
- Text has three sizes: 24 px on 32 for the title of a page and the question that waits, 16 on 24 for what is read, 14 on 20 for what helps. The theme gives no other, so a class such as `text-lg` no longer exists.
- Distances are 4, 8, 12, 16 and 24 px. A control adds 5 px above and below its line of 20 px, which makes 32 px with its outline.
- The focus is a grey tint on a control or on a part of the page, a stronger outline on a field, a line in ink at the top of a list or of a reading area. The ring in ink comes back when the system asks for more contrast.
- Red is the word of a button that destroys, not its ground. The filled button is the one that goes on.

`tests/rig.ts` measures these rules on every surface, light and dark, except the distances, with the contrasts it already held: 4.5:1 for a text, 3:1 for the outline of a control.

## Amendment: two durations and one curve (2026-12-28)

Durations of 90, 100, 120 and 160 ms stood side by side with two curves, and most controls changed without any transition.

- What answers a gesture takes 100 ms (`--quick`): the tint of a line or a button, the outline of a field, the arrow of a fold.
- What arrives takes 160 ms (`--settle`): a column fades in, a menu or a dialog also comes from 4 px under its place.
- Both use one curve, `--out`. Tailwind's own default duration and curve point to the first pair.
- A button has a pressed state. The mark of a keyboard focus shows at once.
- Nothing moves on a refresh, on live output or on a scroll position, and nothing moves under `prefers-reduced-motion`. The factory has one exception ([ADR 0059](0059-the-factory-is-a-space-of-the-desktop.md)).

## Amendment: a dialog stands out in the dark (2026-12-28)

In the dark a dialog had the grey of the page and a veil of 16 %, so nothing told it from what it covered.

- A dialog has the ground of a menu, `--popover`, and what stands in it is one grey lighter too (`.layer`). The veil is 48 % in the dark, 16 % in the light.
- A line of 1 px divides its title and its actions from what scrolls.
- The search hangs at 14 % of the window, 128 px at most, and takes the height of its results. Its field stays still.

## Amendment: one ground for every list (2026-12-28)

- The list of **Mes PR** and **Reviews** has the ground of the lists of Fleet, `--surface-subtle`.
- On that ground the row in use is `--rail` and the one that has the keyboard `--rail-strong`: the usual tint was 1.04:1 there.
- Tabs have the line of the spaces, and their words start where the title starts.

## Amendment: one sheet for each work (2026-12-30)

[ADR 0069](0069-fleet-desktop-shows-one-sheet-for-each-work.md) changes the greys, the sizes of text, the corners, the focus and the longer of the two durations. What it does not name stays as it is above.
