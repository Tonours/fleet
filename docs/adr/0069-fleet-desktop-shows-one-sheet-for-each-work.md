---
status: accepted
date: 2026-12-30
tags: [desktop, design-system, ux]
affected_components: [app/desktop]
---

# Fleet Desktop shows one sheet for each work

The window sorted by kind of object. One request of the owner had a line in each space: its order in **Usine**, its agent in **Fleet**, its PR in **Mes PR**. The owner put the three together by hand, all day, for several projects. Nothing held them to one another either: the line of an order could ask to unblock it while its page said that there was nothing to do.

**A work is the object of the window.** It is one request, one agent and one PR, and it has one sheet: what was asked, what it gives, what changed to give it, what proves it, and the merge. Who works on it stands at the right, and what is said about a line stands level with that line. An agent without an order and a PR without an agent are works too.

**The day comes first, by gesture.** « Aujourd'hui » sorts what waits by what the owner has to do: answer, merge, unblock, review. The longest wait comes first. The works in hand stay along the top of the window, at the bottom of a phone, and each one keeps its place, its scroll and its draft. The four spaces leave one at a time, each in the change that replaces it.

**One state has one voice.** One function gives the word of a state, its sentence, its mark and its act. The line, the tab, the page and the phone read it, and none works it out again.

**The look is Graphite.** Panes that touch, one thin line between them, greys that are close to each other, small type in Geist, and one orange that says « this waits for you » and nothing else. The owner chose it among three drawings of the same screens.

The rules of behaviour are in [Desktop design](../desktop-design.md).

Amended 2026-12-31: what answers the hand takes no time. A press and a hover show in their first frame, and only what the hand leaves fades. One mark turns on a page and rests when nobody looks, where each one turned without an end.

## Colours

The values live in `app/desktop/src/style.css`. A text is measured on the ground where it reads least well, over every state of the drawing. AA asks 4.5:1 for a text, 3:1 for the outline of a field, the focus, and a mark that says something no word beside it says. `--done` and `--rest` are quieter: they never stand without their word.

