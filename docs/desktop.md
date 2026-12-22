# Fleet desktop

Fleet Desktop is organized around three spaces ([ADR 0047](adr/0047-fleet-desktop-centers-on-an-actionable-chief-of-staff-and-three-spaces.md)): **Fleet** (`1`, default home), **Mes PR** (`P`), and **Reviews** (`2`, with legacy alias `4`).

**Fleet** combines the owner's persistent **Chief of Staff** conversation with escalated decisions pinned directly above it as inline `AskUserQuestion`-style cards (`[data-part=ask-decision]`):

- Keycap-numbered clickable options (`1–9`, visually distinct from real counts) with the recommended choice moved first (paired by stable option key with any visual `OptionPreview` renders), marked once with **Recommandé** and its rationale directly beside that option — never preselected and never repeated above the list. Radio inputs handle single choice and checkboxes handle multiple choices (where free text stays **Précision (facultative)**, never satisfies `min`, and exceeding `max` warns explicitly).
- An inline **Autre…** option for single-choice questions that expands an inline textarea only on explicit activation (click, `Enter`/`Space`, or its key), never on arrow navigation.
- Scoped keyboard navigation inside the decision card (`1` on **Fleet**, outside a text field, reaches the question heading, then `1–9` from the heading or options to pick/toggle an option or open **Autre…**, `↑` / `↓` to move between options, `Enter` on an option input to advance or send a single question, and **Revenir à la relecture** when editing one answer from review). A digit also shows the option it picks. `Enter` or `Space` on a control scrolled out of view only shows that control again. Focus stays inside the card across revision checks, conflicts, receipts and **Décision suivante**. Global navigation shortcuts skip inputs, radios, checkboxes, textareas and the decision card. The question heading is the exception: letter shortcuts still work from it.
- Non-actionable escalations (`actionable: false`, such as watchdog or grouped failed-thread escalations) render as a read-only summary card with **En parler au Chief** (**Préparer un brouillon** when sending is unavailable), never opening the editor.
- The single-filled-CTA rule ([ADR 0046](adr/0046-fleet-desktop-owns-a-tailwind-and-shadcn-design-system.md)) holds across the visible column: while an actionable decision card is pinned, its primary button is filled (`variant="default"`) and the conversation's **Envoyer** button steps back to `variant="outline"`.
- **Depuis ton retour** summarizes changes since the previous reading. Expand it for dated facts by subject when available. Only **Lu** acknowledges the displayed interval.

The clock above a decision shows a documented deadline in local time. An overdue deadline is labelled explicitly. A bent arrow identifies the supplied consequence of waiting. A failed submission or conflict stays pinned inline until you review the changes, follow a successor or dismiss it. Pending unconfirmed submissions stay mounted inline even if the question leaves the snapshot.

| Keys | Action |
| --- | --- |
| 1, P, 2 (4) | Fleet, Mes PR, Reviews. From another space, `1` comes back where you were. On Fleet, it moves to the decision or check that waits |
| J, K | Next, previous item |
| 1–9, ↑ ↓, Enter | Pick an option or **Autre…**, move, continue or send inside a decision card |
| /, Escape | Focus the Chief composer, close a dialog or return to **Fleet** |
| H | In **Mes PR**, show the last hour only |
| Enter / Shift+Enter | Send to the Chief, or queue during a reply / insert a newline |
| Ctrl or Command K, ? | Search spaces, decisions, checks, pull requests or observed agents, open help |
| Ctrl or Command with +, -, 0 | Zoom in, zoom out, reset |

Shortcuts stop while a dialog is open. **Raccourcis à une touche**, at the bottom of help, turns off `1`, `P`, `2`, `4`, `J`, `K`, `/`, `H` and `?` on this machine, for owners who dictate. The keys of a decision card, Escape and Ctrl or Command K stay active, and the **Raccourcis** button still opens help. Escape closes one level at a time. Space tabs keep `1`, `P`, `2` (`4`) active and discoverable in help (`?`), search (`Ctrl/⌘ K`), `aria-keyshortcuts` and on hover or keyboard focus (`Touche 1`/`P`/`2`), without showing resting digits beside tab labels that could read as counts. Outside **Fleet**, a dot on its tab signals a decision or a check for the owner. Search also finds these checks. If Fleet only has a summary, the card explains where to inspect it on the target machine.

On wide windows, **Activités observées** sits in the right margin. In a narrower window, use the activity count beside the Chief to inspect blocked, unreadable, missing or failed activity. It counts observations, so the same name can occur twice. On the right, expand the list past the first five rows or choose **Toute la liste**. In any window, press Ctrl or Command K and type an agent or project name. If Fleet cannot identify the exact thread, the result opens **Activités observées** with the name in the search field. Clear the field to see all activities. In replies from the Chief or a mission thread, a thread slug or id written as inline code opens that thread the same way, even when it sleeps. Fleet links only a name that exactly one mission member of the current snapshot carries; code blocks, existing links and unknown or shared names stay plain. Escape returns to the previous task and restores the text selection.

Click a mission worker to open **Discussion** alongside its details. Desktop refreshes every two seconds while the discussion is open. Scroll up or choose **Pause** to hold the text in place. **Messages précédents** loads older messages and **Reprendre** follows the latest reply. The optional owner-only `desktop-agent-stream` combines the task, visible Claude, Codex or Pi transcript text and questions and answers between agents. It matches the working directory and opening Fleet handoff, skips tool payloads and internal reasoning, and indicates missing or partial history. Older hosts offer direct exchanges only. A changed identity, lost access or disconnection removes the discussion.

Write to the selected worker with Enter. Shift+Enter adds a line. The agent can receive a new instruction when asleep. The conversation distinguishes queued, received and answered messages. If acknowledgement is lost, check the receipt before trying the same operation again. No message is sent just by opening an agent.

Each row represents one observed activity. Sleeping threads stay out of the list and its count; a discussion already open with one still follows it. Mission workers, unattached panes and catalogue runs can share a name. Only an unambiguous active thread opens a detailed view. Fleet checks the target, daemon, journal epoch, thread generation and session at selection and on refresh. A pause, disconnection, partial reading or inactive terminal removes the live indicator. Same-name activities within a project show the PR or task when known. A blocked thread can still have an active terminal. On narrower windows, choose **Fil bloqué** in the header to inspect those threads. An empty list cannot confirm that all work has stopped. If available, **Voir les agents bloqués** checks open sessions on demand.

**Mes PR** groups personal PRs by next action with a full 3-pane detail inspector (Description, Commentaires, CI, Fichiers, Démo) and an **En parler à Fleet** button (**Préparer un brouillon** when sending is unavailable) that switches to **Fleet** with a dismissible canonical reference chip (`pr:<repo>#<n>`). The hour filter uses GitHub's last update relative to the snapshot, keeping undated rows visible. GitHub returns up to the oldest 50 requested reviews before organization and parsing filters. Even a zero in this sample cannot prove an empty queue.

**Reviews** holds the PRs of colleagues. It groups incoming requests, watcher observations and stored attempts by repository and number, and offers **En parler à Fleet** (`review:<repo>#<n>`), labelled **Préparer un brouillon** when sending is unavailable. The wide inspector retains the selected repository and number across refreshes. If the review disappears, the inspector reports its absence until you choose another review or it returns. **À vérifier** lists the PRs whose possible current revision has a Slack incident, a failure or an unknown order, and names the cause. The others are under **Suivies par Fleet**. Anything missing from the reading is told once at the top. A new head keeps old approvals in the history. An agent's exit and a native report never prove publication. An approval belongs only to the head that passed the daemon's GitHub verification and publication gate. Other outcomes remain reported. Slack publication and reaction delivery are separate. A local request may have no Slack destination. Native retries update one row per head with a counter and latest note. Earlier notes cannot be reconstructed. Older retained request rows remain available with **Charger les anciens essais**. Attempts on an older revision stay in the row, under **Essais précédents**. When GitHub is unreachable the last known reading is dated.

