# The control cockpit

`fleet control` is your cockpit: a full-screen view of the daemon's `board` snapshot, where you also decide what needs you. The [CLI reference](cli.md#fleet-control---once) lists the main keys, what each tab shows, the terminal requirements and `--once`.

## Inspecting an agent

- Open Threads with `2` and move with `j/k` or the arrow keys. At 100 columns or more, the inspector sits beside the list. `enter` opens it at full width and `esc` returns to the selected row.
- Use `[` and `]` to switch between members of a grouped thread. Read the next actor, the latest timestamped note or tool activity, CI and review, and recent events for that member. The journal keeps a rolling window of observed events.
- Press `a` in the inspector to open the member's first pending question. Press `i` to see all questions in the Inbox.

## Answering in the Inbox

- Press `i` from any cockpit tab. Choose a question and press `enter`. From an open question, `ctrl-t` opens its thread before you start writing.
- Move between options with the arrows or press the shown number (`0` for the tenth). Use Page Up and Page Down to read long questions in either mode. Pick **Write a reply** to enter your own text and press `tab` to return to the choices. A question without options opens directly in text entry.
- Review the reply with `enter` and send it with `y`. Fleet shows the accepted reply, then `esc` returns to the Inbox or the inspector you opened it from. The Inbox shows up to five of the latest replies sent during the current Control session.

## Deciding

- `enter` from Overview, PRs, Loops, Activity or Log opens the You list, in the order question, proposal, unknown effect, blocked pane, trust step. A list the daemon cut ends with `N more not listed`.
- `enter` on a question, a proposal or an unknown effect asks the daemon for the whole item. On a blocked pane it focuses the pane. A trust step shows the command to run once.
- On a question, type an option key or a text and press `enter`. On a proposal, `a` approves and `x` asks a reason, then `w` (wrong), `u` (unneeded), `s` (style) or `o` (other). On an unknown effect, a key settles it.
- Every write shows what it sends and waits for `y`; any other key cancels. The line stays one row: a text or option label longer than 60 characters, or than the width allows, is cut with `…`, and a text shows its length. `v` shows the whole text.
- An approval goes out only once every line of the item has been drawn.

## Switching modes

Once `fleet.toml` has [modes](configuration.md#modes), the header shows `mode <name>` (`mode base` with no mode file), `mode pending restart` while the mode file names a mode the daemon does not run yet, `mode held: <reason>` while a mode fails to load, and `<n> to move` while open sessions still have to move onto the running mode.

- `m` arms a switch to the next mode in name order (the first one from the base config) and shows how many open sessions it would move: `switch to mode <name>: <n> open session(s) move · y confirms, any other key cancels`. With no modes, `m` says `no modes: fleet.toml has no [modes]`.
- `y` sends `mode-set` with the armed name and the mode it was armed under, which the daemon refuses once another mode runs; any other key cancels (`mode switch cancelled`). The reply shows in the footer: `mode <name>: the daemon restarts; open sessions move when idle`, `mode <name> saved: restart the daemon to apply it` without launchd, or `already in mode <name>`.
- `mode-set` is owner-terminal: a `fleet control` run inside a fleet pane gets its refusal as the notice. Run it from your own terminal, or use `fleet mode <name>` there.

## What is refused

- A write from a snapshot older than 10 s: `not sent: the snapshot is N s old; refreshing, confirm again`. The cockpit asks for a snapshot at once and queues nothing, so confirm again when it is fresh.
- An answer to a question that changed since you opened it: the item carries a `seen` token and the daemon compares it. The refusal reads `question <id> changed since you opened it; open it again`.
- An answer to a question from a daemon that has no `seen` token: `this daemon predates fleet control decisions; run fleet-service update`.
- A second call while one is in flight: the key sends nothing. A call with no answer after 15 s says `no answer from the daemon yet; the request is still open` and keeps the slot until its exchange ends.
