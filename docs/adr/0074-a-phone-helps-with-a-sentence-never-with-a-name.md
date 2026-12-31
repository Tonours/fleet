---
status: accepted
date: 2026-12-31
tags: [desktop, mobile, ux]
affected_components: [app/desktop]
---

# A phone helps with a sentence, never with a name

Since 15 December the text fields of Fleet Desktop switch off spell checking and automatic correction, and leave the settings of the system alone. The window then came to the phone ([ADR 0064](0064-the-phone-runs-fleet-desktop-over-a-confined-ssh-key.md)), and the rule with it. There the keyboard is what writes most accents and capitals of a French text.

**On a computer, nothing changes a word.** This stays as it was decided, in every field.

**On a phone, a field of sentences leaves the keyboard alone.** A message, an answer, a request, a reason or a correction asks nothing of it: it corrects, proposes and puts capitals as its owner has set it.

**A name, a path, a command, a code or a search stays as it is typed, on every device.** It did not: the WebView asks for a capital at the start of each text field that says nothing about it.

**Each attribute takes one thing away.** This was read in the source of Chromium, `ImeUtils.java` and `input_method_controller.cc`:

| Attribute | What the keyboard of Android no longer does |
| --- | --- |
| `autocorrect="off"` | Correct a word by itself |
| `autocomplete="off"` | Propose words |
| `autocapitalize="none"` | Start a sentence with a capital |
| `spellcheck="false"` | Nothing: only the page stops underlining |

**The field says it, not the page.** `Textarea` and `Field` are for sentences. `Input` is for names, and `verbatim` gives its attributes to a text of several lines.

## Considered options

- **Let a computer correct too.** Rejected: the decision of 15 December stands, and its keyboard has the accents.
- **Let nothing help on a phone.** Rejected: each accent then costs a long press or a choice in the list.
- **A setting.** Rejected: the keyboard of the phone has its own, for every app.

## Consequences

- On a phone the keyboard can change a command that is written in a message. Its owner reads it before it leaves: Enter starts a line there, and the button sends.
- What a keyboard does with these marks is its own choice. They were read in the source, not tried on a phone.
- A new field takes its side with the component that it uses.