## Run

The macOS application requires macOS 13.3 or later. On Linux the window uses the system WebKitGTK. Ctrl and the mouse wheel also change the zoom, in steps of 20 percent. The zoom returns to 100 percent when the window closes. Zoom is the only permission granted to the window.

Typing in search uses the current snapshot. If multiple access summaries share a project name and the host supports **Accès par dépôt**, selecting the shared entry requests the read-only list. Choose a repository there by its configuration rank. No name selects a repository. Search opens no conversation draft and changes nothing in local storage. Pull requests lead to their line in **Mes PR** or **Reviews**, decisions to the pinned card in **Fleet**, unidentified checks to **Section À vérifier**, and observed agents to their revalidated local detail or to **Activités observées**. The list comes from the snapshot frozen when search opened, and every selection is revalidated against the latest snapshot: a missing, replaced or reordered entry never substitutes a neighbour and announces **Absent du dernier relevé** (or the changed-activity notice for an agent detail). Closing search or agent detail with `Escape` or **Fermer** restores the opener's focus, including native text fields with their draft, text selection and scroll anchor. Reaching **Fleet** through search leaves an unconfirmed message as **Envoi à vérifier** until you choose **Vérifier l’envoi** or press `1`.

The window uses React and TypeScript. Vite compiles the TSX and embeds the resulting assets through Tauri. Use Node 24, npm and stable Rust. On macOS install the Xcode command line tools. On Linux use a graphical session with WebKitGTK 4.1, GTK 3 and their development files. The [desktop CI job](../.github/workflows/desktop.yml) lists the Ubuntu packages. The desktop has its own Cargo workspace and lockfile, leaving the Fleet CLI build independent of the windowing stack.

The adopted direction for the interface is a Fleet design system on Tailwind CSS v4 and shadcn/ui with Base UI. [ADR 0046](adr/0046-fleet-desktop-owns-a-tailwind-and-shadcn-design-system.md) records the choice and its rules. Colour tokens and layer order live in `app/desktop/src/style.css`. Sizes use `rem`. The same file sets plain text such as titles, sentences and details. Components say the rest with utility classes.

Each space or dialog step has at most one filled button: its main action. A red filled button only confirms something destructive. Orange marks a choice that waits for you. Warnings, failures and successes carry an icon and words as well as a colour. Keyboard focus uses the text colour. Components live in `src/components/`. `npm run build` writes the licences of the bundled packages to `dist/licenses.md`, with the notices of shadcn/ui and Tailwind CSS. The header and the footer of a dialog stay in place. With a large text in a narrow window, the whole dialog scrolls to its footer. In a dialog, the second click of a double click never sends what has just appeared.

From the repo root, start with the synthetic demo.

```sh
cd app/desktop
npm ci
npm run demo
```

Leave **Ce poste** selected. The synthetic peer serves 1,200 events, eight decisions on five projects, 30 agents and two different PRs numbered 42. Open an older event, switch spaces and come back. Press Enter in the launching terminal. Wait for **Connexion interrompue** and verify that the dated reading remains. Press Enter again. After refresh, an external answer advances the question. Select **47 événements plus récents** to reveal the new results. Close the window to end the demo. This uses a temporary socket and does not start real workers.

To open a packaged Linux window against the same simulated daemon, build the package, extract it and pass the binary to the demo.

```sh
npm run package
D=$(mktemp -d)
ar p src-tauri/target/release/bundle/deb/*.deb data.tar.gz | tar xzf - -C "$D"
node tests/demo.mjs --app "$D/usr/bin/fleet-desktop"
```

To read a real daemon, run the following from the same directory.

```sh
npm run desktop
```

- **Ce poste** connects to the local Unix socket. A nonempty `FLEET_SOCKET` wins, then `FLEET_DATA_DIR/fleet.sock`, then `~/Library/Application Support/fleet/fleet.sock`. The current Fleet daemon needs macOS for its peer identity check. A Linux client can use the demo locally and read the real daemon on the Mac.
- **macbook-work** explicitly selects the SSH host alias. The OS SSH client must already know the host and be able to connect without a prompt. The remote shell needs the system `/usr/bin/nc -U` and access to the Fleet socket. Socket overrides are resolved in the remote noninteractive environment. No socket is published over TCP, no remote installation is needed, and switching hosts clears the displayed snapshot.
- **Actualiser** tries again immediately and resets the retry delay. While the window is visible, a normal read repeats five seconds after completion. Hiding it pauses automatic reads. Returning triggers an immediate read unless polling stopped after a refusal or incompatible reply. A lost connection backs off to 10, 20 and then 30 seconds. When the daemon answers but cannot provide the snapshot, the first retry comes after one second and the delay doubles up to 30 seconds. Switching between those two failures restarts the delay for the new condition. Refusal or incompatible discovery clears the view and stops retries until the user acts. A lost connection preserves the previous snapshot in memory with its date. Closing the window discards it. A paused daemon remains readable.

For a text-only check, run `npm run probe -- local` or `npm run probe -- macbook-work`. The probe prints a timestamp, pause status and counts. It exits unsuccessfully on connection or protocol failure. It does not print question, repository or thread text. Neither target falls back to the other.

### Compare a PR on desktop

Every pull request runs the visual comparison, including changes confined to the daemon.
From a clean checkout of the PR head with its base available, run the following in `app/desktop`.

```sh
npm ci --no-fund --no-audit
npx playwright install --only-shell chromium
node --test tests/visual/pixels.test.mjs tests/config.test.mjs
node tests/visual.mjs --base "$(git merge-base origin/main HEAD)" --head "$(git rev-parse HEAD)" --out "$(mktemp -d)"
```

For a stacked PR use its target branch in place of `origin/main`. The output directory must be empty.
The runner builds both commits in separate temporary directories with their own lockfiles.
The head's test rig renders both builds with the same synthetic snapshot, clock, fonts and browser.
It identifies each layout by the exact labels and order in the Espaces navigation. The five-space
layout and the three-space layout each declare their own spaces and tasks. A partial or reordered
navigation fails. The commits and build directories must be distinct.

At 1280 × 800, 1440 × 900 and 1920 × 1080 in each system theme, the runner renders the base
twice. Every channel must match. When the navigation changes it repeats the candidate too.
It captures search and help at the full viewport size and records their bounds separately in
`manifest.geometry`. This lets a reviewer distinguish a moved dialog from a changed window size.
The geometry data is diagnostic. There is no automatic tolerance for a changed pixel.

The workflow uploads `desktop-visual-<head SHA>` even on failure. Match files by width, theme
and role, for example `1280-light-personal-pr.png`. A numeric suffix marks another scroll position.
Inspect `manifest.json`, the `base` and `head` folders and the highlighted pixels in `base-vs-head`.

- With the same navigation, a missing frame, different size or change of one level on one channel
  fails the check. The original historical tree-specific comparisons are confined to five-space
  builds. No new exception is keyed to a commit.
- The five-to-three transition compares Mes PR, Reviews, help, search, option comparison, zoom
  and the five PR detail tasks. The former Avec Fleet space and the current conversation inside
  Fleet have different scroll contexts. Review them as a replacement alongside the new Fleet
  home. The manifest maps every retired and added role and lists the shared scenes that changed.
- Rendering errors, missing evidence and unstable repeats fail with exit 1. A complete transition
  exits 2 and keeps the job red pending human review, even if all shared scenes match. Compare
  the new scenes side by side with their predecessors and document the intended differences
  before adopting a reviewed reference. The runner has no self-approval flag. A repeated capture
  establishes only that rendering is stable.

### Desktop controls and interaction checks

