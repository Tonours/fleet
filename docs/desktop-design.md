# Desktop design

What the window becomes, and the rules that each page of it follows. [ADR 0069](adr/0069-fleet-desktop-shows-one-sheet-for-each-work.md) says why, and holds the colours, the sizes and the components. [Fleet desktop](desktop.md) says what the window does today. Until the last of the four spaces leaves, the two differ.

## The window

```
┌ Aujourd’hui │ a work │ a work │ a work ×│ + ──────────────── Chercher Ctrl K  3 machines ┐
│ 9 pour toi  │ state  │ state  │ state   │                                                │
├───────────────────────────────────────────────────────┬────────────────────────────────┤
│ project, PR, asked when                             … │ its agent              Échange │
│ Name of the work                            Version 3 │ what the agent does now        │
│ The request, in the words it was made with            │                                │
│ Résultat · Changement · Contrôles · Relecture         │ what the agent says            │
│ ───────────────────────────────────────────────────── │                                │
│ Résultat    the picture, the file or the answer       │ 1  a remark, level with …      │
│ Changement  file by file, what is not read yet first  │                                │
│    11  const next = { ...filters }                  2 │ 2  … its line or its point     │
│ Contrôles, Relecture                                  │ ───────────────────────────────│
│                                                       │ the field, then the one act    │
└───────────────────────────────────────────────────────┴────────────────────────────────┘
```

- **A work** is one request, one agent and one PR. An agent without an order and a PR without an agent are works too.
- **Along the top**, **Aujourd’hui** with the number of works that wait for the owner, then the works in hand. A tab says the name, then what happens in two or three words. Its ring has five parts: plan, code, checks, review, merge. A tab never changes place because its agent moved on.
- **At the left**, the sheet. The row under the request is both the state of the work and its table of contents.
- **At the right**, who holds the work. The head and the foot stay in the window, the remarks follow the sheet. On a page that is not a work, the Chief stands there.
- **The foot** of that column holds the one act of the page.

**Aujourd’hui** sorts what waits by gesture: **Répondre**, **Fusionner**, **Débloquer**, **Relire**. The longest wait comes first in each. Then comes what goes on without the owner.

## One state, one voice

- One function gives the word of a state, its sentence, its mark and its act. The tab, the row, the page and the phone read it.
- The word fits in a tab: two or three words, never cut, never on two lines. The day and the page say the same thing in a sentence.
- A state is a word first, then a mark, then a colour. The mark and the word take their colour from the same rule.
- Orange says that something waits for the owner, and nothing else. Red says that something failed, contradicts the request or is blocked. Green says given. Grey says at work or at rest.
- The numbers of a sentence are those of what it shows. The size of a change is counted from its lines. A fold says what it hides, and a patch that GitHub cuts says so.
- What stands still because of one outage is one item, the outage. Each work it holds starts again by itself.

## Decide

- The question and its answers are the agent’s, word for word. An advised answer says **Conseillé** and is never chosen in advance.
- Nothing leaves on the first press.
- A question that changed while it was read refuses the answer. The choice is cleared, and the notice says what was chosen, what it said, and what it says now.
- Linked questions are read one by one and leave together. An agreement is a question with two answers and no advice. A refusal asks for its reason.
- An objection is a decision too. Its page says first when the result contradicts the request, and names each test that the change weakens. Its three ways: another version, a check by another model, or the merge as it is.
- An act that leads to a place of the page is full while that place is out of sight, and an outline once it is there. It gives the focus to the card, never to one of its choices.

## Correct

- A press on a line or on a point of the picture puts a remark there. The remarks leave together, in one act, with the word under them.
- While some wait, the merge is not offered, and the page says why. Nothing offers a correction where none could leave.
- A file is marked as read. A new version of it is to read again. Over a dozen files, they are read by folder, and those that a tool wrote come last.

## What holds a work, and what is not known

- What holds a work is said the same way each time: the cause with its proof, then two or three ways out, the likeliest first. When the way out is a command, it is written whole, and an act checks that it worked.
- An agent without a sign for ten minutes waits for its owner.
- What is not known is said, with its hour, and never filled in. Cut off, a work that waited keeps its word with its hour. An effect without an answer is looked at, then told to Fleet, and never tried again by itself.

## Words

**travail**, **version**, **fusionner**, **prêt à fusionner**, **contrôles**, **relecture**. The window says **tu**. Each label reads alone, out of its page and at the width of a phone.