| Token | Its job | Light | Lowest contrast | Dark | Lowest contrast |
| --- | --- | --- | --- | --- | --- |
| `--surface-subtle` | ground of the bar and of the right column | `#f5f5f6` | – | `#0b0b0d` | – |
| `--background` | the sheet of a work | `#fff` | – | `#151518` | – |
| `--popover` | what is laid on it: a card, a field, a menu | `#fff` | – | `#1f1f23` | – |
| `--secondary` | a quiet fill: a chosen section, a word one can change | `#f2f2f3` | – | `#222226` | – |
| `--border` | the line between two panes | `#e8e8eb` | – | `#2e2e34` | – |
| `--input` | the outline of a field | `#888893` | 3.2 | `#72727e` | 3.8 |
| `--foreground` | names, titles, what one reads | `#18181b` | 14.6 on `#f3e7e1` | `#ececef` | 11.1 on `#303035` |
| `--muted-foreground` | facts, the sentence under a name | `#64646d` | 5.2 on `#f1f1f3` | `#9d9da7` | 4.9 on `#303035` |
| `--primary` | the one filled button, the figure of a remark | `#1c1c20` | – | `#d8d9de` | – |
| `--primary-foreground` | the text on it | `#fff` | 17.0 on `#1c1c20` | `#131316` | 13.2 on `#d8d9de` |
| `--ring` | the focus | `#5b5b66` | 6.2 | `#a5a5b0` | 7.5 |
| `--attention` | the lamp: this waits for you | `#da5a10` | 3.5 | `#f1935a` | 7.9 |
| `--success` | given | `#26734e` | 5.3 on `#fbf4e4` | `#7fcaa2` | 7.7 on `#2f2615` |
| `--destructive` | failed, « Bloqué » | `#b53b31` | 5.3 on `#fcf3f2` | `#f0968c` | 7.6 on `#2a1917` |
| `--warning` | to look at, in words | `#a34a10` | 5.4 on `#fbf4e4` | `#ffab78` | 8.1 on `#2f2615` |
| `--primary-hover` | the filled button under the pointer | `#333339` | – | `#e8e8ec` | – |
| `--control` | a plain button | `#fff` | – | `#26262b` | – |
| `--control-hover` | a plain button under the pointer | `#f7f7f8` | – | `#2f2f35` | – |
| `--hover` | any other thing under the pointer | `#f7f7f8` | – | `#1b1b1f` | – |
| `--chip` | the ground of a key | `#f1f1f3` | – | `#303035` | – |
| `--switched` | the chosen half of a switch | `#fff` | – | `#303035` | – |
| `--lead` | the band of the thing to do now | `#f7f7f8` | – | `#1c1c20` | – |
| `--done` | the mark of what is behind us, or off | `#a9a9b2` | – | `#6c6c77` | – |
| `--press` | over the ground of what is pressed | 7 % of `#14141e` | – | 8 % of `#fff` | – |
| `--press-main` | the same, over the filled button | 20 % of `#fff` | – | 16 % of `#000` | – |
| `--press-muted` | the quiet words of what is pressed | `#515158` | 5.8 | `#b1b1b9` | 4.8 |
| `--running` | the mark of what is at work | `#55555f` | 6.8 | `#c4c4cd` | 10.5 |
| `--past` | the parts of the ring that are given | `#5b5b66` | – | `#a5a5b0` | – |
| `--rest` | the parts of the ring to come, the track of the mark that turns | `#c3c3ca` | – | `#4c4c56` | – |
| `--say` | what the Chief or the agent says | `#3f3f47` | 9.3 on `#f2f2f3` | `#c6c6cd` | 8.8 on `#2f2615` |
| `--under` | the line under a link | `#c4c4cb` | – | `#55555e` | – |
| `--band` | the band of a file | `#fafafb` | – | `#18181b` | – |
| `--code-number` | the number of a line, a sign of the code | `#6c6c76` | 4.6 on `#f0f0f2` | `#91919c` | 4.8 on `#2f2615` |
| `--added` | a line added | `#f1f8f4` | – | `#12231b` | – |
| `--added-edge` | its edge | `#93cdb0` | – | `#3d7d5d` | – |
| `--removed` | a line removed, « 3 machines » when Fleet cannot run | `#fcf3f2` | – | `#2a1917` | – |
| `--removed-edge` | its edge | `#ebb2ac` | – | `#8d4b45` | – |
| `--code-word` | code: a word of the language | `#6a5b96` | 5.2 on `#f0f0f2` | `#b5a8da` | 6.8 on `#2f2615` |
| `--code-text` | code: a text | `#2a734e` | 5.2 on `#fbf4e4` | `#92cdaa` | 8.2 on `#2f2615` |
| `--code-type` | code: a type | `#2f5d92` | 6.2 on `#fbf4e4` | `#93b9e8` | 7.3 on `#2f2615` |
| `--warning-wash` | under a line that somebody objects to, a word that changed, a notice | `#fbf4e4` | – | `#2f2615` | – |
| `--success-wash` | under the figure of a remark that was handled | `#eaf5ef` | – | `#15281f` | – |
| `--well` | the ground around the picture of the product | `#f5f5f6` | – | `#0e0e10` | – |
| `--chosen` | an answer that is chosen, a marked row, a selection | `#f0f0f2` | – | `#232327` | – |

A colour has one job. Red and orange never stand without their word. The grounds are grey. One takes a pale tint where it points at a single thing: a line added or removed, a line that somebody objects to, a remark that was handled, a word that changed in a question, a notice, the tab of a work that calls.

## Type, spacing, shape, motion

Sizes are written in `rem`, so that the window still grows by one eighth from 2,200 px.