At the default text size, the type scale uses 12 px metadata, 13 px labels and controls,
14 px for important limits and actors, 14–15 px for options, 16 px for conversation messages,
19 px for decision questions and 20 px for page headings. Short windows reduce vertical padding. The shared
button and native field use an 8 px radius, a 20 px line and a 32 px single-line height.
Icon buttons reserve 32 px with a 16 px glyph. Controls wrap before their labels overlap.
Use the quiet surface for rails and secondary panels, raised surfaces for actionable rows,
and hairlines for section boundaries. The decision panel uses an 18 px radius, choices 12 px
and the composer 20 px. The light and dark values live together in `src/style.css`.

| Component | Interaction to preserve |
| --- | --- |
| Buttons and fields | Use one primary action per surface. Keep busy controls in place. Explain a disabled send alongside the editable draft. A reconnect keeps the draft intact. |
| Decision rows | Keep the question above the choices. Show the recommendation and its reason once beside the matching option. Hover, press, check and keyboard focus have separate cues. Numbers and arrows select by key. A selection leaves Continuer in place. |
| Decision and profile pickers | The trigger identifies the current choice. Use arrows, Home and End inside the native scrolling list. Escape closes and restores focus. A stored profile that no longer matches needs an explicit choice. |
| Status and disclosure | State the reason in text. Keep the compact summary readable before expanding supporting evidence. Reading a summary never answers a question. |
| Search and dialogs | Keep the selected result clear of the search field. Only the body scrolls when the controls fit. In short windows the entire dialog can scroll instead. Escape restores the opener when present. |
| PR and review panes | Use the active row and its accessible current state to locate the detail. Open a row by keyboard to read the full repository. Let the detail header grow with long names and larger text. |
| Transcript and composer | Follow live replies only from the bottom. Preserve the reader’s place when earlier content arrives. Keep the editor focus on its surrounding surface. Use system scrollbars and respect forced colors. |

To capture the component states locally in both themes, run these commands from `app/desktop`.
The gallery uses synthetic data and stays outside the application bundle.

```sh
npm run build
OUT=$(mktemp -d)
FLEET_STATE_GALLERY=1 npx --no-install playwright test tests/states.spec.ts --output="$OUT"
find "$OUT" -name etats.html
```

The approved desktop prototype is stored as `tests/visual/Fleet-Desktop.html.gz` outside the application.
Its SHA-256 is checked after decompression. Use its composition and measurements for redesigned views.
The semantic colours, explicit action variants, neutral focus and system themes follow
[ADR 0046](adr/0046-fleet-desktop-owns-a-tailwind-and-shadcn-design-system.md).
Include the design system assessment in the PR even when no component changes.
Record native WebKit checks separately from Chromium and use the macOS job for the real daemon.

## Transport and scope

The Tauri window passes a two-value target and typed requests to Rust. The Rust client resolves the socket or starts SSH with a fixed command. It negotiates hello and status once per connection. Snapshot, feed, review history and proof file reads can reuse a connection idle for less than 20 seconds. If a reused connection is lost, the client can reconnect once. The entire read, including reconnection, has a deadline of 25 seconds for snapshots, feed and review history or 210 seconds for proof files. Refusals are final. Other operations use fresh connections. This covers SSH setup and two caller scans of up to seven seconds each. The protocol limits each outgoing request to one MiB excluding the line feed. Incoming boards may be larger. A separate 16 MiB client limit per reply bounds memory use. A larger reply keeps the last snapshot on screen and shows **Relevé trop volumineux**. Use `fleet topo` for that board.

1. `hello` must advertise protocol 1 and the expected access classes for `status` and `board`. A missing method or unknown protocol stops the read.
2. `status` supplies the process ID and pause status. The native adapter requires the same daemon PID on the board and uses the board's later pause state.
3. The selected operation uses the daemon's existing caller verification. The local process or the remote socket peer must be accepted by the daemon. A successful read establishes permission for this operation only. No Fleet session is asserted. The client never tests permission by attempting a write.

The [protocol](protocol.md) lists three optional internal reads. A desktop window requires all three with access class `any`. The same owner or open-session gate as `board` runs for each. If a capability disappears at negotiation, the window clears the feed and shows the limited L0 board. Refusal or incompatible replies after negotiation stop the read. No fallback after denial.

The five additional [owner operations](protocol.md) require the entire set advertised as `owner-terminal`. Without it the client keeps the L1 preview. Each connection is classified separately, including the remote nc process. A private refusal clears the private view and leaves the independently authorized L1 board polling in read-only mode. Switch sources or restart the app to retry. A refusal of the board itself still stops polling. Only enable remote use on an owner-verified Mac.

### Projection v1

- `desktop-snapshot` returns only the board fields Desktop uses, plus `daemon.pid` and `daemon.startedAt`, the first journal and review pages, mission membership and omission counts. Use `board` for the full snapshot. Pass the previous cursor and up to 300 thread ids to refresh historical mission links. The journal watermark covers the SQLite read transaction. Panes, watchers and the PR slot were observed separately. Check their own timestamps and stale flags. The window uses one shared snapshot across spaces.
- `desktop-feed` accepts an optional cursor (`epoch`, `seq`, `witness`), a limit (default 50, maximum 100) and at most one exclusive bound, `before` or `after`. Bounds require a cursor. Events are ascending. The older direction reads the closest preceding page. Forward recovery starts at the first retained unread row. If retention has overtaken the window, the client replaces it at the retained boundary with an expiry notice. A truncated journal shows no exact newer count. The UI reverses one page at a time and keeps up to 200 events visible. Reach the bottom or use **Afficher la suite**. Updates for a mission within each interval of ten journal sequence numbers share a summary, including interleaved updates. Open the summary for individual observations. For live members the CLI work identity takes precedence over historical links. The active board can cover fewer tickets than the journal. Newer pages wait for explicit reveal. A failed page leaves the previous window in place.
- A changed epoch, a cursor ahead of the journal or a mismatched fingerprint at the previous head causes a visible reset. The witness hashes immutable journal fields. A backup with a byte-identical boundary can still differ earlier in history. A pruned prefix has an explicit retention boundary. Journal sequence identifies a row within its epoch. Identical messages from separate writes remain distinct. A deleted thread keeps its original id and an incomplete label. A reusable slug or session never supplies identity.
- `desktop-reviews` returns retained attempts in descending observation time and id order with a total and an exclusive continuation key (`epoch`, `at`, `id`). Same page limits as the journal. This extends the recent board window without changing its cutoffs. External watchers provide their current observations only. State transitions do not date a push. When an undated observation differs from the dated revision, both are shown with unknown ordering. Each approval belongs only to its own SHA. The expanded detail includes all loaded attempts for each displayed revision, with its full SHA. While older pages remain, the top of the space says the history is partial. An earlier approval on the same revision can still be on an unloaded page. Native launch counts include a running or successful attempt. While Reviews is visible, the client refreshes one loaded archive page per snapshot in rotation. A changed continuation invalidates its suffix so no page gets skipped.

## Conversation and return

**Mettre en file** saves your next instructions on this device while the Chief is replying. Open a row to read it or use its cross to remove it before dispatch. Fleet sends the messages in order, one per completed reply, even while you read **Mes PR** or **Reviews**. A queued message keeps its profile, reference and attachment paths. The current turn continues uninterrupted. The Chief sees the instruction only when its turn starts.

The queue belongs to the selected host and database epoch. After reopening Desktop, read the queue and choose **Reprendre**. A changed conversation, an interrupted turn or a changed profile pauses delivery. If a receipt is missing, **Vérifier l’envoi** checks the original operation without resending it. Leaving verification cannot cancel an action already accepted by the daemon. Direct messages to individual agents use their existing daemon inbox.