## Room

| Form | The window | The sheet | The right column |
| --- | --- | --- | --- |
| Large screen | 1,800 px and more | Two halves: result, checks and review at the left, change at the right | 460 px |
| Desk | 1,240 to 1,799 px | One column. On a version to merge, checks and review stand beside the result | 392 px |
| Small laptop | 900 to 1,239 px | One column | 320 px. Under 1,040 px the Chief takes 300 to 320, so that the title of the day holds on one line |
| Sideways, before the two around it | 640 to 999 px, at most 560 px high | One column. A question has its reasons at the left and its answers at the right | 300 to 330 px |
| One column | Under 640 px, or under 900 px when it is higher than 560 px | One column, the works in hand under the thumb | Its head goes under the title, each remark under its line, its foot over the tabs |

- The names of the gestures have a column of their own, so that all the works of the day start on the same line. A request, a reason or a question never goes past 780 px.
- The tabs share the room that the day, the tools and the open page leave: 136 to 224 px each, 184 at least for the open one. Under a finger the bar holds whole places only: the day, the works that fit at 150 px, **3 autres, 1 pour toi**, and **+**. The bar is measured, not the window.

## Keys

| Where | Key | What it does |
| --- | --- | --- |
| Everywhere | `Ctrl K` | Find a work, a project, an act |
| | `N` | New work |
| | `0` | **Aujourd’hui** |
| | `Alt 1` to `Alt 9` | The first work in hand, the second… |
| | `←` `→` | Previous work, next work |
| | `J` `K` | Next row, previous row |
| | `/` | Write |
| | `T` | The whole talk |
| | `Ctrl ↵` | Launch, restart, send the corrections |
| | `Échap` | Close the last thing opened, then the day |
| A question | `1` to `9`, `↑` `↓`, `↵` | Choose, then send |
| A version | `C` | Correct the line |
| | `L` | The file is read, go to the next one |
| | `B` | See the version before, while the key is held |
| | `E`, `O` | The editor, the terminal of the agent |
| The talk | `↵`, `⇧↵` | Send, new line |
| | `Ctrl .` | Stop the answer of the Chief |

On a Mac, `⌘` stands for `Ctrl` and `⌥` for `Alt`. Single keys can be turned off, the figures of a question and `Ctrl K` stay.

- `Tab` follows the order of reading: tabs, sheet, right column. What it reaches always shows whole: the room of the head, of the steps and of the foot is measured and given to `scroll-padding`.
- The focus goes to what an act led to, and is never lost when the page changes. A menu that opened over the page closes when the focus leaves it.
- A field has an outline at 3:1. A card, an answer or a button does not need one, because its words name it. So what one writes in never looks like what one presses.

## What moves

A thing goes straight to its place and stops there. A move says where one went, what came, or that the hand was heard. Nothing else moves.

| Name | Time | For |
| --- | --- | --- |
| `--quick` | 100 ms | What answered the hand goes back to rest. The answer itself takes no time |
| `--leave` | 120 ms, `--in` | What goes |
| `--settle` | 180 ms, `--out` | What opens, what makes room for it, a check that is drawn |
| `--pass` | 240 ms, `--out` | A page, a message on its way, a step that passes |
| `--turn` | 3 s, twelve steps | The mark of what goes on by itself |
| `--turn-wait` | 1 s, twelve steps | The mark of what one has just asked |

1. **The act is never late.** The new state is in the page at once, and the move is laid over it. No press is lost in a move.
2. **A move can be cut short.** A second act starts from where the first one has come.
3. **Only `transform` and `opacity` move**, and a colour that goes back to rest. Two small exceptions: the stroke of a ring or of a check, and the edge of the field that one enlarges. Nothing lays the page out again.
4. **What is under the pointer or the finger never moves by itself.** A list waits for the hand to leave. An act that comes by itself in the place of another one takes no press for 300 ms. What comes under a pointer that stays still takes no shade: nobody pointed at it.
5. **What opens over a text is opaque from its first frame.** Never two texts, one over the other.
6. **One mark turns on a page**: beside what the agent does now, else on the step under way. The others show the same mark, still. It rests when the window is hidden, when it is out of sight, and after 60 s without a hand. The mark of what one has just asked goes on. News that draw the page again wake nothing.
7. **With less motion asked**, nothing travels and nothing turns. What fades does it in 100 ms at most, and a scroll jumps. A sheet still follows the finger, then jumps to its end. The mark of what one waits for goes from full to half, once a second.