| What | Value | Where |
| --- | --- | --- |
| Typeface | Geist, and Geist Mono for code only | Both under the SIL Open Font License 1.1, bundled, no network call |
| Title | 24 on 31 px, weight 550, −0.022em. 22 on 28 on a phone | The name of a page, a question on its own page |
| Lead | 18 on 25 px, weight 520 or 550, −0.014em | The question that stands open on the day, the sentence of a new work, the title of a dialog |
| Text | 14 on 20 px, weight 400. A name has 520, the heading of a section 560 | A name, a label, a short sentence |
| Reading | 14 on 22 px, 16 on 24 on a phone | What runs over several lines: a reply, a question, a message that one writes |
| Fact | 12.5 on 18 px | A state, an hour, a key |
| Code | 12.5 on 20 px, Geist Mono | A line, a command |
| Field under a finger | 16 on 22 px | So that a phone does not zoom |
| Sides | 32 px around a sheet, 26 on a small laptop, 20 upright on a phone, 18 sideways. 20 px in the right column | – |
| Steps of spacing | 2, 4, 6, 8, 10, 12, 16, 20, 24, 32 px | – |
| Section | 22 px over it, 16 sideways. The name of a gesture has a column of 108 px, 104 on a small laptop | – |
| Radius | card 9, control 8, what sits inside 6, key 5. A bead and a figure are round | The inner one is always the smaller |
| Height | button 32 px, wide act of the foot 36, field 44. 44 for anything a finger touches | – |
| Bar | 56 px high. A tab has 136 to 224 px, the open one 184 at least and 340 at most | – |
| Icon | 15 px, a line of 1.8 | 16 and 1.8 under a finger |
| Hover, press | At once, then 100 ms back to rest | `--quick`, which was the time of both ways |
| The mark that turns | Twelve steps, 3 s for what goes on by itself, 1 s for what one has just asked | `--turn`, `--turn-wait`, new |
| What arrives | 180 ms, `cubic-bezier(.2, .7, .2, 1)` | `--settle`, which had 160 ms |
| What leaves | 120 ms, `cubic-bezier(.4, 0, 1, 1)` | `--leave`, new |
| Depth | A hairline of 1 px. A shadow only under what floats | By night a lighter ground replaces it |

## Components

| Component | What it does | Replaces, in `app/desktop/src` |
| --- | --- | --- |
| Mark | A state at the size of a word | `components/status-label.tsx`, `components/dot.tsx`, `.step-mark` |
| Strip | What holds for the whole window, on every page | `components/notice.tsx`, `components/stopped.tsx`, `[data-part=late]` of `App.tsx` |
| Field | A word to the agent or to the Chief | `components/foot-line.tsx`, `.composer-box`, `Completion.tsx` |
| Row | A work in a list | the rows of `FactorySpace.tsx`, `SubjectList.tsx`, `ExistingRequests.tsx`, the lists of `Work.tsx` and `Reviews.tsx` |
| Day | What waits, by gesture, then what goes on without me | `Opening` and `Decision` in `Workspace.tsx`, `opening.ts`, `Return.tsx`, `Moved.tsx`, `Decided.tsx`, `BlockagesDialog.tsx` |
| Tab | A work in hand: its name, what happens in it, its ring | `components/spaces.tsx`, the bar of `App.tsx` |
| Ring | Five parts for the five steps, one lamp | `Marks` and `Sign` of `OrderFlow.tsx`, `.order-marks` |
| Search | A work, a project, an act | `Palette.tsx` |
| Head and request | What was asked, in its words | the article of `OrderFlow.tsx`, the head of `PersonalDetail.tsx`, `components/page.tsx`, `components/about.tsx` |
| Steps row | State and table of contents of the sheet | `.order-flow`, `.order-way`, the tabs of `OrderFlow.tsx` |
| Right column | Who holds the work: its head, the talk, the foot | `Subject.tsx`, `AgentDialogue.tsx`, `AgentDetail.tsx`, `Pages.tsx`, `Split.tsx`; for the Chief `components/chief.tsx` and `components/at-work.tsx` |
| Act | The one thing to do now, in the foot | `PullButton` and `Acts` |
| Version | Which version one reads, since when | nothing: today shows the last one only |
| File, line, fold | A change to read | `PullFiles.tsx`, `PullSection.tsx` |
| Exchange | What was said and what happened, in one thread | `Journal` of `OrderFlow.tsx`, `AgentDialogue.tsx` |
| Merge | What is proved, and the name of what is not | `Proof` and `PullButton` of `OrderFlow.tsx`, `cautionOf`, `optionalOf`, `remarksLeft` of `flow.ts` |
| Objection | What another agent holds against a line, and three ways out | `Found`, `Answer` and `Changed` of `OrderFlow.tsx` |
| Remark | A correction, level with its line | nothing: today a correction is a message |
| Picture | The result, before and after, desktop and phone | `ResultDialog.tsx`, `components/image-preview.tsx`, `OptionPreview.tsx` |
| Question and answer | A question, its reasons, its options word for word | `Decision.tsx`, `components/request.tsx`, `components/answered.tsx`, `components/lost-decision.tsx` |
| Way out | What one can do about a block | `Acts` of `FactoryLine.tsx`, `BlockagesDialog.tsx`, `AccessDialog.tsx` |
| Sentence | A new work, whose words change under the hand | `NewOrder` of `FactoryLine.tsx`, `OrderDraft.tsx` |
| Project page | Its steps, what is reserved, what it learned | `LineEditor` of `FactoryLine.tsx`, `components/rail.tsx`, `FactoryStudy.tsx`, `FactoryImproving.tsx` |
| Machine page | Its state, its readings, its accesses | `components/source-menu.tsx`, `components/tool-menu.tsx`, the diagnosis of `App.tsx`, `AccessDialog.tsx`, `Pairing.tsx` |
| Call | A work that needs me while I am in another | `[data-part=recall]` of `Workspace.tsx` |
| Menu, dialog, notice | Rare acts, what cannot be undone, what just happened | kept: `components/ui/dialog.tsx`, `components/ui/alert-dialog.tsx`, restyled |
| Ghost | What is being read | the « Lecture… » lines of today's pages, one by one |