If the local record is unreadable or the receipt does not match, check the conversation first. The message may already have arrived. After verification, **Oublier le suivi local** asks for confirmation before removing only that local tracking record. It keeps the draft and history, sends nothing and leaves queued messages paused.

Desktop text fields disable spelling checks and automatic correction. System-wide keyboard settings are unchanged.

**Fleet** hosts the single persistent conversation with the Chief of Staff. When sending is available, press `Enter` to send and `Shift+Enter` to insert a newline. While a turn is running, Fleet streams thinking blocks, live tool execution steps (`$ fleet …`, running/done/error) and partial Markdown reply text into the conversation; once complete, the steps fold into a collapsible disclosure (**Étapes**) above the final answer. Messages scroll with the page and the composer stays in reach at the bottom of the window. A new answer is followed only from the end of the conversation. Scrolling up pauses following while an answer or tool step grows. Select **Dernier message** or return to the bottom to resume.

Only the last three exchanges stay expanded. Earlier ones fold to one line with the owner's question and the start of the reply. Click the line to expand it. A new answer keeps the passage nearest the middle of the view in place while the oldest open exchange folds.

**Effacer l’affichage**, or `/clear` sent from the composer, hides every settled turn on this device only. The Chief keeps its context and **Afficher l’historique** brings the turns back. The marker lives in local storage per source, instance and conversation, and a storage failure keeps it for the session. When the daemon offers the owner-only `desktop-fresh`, **Nouvelle conversation…** asks for confirmation, then starts the Chief's context after the latest turn, like `fleet fresh`, and hides the earlier turns. It is refused while a turn is running or the fleet is paused. Earlier turns stay stored and readable.

Hover or focus a PR or Linear reference for a preview. Standalone GitHub PR and Linear URLs appear as cards. Fleet uses the current snapshot and the link itself. Previewing a link makes no network request. Click or press Enter to open an HTTPS destination in the system browser. HTML and remote images stay inert. GitHub task checkboxes show the recorded state and cannot edit GitHub.

Use `owner/repo#42` for an explicit PR. A repository heading can supply the owner and repository for a list of short references. Without context Fleet only links a number when the snapshot identifies one repository. A matching Linear ticket supplies its workspace URL and title. Otherwise only `PRD`, `ENG` and team prefixes confirmed by the snapshot use the Linear issue shortcut. Ambiguous references remain text.

The selected daemon supplies [`github.orgs`](configuration.md) as `desktop.githubOrgs`. For example, `orgs = ["ForestAdmin"]` under `[github]` scopes automatic GitHub work and the Desktop PR and review views on the work machine. The setting follows the daemon, including connections through **Ce poste**. Previously recorded messages remain readable. The client leaves references to other GitHub owners as text. Deploy the matching daemon and client together to enforce both parts.

**Sending a Chief message** starts the selected Claude, Codex or Pi profile with its configured tools and host permissions. Fleet checks the owner, the profile identity and the pending turn. These checks cover Fleet operations. Fleet does not isolate the provider process or its descendants from the rest of the host. Review the selected profile before sending sensitive content.

The picker may ask you to confirm a stored profile again after the update. Select the intended profile and send your draft explicitly. A missing Chief, an unknown profile, an incomplete identity or a paused daemon prevents a new send. Older daemons may still report that isolation is unverified. Drafts, history and existing receipts remain available. Fleet never silently redirects a message to another profile or into advice.

The desktop snapshot, conversation and profile list expose `messageCapability` version 2. When known, `profileIdentity` contains the ID, effective provider, model and opaque fingerprint. An inline default uses `@default`. A named default keeps its configured ID. Missing or incompatible capability data blocks new messages and attachment staging while retaining authorized reads. The daemon rejects ineligible sends with `invalid` before recording a turn.

A retry in the same epoch must match the operation, conversation, previous sequence, message and, for a bound turn, the original profile ID and fingerprint. An exact match returns the receipt even after pause, restart or profile removal. If the profile has changed, use `desktop-operation` to check the original receipt. Historical v92 turns retain `profileIdentity: null` and their original retry rules. Explicit `desktop-advice` remains a separate operation. See [ADR 0047](adr/0047-fleet-desktop-centers-on-an-actionable-chief-of-staff-and-three-spaces.md).

**Rollback.** Schema v93 stores the identity with the turn. Keep a v93-compatible daemon when rolling back the UI. A v92 daemon refuses the upgraded database. To rehearse a daemon rollback, restore the pre-migration v92 backup in a separate data directory. Reconcile all operations recorded since that backup before any cutover.

**Depuis ton retour** separates decision changes and mission updates. The daemon groups dated facts by subject and flags failed work. An accepted relaunch records an attempt. Its outcome remains unverified. Missing actors, return conditions and gaps in retained history are explicit. Older summaries stay under **Reprises précédentes**.

The window displays up to 20 facts at a time. If more remain, open the detail before selecting **Lu**. This acknowledges only the displayed page and loads the next one. Scrolling, typing, focus and refresh leave the bookmark alone. Legacy clients or daemons use the summary for the whole interval and acknowledge that interval in one step. The wire space remains `feed` for compatibility.

### Watches and silence

**Ce que je suis pour toi** in Fleet shows existing watches, verification times and a stop control. The three-space window has no form to create a mission watch. Each watch reads the local thread record. Stopping asks for confirmation and leaves the mission running. The detail distinguishes a missing thread from a failed one and keeps the last healthy check visible. During an outage the entire view is dated and stale. The limit is 100 watches, including completed watches until dismissed.

The collapsed summary names each doubt in its own words. **Suivi à vérifier** covers a missing or failed thread and a review follow-up that needs inspection, a decision, conflict resolution or a destination check. It also covers stalled, unavailable, uncertain and unrecognized follow-up states. **Envoi d’alerte à vérifier** means Fleet reserved a deadline alert without proof of delivery. It is never shown as sent, never resent from here and never counted as a decision. When the connection drops, an active line says it is the last state received.

Use **Ctrl/⌘ K** and search for **alertes** or **silence** from any space while the conversation is available. **Réglage des alertes** opens the section even without an existing watch. The panel also offers **Aller au réglage des alertes** when it lists follow-ups. Both routes focus **Alertes** and leave the checkbox unchanged. Escape closes the panel and returns focus to its summary. The panel stays visible when coordinated silence is active.

**Reminders cannot be postponed.** The window offers no snooze because the daemon has no durable contract for one. `desktop_watches` and `desktop_alerts` store no wake time, reason, revocation or risk generation, and `Change` accepts only `policy`, `stop` and `start`. A postponement kept in the window would be lost on restart or could hide a new risk. Stopping a watch remains the explicit way out, and the mission keeps running. Revisit this once the daemon can persist a wake time, wake on any new risk and revoke the postponement.

The window itself sends no ordinary notifications. **Silence coordonné** is off for existing installations. Update the Herdr mod first, since an older mod can still send its own alerts. Verify the local notification route before enabling the policy. The daemon and updated mod suppress ordinary questions, reminders, proposals, trust requests, hidden-count increases, PR changes, thread events, recaps and progress. Existing cards can still update. Budget, spend, unknown effects, routine incidents, failed review and stopped autofix escalations, daemon health, direct replies and teammate review delivery keep their routes. Suppressed digest items stay pending. Turning the policy off can release still-eligible items. The mod remembers changes already seen.

A registered watch can carry a deadline, its source and a useful action. Deadline alerts require coordinated silence. With this setting off, a dated watch still tracks completion and shows **Échéance sans alerte** in the collapsed summary through the deadline. The expanded watch explains the **Alertes** setting. After the deadline the window shows **Échéance dépassée** on an active watch unless it has delivery evidence. An unconfirmed alert is not such evidence. The latest daemon snapshot or watch check determines expiry. A blocked watched thread within the last hour through the deadline qualifies. The daemon reserves one alert per conversation and deadline and uses the existing local Herdr or native route, including while paused. A definite refusal or a notifier that could not start can retry. An ambiguous delivery remains unconfirmed across restarts. A response from the model alone never registers a watch.