| What starts it | What moves | How long |
| --- | --- | --- |
| Press a button, a row, a tab, an answer | It goes one step darker, without a change of size. It lets go when the finger slides off or the page scrolls | At once, back in `--quick`. A row or a fold waits 70 ms under a finger, because a scroll starts there too |
| The pointer comes over it | Its ground. Under a finger nothing hovers | At once, back in `--quick` |
| The focus | Its ring. The page scrolls by what is missing | At once: the keyboard never waits |
| Choose an answer, write a line more, open a file or a fold | Nothing. What changes its kind changes in one frame | At once |
| Enlarge a field | Its top edge rises, its bottom edge and its words stay | `--settle` |
| Send an answer | It goes at once, and the next question rises from its place in the list, 24 to 140 px. The act stays where it is | `--pass` |
| Send a message | The words go from the field to their place in the talk, in their card from the first frame, and the talk goes up with them | `--pass` |
| A message comes | 8 px from below, when one is at the end. Higher up the talk stays, and **Un nouveau message** rises over the field | `--settle` |
| An answer is written | Its words, as they come. No fade for each | At once |
| A step passes | The bead walks along its ring. Its word changes at once | `--pass` |
| A check is given | It is drawn in one stroke, in the place of the mark that turned | `--settle`, once |
| The day changes | What stays glides to its place, what comes rises 8 px, what leaves fades. While the hand is on the list, every row keeps its place | `--settle`, `--leave` |
| A work calls | Its card rises 8 px in a free place. It never covers an act nor takes the focus | `--settle` |
| The merge | The bead walks to the top and closes the ring, then the check is drawn in it | `--pass`, then `--settle` |
| Open a page | It comes from its side, 16 px: right for a work further along, left for the day. A work that was just launched rises 24 px | `--pass` |
| Open a menu, a dialog | 4 px from the edge that it hangs on, 8 px up. On a phone held upright, the whole sheet from the bottom edge | `--settle` |
| Close it | It fades where it stands, a sheet goes back down. The page behind has already answered | `--leave` |
| Stay on a work with a finger | Its menu opens where the work is. Lifting the finger chooses nothing, moving it is a scroll | 450 ms, then `--settle` |
| Drag a sheet | It follows the finger down and its veil clears with it. Upwards it resists. Let go, it goes on at its speed: out past a third or when it is thrown, else back, without a bounce | 96 to 480 ms |
| Close a tab, take a word back | It fades, its neighbours close the space, and **Annuler** stands at the bottom for 6 s | `--leave`, then `--settle` |
| Swipe between works, go back | The page follows the finger, and goes on at its speed when it is let go | 96 to 480 ms |
| The keyboard of a phone comes | The field, the talk and the keyboard travel as one | The time of the system |

## What takes time

Nothing ever looks frozen. Only what was pressed waits, never the page around it, and what was typed is never lost.

| After | What one sees |
| --- | --- |
| 0 ms | The act stays pressed and takes no second press. One that leads to a page says at once what is under way, with its mark: **Lancement…** |
| 300 ms | The others say it now: full again, as wide as before, the mark that turns beside a noun, **Envoi…**. An answer that comes sooner changes nothing |
| 3 s | A line beside the act says what is under way, whether one can leave, and counts the seconds |
| 15 s | The act becomes **Vérifier l’envoi**. It reads the receipt and never sends a second time |

A menu closes at once, and what opened it carries the wait. A button that has only an icon shows the mark in its place. A dialog stays with its act, and **Annuler** becomes **Fermer**.

## On a phone

The interface is the same one, for one thumb, from 360 px. What one touches has 44 px.

- **Upright**, the works in hand are at the bottom, with **Aujourd’hui** always in sight. Over them, the one act of the page. A remark, a word of the Chief or an objection stands under what it speaks of.
- **What opens over the page**, upright, is a sheet on the bottom edge. It leaves with the finger, never with words in its box.
- **Sideways**, two columns, as on a desk.
- **With the keyboard open**, 360 × 456 upright and 780 × 160 sideways, the field and its act both show. The line that says a state never pushes the field.
- **A picture of a computer** keeps its natural size and slides under the finger.
- **The back button** closes the last thing opened, and leaves only from the day.
- **Text up to twice its size**: nothing is cut, nothing goes past the edge.
- Nothing shows on hover only, no key is shown, and neither the editor nor the terminal is offered: the command to run is written.