A menu, a dialog, a switch and a select stay on shadcn and Base UI.

## What it changes in earlier decisions

- **[ADR 0046](0046-fleet-desktop-owns-a-tailwind-and-shadcn-design-system.md)**: greys may lean to blue, by 6 levels of 255 at most for a ground and 12 for a word or a line. Text has four sizes. Corners have 9, 8, 6 and 5 px. The focus is a ring of 2 px again, on every control. A field keeps its outline at 3:1, a button does not need one, because its word names it. What arrives takes 180 ms. What stays: one filled action on a page, the theme of the system, no decoration that moves, Safari 16.4, and tests that measure all of it.
- **[ADR 0047](0047-fleet-desktop-centers-on-an-actionable-chief-of-staff-and-three-spaces.md)**: the spaces, the third column and the line between two columns leave. The Chief stands at the right of every page that is not a work. Its authority does not change, nor do the guards of an answer.
- **[ADR 0059](0059-the-factory-is-a-space-of-the-desktop.md)**: Usine is no longer a space. The five steps are a ring on a tab and the table of contents of the sheet. The arrow back is a sentence that says who sent the change back. A page comes from its side when one moves. On a refresh the frame and the lines no longer slide: only a check that was just given draws itself, once and in its place, which is also the one exception to what ADR 0046 says of live output.

## Considered options

- **Keep the four spaces and give them the new look.** Rejected: one request would still have a place in each.
- **A list, a message and a talk.** Rejected: it showed what is said about a work, and the work itself stayed one click away.
- **The day drawn in time, one line for each work across its five steps.** Rejected: it shows the traffic well, but a line has no room for a name, an agent without steps says nothing, and hours do not fit on a phone.
- **One page for each day, written by the Chief and the owner.** Rejected: a work that lasts three days is told on three pages.
- **A command that sets an objection aside.** Still rejected ([ADR 0068](0068-an-objection-that-only-its-author-answered-waits-for-the-owner.md)): the window keeps that choice on the device, and the merge on GitHub is the decision.

## Consequences

- The change comes in small steps. Colours, typeface and shapes first, on the pages of today, then one page after the other. The window is usable after each one, and the old page leaves in the same change.
- Until the last space leaves, the window has two ways to reach some works.
- The keys `F`, `U`, `P`, `R`, `H` and the figures for the spaces leave. `0` opens the day, `Alt` and a figure opens a work in hand.
- Which files were read, which works are in hand and which objection was set aside are kept on one device. Another one does not know them.
- The tests of the look change with the first three steps. The tests of the decisions change their locators, never what they assert.