### Rehearse R05 and R06

1. In the synthetic conversation leave a draft, switch to **Mes PR** and return to **Fleet**. Check the original draft and the archived summary.
2. Use the synthetic watches in `tests/tracking.spec.ts` to check the dated state during an outage, cancellation of a stop, confirmed stop and an uncertain alert past its deadline. The fixtures send no external notification.
3. On macOS, build the test binaries and run `node tests/restart.mjs` from `app/desktop`. This uses a real isolated daemon and a fake chief. The Rust `interruptions` and `slack` tests exercise delivery using test doubles and a controlled clock. The browser flows exercise lost acknowledgements and source changes.

## Decisions

Both `desktop-decision` and `desktop-answer` must advertise owner-terminal access. The window negotiates this pair separately from conversation support. A private refusal disables both on this connection. The owner can still read any separately authorized L1 views. A paused daemon allows reads and existing receipt checks. It rejects new commits.

**Toutes les demandes** lists every unknown effect, open question and pending proposal, including those past the board's summary limits. It needs [`desktop-attention`](protocol.md#owner-queue) advertised as `owner-terminal`, negotiated apart from conversations and decisions. Without it the window keeps its summaries and terminal guidance. The list is read when you open it, continue it, reload it or select an entry, never by the regular polling.

An entry opens its editor only if the daemon says every linked question can be answered here and the editor then reads the same revision. Any other entry shows its ids and the `fleet context` command to run on the host. The list never approves, settles or sends. Blocked agents and access requests stay apart as a partial summary with their own guidance, or with a link to **Agents bloqués** and **Accès par dépôt** where the daemon offers them.

The list is kept in memory only. A refusal, a lost or failed board read, a daemon restart or another source erases it. If an entry changed, or two minutes have passed since the first page, the window says so and waits for **Recharger la liste**. It opens neither a neighbour nor a successor. Drafts and receipts are not affected.

