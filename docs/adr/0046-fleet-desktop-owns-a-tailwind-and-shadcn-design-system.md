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
- `--attention` marks a pending choice only. Warnings, errors, success and the neutral focus ring have their own tokens.
- In Fil, use one attention label above the question. Use a clock and local time when a deadline is documented. Otherwise use the pending-choice icon. A neutral bent arrow introduces a documented consequence below the waiting agents. Neither signal is an action.
- Follow the system theme. There is no theme selector.
- No decorative animation, so `tw-animate-css` is not a dependency.
- CSS must work in Safari 16.4, the engine of the macOS 13.3 floor. This excludes `light-dark()`.

## Consequences

- Good, because hierarchy and state are explicit in the code and can be tested.
- Bad, because Fleet maintains the copied components itself and ships a larger bundle.
- Bad, because macOS versions before 13.3 lose support.