**Accès par dépôt** lists the configured repositories Claude Code does not trust yet on the selected source. It needs [`desktop-access`](protocol.md#access-checks) advertised as `owner-terminal` and works without `desktop-attention`. The button stays available when the summary is empty. The files are checked when you open the list, continue it, reload it or select a repository, never by the regular polling.

Each row gives the project, the repository's rank in its configuration and a short reference, never a path. An entry shows the `fleet config show` command that identifies the repository on the host. The window approves nothing. Trust itself is given in Claude Code. What could not be verified is counted apart and never shown as trusted. A busy or slow check keeps the dated list already shown. Anything else that breaks the reading erases it, as for the queue, and waits for **Vérifier à nouveau**.

Choose **Vérifier les blocages** or **Vérifications → Agents bloqués** to read the open sessions observed as blocked. Two sessions can belong to the same agent. It needs [`desktop-blockages`](protocol.md#blocked-agents) advertised as `owner-terminal` and works without the other two lists. Sessions are checked when you open the list, continue it or select **Relever à nouveau**, never by the regular polling.

Each row gives the agent, its rank among open sessions of the same name, when its session opened, when it was seen and a short reference. Under hc it reads **Bloqué ou en erreur**, because hc reports both the same way. The list tells neither how long an agent has been blocked nor what it waits for, so a row offers no action. Open the agent on the host to find out.

Sessions whose state could not be established are counted apart with the reason, such as a trust dialog or a late reply. **Aucun agent bloqué vu** appears only when every open session was read. The time of each check stays on its rows, and the counts are separate from those of the home summary.

When the daemon offers both checks, the header groups them under **Vérifications**. Opening this menu reads nothing. With a single one, its button stays in the header. The summary and **Toutes les demandes** link to the same lists.

[Linking questions](cli.md#linked-questions) keeps each question's owner and opening. A new Herdr card redirects grouped choices to Desktop. A previously open simple card or another client can still resolve an independent choice. This invalidates the batch. The daemon refuses a partial legacy answer for a grouped multiple selection.

For a [visual choice](cli.md#linked-questions), Desktop compares two static PNGs at the same
scale. Enlarge either to inspect it without selecting an answer. Missing images, mismatched
keys or a failed digest or decode leave the text choices available. The project list never
receives the images. Local drafts keep option keys and digests only. An image change requires
a new review. The inspector uses the existing surface and divider tokens. Project selection
and focus use neutral colours. Only a pending choice uses the attention token. The zoom uses
the shared Base UI dialog and returns focus to the preview.

The editor loads a revision for the ordered questions and their current openings, choices and recommendations. Drafts are local to the target, database epoch and decision. Closing the editor sends nothing. Desktop compares each answer with the drafts saved for the individual questions and up to ten explicitly linked predecessors, including the last invalidated group. The latest compatible edit wins for each question, including an explicit clear. Ties go to the current draft. Opening a draft or changing steps does not count as an edit. Transfers require unchanged question tokens and selection rules and a fresh review. A changed or incompatible choice is shown for reference.

Only the question scrolls. The title, the step and the next action stay in place, and a click beside the dialog closes nothing. **Recommandé** marks the advised option. With an option chosen the text is **Précision (facultative)**. **Répondre autrement** drops the option and turns the same text into **Autre réponse**. The review names each text before sending. After a change the dialog compares the questions by id and marks each one **Ajoutée**, **Retirée**, **Modifiée** with both versions, **Répondue ailleurs** with the recorded answer, or **Inchangée**.

If local storage fills up, the editor warns you and keeps edits in memory for the current target and journal epoch. They survive a cursor reset on that database. Closing the window, changing target or database, losing the desktop projection or a refusal of board access can discard them. Clearing drafts removes these copies as well. Desktop suspends sending if it cannot save the operation id.

Each submit uses a new operation id with the reviewed revision. The daemon checks the whole ordered set before writing. It commits the answers, journal, receipt and per-thread deliveries in one transaction. Duplicate operations with identical contents return the saved receipt with current delivery status. A different payload under that id is refused. A stale revision returns `state=conflict` with the current facts. If the reply was lost, **Vérifier l’envoi** reads the operation without submitting it again.

Each recipient gets only its own answers, complete and in order. The limits are 4,096 characters per rendered answer and 7,800 UTF-16 units or 30 KiB per recipient, including framing. Reduce long notes if delivery would exceed a limit. A receipt distinguishes transmission, pending work (including failed threads or disabled wakes) and an unreachable recipient. A terminal write interrupted before acknowledgement may repeat after recovery. Receipt replay itself never triggers delivery.

### Rehearse R07 and R08

1. Run the synthetic demo. Answer two MCP questions, choose **Plus tard**, then **En parler** and **Répondre**. Change the first answer from the review screen. Submit once and check both recipient names.
2. Restart the demo for each conflict. Before submission type `replace`, `outside` or `withdraw` in the launching terminal. Check the changed definition, external answer or withdrawal. Reopen surviving choices from the Fil. Only matching answers carry over.
3. For real storage and worker doubles run `cargo test --locked --test thread_questions --test thread_wake -- r07 r08`. Browser tests additionally reload the document, repeat the submit click and lose an acknowledgement. The demo peer resets on restart.

## Following agents and work in Fleet

In the three-space layout (**Fleet**, **Mes PR**, **Reviews**), **Activités observées** (right margin on wide windows) and `Ctrl/Cmd+K` → **Activités observées** (at all window sizes) replace the retired **Fil** and **Flotte** tabs for inspecting agent activity. They remain strictly read-only and do not reintroduce private messages or advice routes.

Agents [report their phase and dependencies](cli.md#fleet-activity---json-report). Opening an unambiguous thread's local detail separates the board reading date, observed terminal state, agent-declared phase and dependencies, and that thread's own latest verified result (**Succès observé** when completion time is absent, with revision and source). A mission family's result is never attributed to an individual worker, and future or inconsistent timestamps are flagged as unverified.

The subsections below document legacy **Fil**, **Flotte** and **Avec Fleet** surfaces retained only for historical reference and daemon contracts; they are not mounted as daily tabs in the three-space window.

### Legacy Fil activity overview

To inspect a synthetic mission in the native window, build the desktop demo and run
`node tests/demo.mjs --missions` from `app/desktop`.

With a current reading, a complete live roster and no outstanding intervention, **Missions en cours** shows active
missions above the journal. **Masquer la liste** leaves the selected mission open. The selection
follows its mission when a result changes the order. A daemon without the activity projection
keeps the previous feed.

**Code**, **Tests** and **Review** can appear together. The minutes show how long it has been
since a successful check, measured at the time of the reading. Working missions with the oldest
successes come first, followed by those without a known time. Missions whose agents are all
waiting appear separately. A failure under correction keeps the last success visible.
**Succès observé** means Fleet knows when it first saw the result but lacks a completion time.
Check the revision before relying on an earlier result.

### Mission advice

**Demander conseil à Fleet** asks what is blocking this mission and what to do next.
The request uses the mission conversation and leaves your unsent text alone. Fleet supplies
the provider with tasks, steps, reported dependencies and results for active workers.
You can read the reply in Fil or reopen the conversation in **Avec Fleet**.
With older daemons, **En parler avec Fleet** opens the conversation directly.

If Fleet suggests coordinating work, read the instruction, expected effect and recipients.
You can ask again without approving. When approval is disabled, advice remains available.
**Approuver la recommandation** shares that instruction with the mission lead and named
workers. This is a regular coordination message, visible wherever Fleet exposes worker
instructions. It grants no additional permission to publish, send Slack messages or start a plan.
**En file** confirms queueing only. **Indisponible** identifies a worker who left the mission.
If the connection drops, **Vérifier le reçu** checks the original operation. If that
check returns before the request arrives, **Réessayer la même demande** reuses its ID.
While Fleet is paused you can check receipts. A changed proposal requires a fresh decision.

## Private messages in Flotte

Choose **Écrire** on a mission in Fil or **Fil privé** on an agent in Flotte. Check the
mission and agent above the composer. Each destination has its own draft.
Use **Échanges privés** in Flotte to reopen a finished thread.
The timeline labels activity separately from direct replies. A queue entry
means Fleet has accepted the message. **Reçu** means the recipient has read
it. **Répondu** means the recipient has sent a reply to this message.
A reply alone does not verify a result. Use **Activité précédente** to read
older events for this worker, including declared waits, as far back as the
journal retains them. **Messages précédents** loads older private exchanges.

After a lost acknowledgement, check the receipt before retrying. The retry
uses the original operation. A replacement with the same name does not get
the draft. Disable the send method while retaining the private history method
to keep prior exchanges readable.

## Missions and plans

In **Avec Fleet** (2), open **Confier ou retrouver une mission**. This section requires both private mission methods. A daemon without them keeps its earlier features. [Set up Linear](linear.md#set-it-up) on the selected daemon. Use a mapped live team and an issue assigned to the connected Linear user in an unstarted state. Enter the identifier or an issue URL on linear.app. The daemon looks it up through its configured Linear endpoint. Both forms share the same issue UUID. Work already underway when imported is shown as existing work. When a message in the general conversation names an identifier such as `ENG-42` or an issue URL on linear.app, **Importer ENG-42** appears under it. Nothing is imported while typing or pasting. The click opens the missions panel with the ticket and keeps the message as a draft. Sending the message stays possible. With an operation still to check, the ticket only fills the field.

**Partir d’une idée** opens a local draft. Start with the problem. Fleet suggests a title from its first sentence and selects the destination if there is only one. Verify the team, project and initial state. Check the title, problem, success criteria and scope before selecting **Créer le ticket**. Cancel to keep editing. If storage is full, stay in the current space with the draft open. Desktop needs room to save the operation before sending.

After a lost reply use **Vérifier le résultat**. If the operation is absent, retry that same operation explicitly. The next successful assignment poll can match a reserved creation by UUID. Use **Vérifier dans Linear** to check directly. Abandoning asks for confirmation, stops the agents at work and withdraws the pending start decision. Abandoning a reservation prevents any later start, even if the issue was created after a timeout. A negative observation can be temporary. Any confirmed retry uses the same content and reserved UUID. Fleet never retries creation in the background. A definite first rejection keeps the editable idea. A duplicate, a rate limit or another failed attempt after an uncertain creation still needs reconciliation. Assignment and lifecycle reads refresh the Linear status without invalidating the plan under review.

The Linear start decision and plan approval are separate. Ask for the plan after intake accepts the work. The planning agent sees ticket context and prior feedback without inspecting the repository. Read the result, scope, risks, checks and unknowns, then expand **Plan complet**. Once approved, the plan folds under the agents and pull requests it started. **Modifier** requests another version and invalidates the previous proposal. Only the displayed version can be approved. A changed ticket or destination requires fresh review. Follow the [admission and pause rules](linear.md#desktop-missions). Check agents, queued work, decisions and linked PRs separately.

### Rehearse R09 and R10

Use the isolated demo. Open the idea form, complete it, cancel at review and reopen it. Verify the fields, then confirm. The browser test also drops the reply and reloads the application. Check the operation, then check Linear and verify that there was one creation. Open ENG-42, change the scope and inspect the new plan. Check that the old approval cannot start work. Approve the current version and compare the blocked worker with verification activity. Pause, resume and confirm abandonment. Run the daemon integration tests with simulated Linear, planning responses and workspaces via `cargo test --locked --test linear` from the repository root.

## PR results

Select a row in **Mes PR** to read its GitHub description and revision.
**Commentaires** counts general comments and review threads separately.
A thread counts once, regardless of replies. Open, resolved and unknown
statuses describe the threads received. A partial reading can omit threads,
comments or parts of their text. **CI** reports GitHub checks separately
from Fleet proofs. A partial reading gives the number received, including
skipped checks. Zero results or a green sample cannot establish an overall pass.
The mission label requires one mission with a GitHub pull URL matching the
repository and number.
**Fichiers** loads excerpts in pages of 20. **Démo** looks for a successful
preview of this exact commit. It also distinguishes a pending, failed or
inactive deployment. Copy the link or check the captures in Fleet when
available. You can read your own PR from a fork. A push keeps the selected
section and replaces the previous revision's detail. If a read fails,
check its date and refresh before requesting another section. Older daemons
keep the summary and any linked proofs.

In **Mes PR**, select a personal pull request and choose **Voir le résultat**. In **Fleet**, choose **Voir le résultat et le suivi** on a linked review request to open the same dialog. It needs both private proof methods. The header names the PR and its title from **Mes PR** when it is listed there. The result identifies the tested revision. Its prefix expands to distinguish the revisions in the reading. Use the copy button for the full commit hash. The summary counts the checks received for this revision, such as `2 réussis · 1 bloqué`, or says **Bilan inconnu**. Activate **1 bloqué** to focus the first blocked scenario on this revision. Close the result to resume a visible comment, even after resizing. A changed head calls for a fresh reading of the comments. After a push without new checks, the scenarios to repeat come first. If the latest reading fails, the dialog keeps the last result with its date for reading only. If the PR is no longer linked to one mission, the result disappears. A PR must belong to the authenticated GitHub viewer in its own repository and link to one mission. Other PRs keep their ordinary read-only details. Older missions can have no checks yet. Ask the implementation worker to [report checks](cli.md#report-a-check) or add a manual observation.

The newest observation per scenario counts on its tested head. Each head holds up to twelve scenarios. Earlier observations retain their dates, steps, comparison commits and authors. Reload to check for a push. A moving base tip alone leaves the tested comparison intact. Use **Compléter** for a blocked check or **Tester à nouveau** to record your own result. Choose the files again after reopening a text draft. Only a unique active implementation worker can receive a correction. With no recipient, open an ordinary PR follow-up first. A queued request stays pending until the agent answers. Check the actual fix separately.

### Sharing and publication

Captures stay in Fleet until the owner inspects both and authorizes their transfer to the named repository. **Partager ces deux captures** names the repository and its readers before anything leaves. This creates a separate Git root containing only two PNGs on a new `fleet-evidence/<PR>/<proof id>-<digest>` branch. A commit on the implementation branch would invalidate the checks. The separate branch can trigger CI and retain the images permanently, even after branch deletion. Readers use links pinned to the verified commit. Review the pixels for private information. Fleet cannot identify confidential material inside screenshots.

Preview **Vérifications** separately. Review every field for private content even when the text filter accepts it. Missing shared images are explicit. Choose text alone if the shared files cannot be checked. Fleet limits the final body to 60,000 UTF-8 bytes and preserves surrounding human text. A change since preview requires another preview. An unexpected section blocks publication. If someone edited or removed a verified Fleet section, restore the last published section by hand on GitHub, including its markers, before preparing a replacement. Only an unconfirmed publication can be released in Desktop. GitHub does not guarantee a conditional body update, so another writer can still race the final read and write.

After an interrupted write use **Consulter l’opération**. A check reads the expected ref and files or the matching section. An uncertain transfer can leave unreferenced objects. If staging stops before the branch is created, add a new observation to share another pair or publish text alone. A pending publication blocks another publication for that PR. Choose **Vérifier la publication**. If GitHub still shows the previous section or no section on a first attempt, Fleet offers **Relire la PR et lever le blocage**. It checks the same body again and retires only that pending operation. This sends nothing to GitHub. Prepare a new preview before publishing again. A late write can still arrive. If another section appears, compare it with the last verified one before proceeding. A verified receipt describes its recorded head. It cannot certify a later push.

### Rehearse R11

Use the offline demo. Press P, open **Affiner les droits** and compare the two captures of the same synthetic contact. Inspect the API output, complete the blocked mobile test, and review the section. Type `push` in the demo terminal and reload. The earlier checks now belong to history. Choose **Rejouer ce scénario** to reuse a scenario and its steps. Record the new result yourself. Fleet keeps separate text drafts for each scenario, new check and correction on this revision. An unanswered operation remains available for lookup even if you start a different check. The demo never contacts GitHub.

## First review request

Open **Voir le résultat** from **Mes PR** or a mission. On your own open, non-draft PR, publish the current **Vérifications** section first. **Demander une review** lets you choose a [configured Slack destination](slack.md#first-review-request), edit a short message and review it with the two GitHub links. The editable text is a single line of up to 1,200 UTF-8 bytes. Omit mentions, angle brackets, slashes and backslashes to keep links and local paths out of the text. For example, write « avant et après » instead of « avant/après ». Fleet appends its two links after checking the limit. The second link targets the Vérifications heading. If GitHub does not scroll to it, read that section in the description. Check repository access for the entire audience, particularly on shared channels. Partial checks and missing screenshots are called out before you decide. The request has its own view in the dialog. **Retour au résultat** goes back to the checks and keeps the text. A prepared message must be read again. Slack identifiers and full commits are under **Détails techniques**.

**Confirmer l’envoi dans Slack** asks once more with the name of the recipient, then **Envoyer la demande** authorizes one message. The preview binds the PR, commit, evidence, audience, text and scope. A push, a changed section or a reassigned Slack destination requires a fresh review. After a disconnect, review the saved draft again before sending. Opening a result or inspecting a blocker sends no invitation or reminder. The invitation does not request a GitHub reviewer, count as an approval, merge or deploy. The preview records the scope version and its full text. With follow-up enabled, the preview explains the additional actions Fleet can take after proven delivery. Otherwise the invitation ends with the first post. A historical invitation without an approved plan binding never starts a watch. **Retirer le suivi** asks for confirmation, then stops future use of that permission. A post already in progress can still arrive.

The app keeps the draft and pending operation key separately on this device for each daemon database and PR. Reopen the request to check a lost reply. **Envoi à vérifier** means there is no definitive delivery or refusal. Use **Vérifier dans Slack** to read the original destination. If history is incomplete, inspect Slack yourself and optionally enter the exact message timestamp in seconds with six decimal places. Only a matching bot and request marker can prove delivery. Missing history, withdrawal and silence leave the request unresolved and prevent another post. A proven refusal or cancellation before posting allows a new preview. The local history and withdrawal remain available while GitHub or Slack is unavailable, provided the daemon can be reached.

A new request needs a current result. When the latest reading of the PR fails or finds no single mission, only existing requests stay available through **Consulter la demande existante**. A form that was already open during an outage stays readable and disabled until **Retour au résultat**. A request opened while disconnected is read once the connection is back. If the history cannot be read, use **Vérifier les demandes**.

**Mes PR** lists **Demandes existantes** for the PRs that no row leads to. This covers a GitHub outage, a PR that left the snapshot, a row hidden by **Dernière heure** and a daemon that offers review requests without PR results. The list combines unconfirmed sends, a local mark kept for each active request seen on this device, and the active follow-ups of the general conversation. The daemon returns at most 40 of those. A request can therefore stay out of the list until its PR is opened again if it is uncertain and was sent from another device, or if it is beyond that limit. The same applies to any request never seen on this device when the daemon has no private conversations. Clearing drafts keeps these marks and receipts.

### Rehearse R12

In the simulated demo, open PR 42. Change the audience, edit the message, preview it, then type `push` in the terminal. The old confirmation fails. Reload, repeat a test, publish a new section and prepare a fresh message. Type `lost` before confirming, then reopen the request to see the receipt. In a separate run, type `unknown`, confirm, withdraw, type `found` and check Slack. The late delivery stays withdrawn. Type `refused` to simulate a definitive refusal.

## Follow an outgoing review

Enable [review follow-up](slack.md#follow-up-on-your-own-pr) before confirming a new request. Once the delivery is proven, close the window if you like. After a successful check, the next scheduled read is due in two minutes. Fleet rereads the PR before dispatch and when an assigned worker checks before pushing. It takes the four oldest due requests every 30 seconds, two at a time. A failed read backs off for five minutes. A partial response, unreadable identity or a read more than five minutes overdue shows **Suivi à vérifier**. See the last successful observation, last attempt and next due time in **Ce que je suis pour toi**. Open the PR from there, then **Demander une review** and **Actualiser la demande** to inspect progress and activity.

An approved worker inspects technical feedback. It can do independent work while a product question waits for you in the Fil. Answer there or via the existing owner command. The worker must identify the exact sources, decisions and tested revision. Its classification still needs judgement. A changed comment replaces the old assignment. Fleet shows the first source requiring manual inspection when an author is missing or unverified. Trusted feedback can progress independently, but unresolved sources prevent a reminder. A current approval suppresses the Slack reminder while Fleet can still address outstanding technical feedback. New commits require fresh evidence. For missing, failed or manual scenarios, open the result and repeat each named check.

For external or unattributed feedback, choose **Examiner le retour**, read the linked version on GitHub and handle it yourself. **Copier le lien du retour** puts its address in the clipboard. **J’ai traité ce retour** records that choice locally. Fleet leaves that version out of automatic work. An edit requires another inspection. A partial read or more than 24 pending items still requires manual review. If a worker fails, its replacement receives earlier decisions and must ask again about unfinished choices. A merge conflict and unknown mergeability each have their own status.

Fleet waits for successful checks, an up-to-date published section and the same recipient. It uses only previously shared captures. It can reply to comments on GitHub, then request another read in the original Slack thread. A push alone never triggers that message. An approval suppresses the reminder for that revision. Missing evidence of an attempted write leaves it on hold. Inspect the destination before taking any manual action. Neither time nor a restart causes an automatic resend.

**Retirer le suivi**, closing the PR and merging it stop new work. Reopening does not reinstate permission. To prevent a late event from starting a competing repair, this PR stays out of automatic fallback routes even after withdrawal or disablement. A worker already assigned can still handle an independent CI failure. After three assignments for the same sources and revision, Fleet holds for manual inspection. History remains in **Historique des demandes**. Withdrawal cannot undo a dispatched message, interrupt a model reliably or attribute a later push. The worker must check its assignment before pushing. If the source is incomplete, a worker is lost, or an answer cannot be attributed, inspect the PR before deciding whether to withdraw. The scheduler uses complete pages of up to 100 comments, reviews, review threads and CI contexts, 20 comments per thread and at most 24 pending sources per assignment. Larger sets need manual review.

### Rehearse R13 and R14

In the synthetic demo, confirm a request, then enter `decision`, `unavailable` and `updated` in the terminal one at a time. Refresh the request after each change. To rehearse owner recovery, enter `obsolete` before withdrawing. Refresh, open **Examiner la question précédente**, cancel, then open it again and retire the obsolete question. Check the activity before withdrawing the delegation. These controls demonstrate display states only. The Rust integration tests exercise the daemon without a window using local Git and simulated remote peers.

### When a worker fails with an open question

Open **Demander une review** and refresh the request. If **Examiner la question précédente** appears, read the original question and the earlier request. Only the owner can retire a question that has become obsolete. Confirming withdraws that one question locally and records its ID in **Activité du suivi**. Refresh and check this history after a lost reply. It neither records a product answer nor sends a message. The next check can assign work if no other hold applies. A replacement must raise any remaining ambiguity itself.

This requires the same PR, mission and approved plan, the same viewer, project and branch, a stopped prior request, a failed implementation worker and a new active delegation. A paused or disabled service cannot do it. Questions from before assignment, grouped choices and other grants stay protected. If an earlier worker report was refused, check the current assignment. The owner can ask that worker to submit the report again with `fleet thread steer <thread> --request 'Recheck the current assignment and retry only the refused report'`. Never replay an external action.

Older clients can read the original request but cannot retire the question. Use `fleet context --question <id>` to inspect it. Use `fleet answer-question` only for a real decision. This records the answer and requires fresh evidence for current work. A failed worker cannot receive it. Leave an unresolved choice on hold until the owner can resolve it.

## Verify R01 through R16

Follow the [staged rehearsal and recovery checklist](desktop-rehearsal.md) for all sixteen scenarios.

From `app/desktop`, build the frontend before compiling the native shell. Use a matching Playwright browser or set `CHROMIUM_PATH` to an installed Chromium executable.

```sh
npx playwright install --only-shell chromium
npm run check             # React and TypeScript
npm run test:components   # window configuration, data projection, priority, counts and narrow layout
npm run test:flows        # reconnect, source switch, refusal and recovery
cd src-tauri
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --locked --bins
cd ..
```

On macOS, exercise real daemon restarts with a disconnected read in between. This check creates a fresh configuration without projects, stops only its own child and requires a newer snapshot after recovery.

```sh
cargo build --locked --manifest-path ../../Cargo.toml --bin fleet-daemon --bin fleet
node tests/restart.mjs
```

| Evidence | What it establishes |
| --- | --- |
| [Journal and history](../crates/fleet/tests/desktop.rs) | SQLite window, late links, orphaned workers, retained attempts and Herdr parity over the Mac socket. |
| [Workspace flows](../app/desktop/tests/feed.spec.ts) | R02 to R04 with simulated IPC, duplicates, replacement, interrupted paging, explicit reveal, keyboard and narrow text. |
| [Native contract tests](../app/desktop/src-tauri/tests/connection.rs) | Socket selection, method order, refusal at each step, unavailable or old peers, malformed frames, deadline and mismatched daemon. |
| [Shell tests](../app/desktop/tests/shell.spec.ts), [decision tests](../app/desktop/tests/decision.spec.ts), [return tests](../app/desktop/tests/return.spec.ts), [space tests](../app/desktop/tests/work.spec.ts), [search tests](../app/desktop/tests/palette.spec.ts), [conversation tests](../app/desktop/tests/talk.spec.ts), [mission tests](../app/desktop/tests/mission.spec.ts) | Tabs, help, header and empty screens. Decisions opened before and during an outage, steady layout, answer payloads and conflicts by question. Scroll position around each acknowledgement, day headings, newer events. Fleet, personal PR and review groups, copies. |
| [Window tests](../app/desktop/tests/window.spec.ts) | Built React assets with simulated IPC. Keyboard access, dated outage, scroll recovery, stale sources, late response after switching hosts and retry after refusal. |
| [Restart check](../app/desktop/tests/restart.mjs) | Real Mac daemon, native probe, stopped socket, receipt recovery and CLI-only fallback for a multiple choice group after closing the Desktop connection. |
| [Demo](../app/desktop/tests/demo.mjs) | Native window and real local transport against a controlled peer. |

During L0 validation, the local Mac probe and Linux SSH probe both read a live macOS daemon using the hc runtime. The Linux native window displayed two consecutive remote readings. The isolated Mac restart check returned a snapshot, then `Offline`, then a later snapshot. The synthetic window check kept the old result during disconnection and replaced it on recovery. A separate Linux window check used a temporary Unix socket relayed over SSH to an isolated Mac daemon. The window retained the earlier timestamp during the outage and showed **Fleet en pause** after the test CLI paused the restarted daemon. No live service was stopped for these checks.

If Desktop is unavailable and pending questions require multiple selections, the owner can release the group from the CLI. Read `fleet context --question <id>` for one open member. Re-escalate it with a changed description and a valid recommendation, for example `fleet escalate <id> --text 'Which screens? (individual reply)' --recommend <key>`. This invalidates the batch and leaves its unanswered members open as individual questions. Repeating the same wording and recommendation keeps the group intact. Check each question again before answering with `fleet answer-question`. For several selections, give the complete list with `--text`. Individual replies may resume work separately, so wait for Desktop if the answers must go together.

Schema 88 keeps delegated assignments, owner decision references and action receipts. To halt new follow-up work disable `slack.review_followup` and restart. Re-enable to resume already pinned requests. Withdraw them individually to stop them permanently. Remove the setting before using an older config reader. Keep the matching daemon, watchdog and migrated database together. Preserve newer receipts even when falling back to an older UI.

Schema 87 stores first review requests, delivery evidence and withdrawals. Reconcile outstanding requests and withdraw active scopes before removing the UI. Retain the compatible binaries and the newer database. Remove `review_request_channel` before using an older configuration reader. Schema 86 adds PR observations, files and operation receipts. Reconcile pending transfers and publications before withdrawing Desktop. Keep the matched CLI, daemon and watchdog with the migrated data. Schema 85 adds missions, plan revisions, operation receipts and thread and PR links. Before withdrawing this UI, reconcile outstanding creations, finish or abandon managed missions and check that workers have stopped. Keep the compatible daemon and watchdog with their migrated database. Schema 84 adds group definitions, membership, operation receipts and deliveries. Upgrade the daemon, watchdog and CLI together. Retain the upgraded binaries and database if you withdraw the UI. Schema 83 adds the private conversation, alias, read, watch and alert tables. Rehearse a [paired upgrade](operations.md#database-upgrades-and-rollback) on scratch data. To roll back the desktop after use, disable coordinated silence, stop watches, reconcile pending deliveries and close the app. Keep the compatible daemon, CLI, mod and migrated data in service. Restoring a backup is only safe on a failed migration before newer writes. Never replace newer publication receipts with an older database.
