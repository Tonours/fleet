# Fleet desktop

Fleet Desktop is an optional window on a running Fleet daemon. It shows what waits for you, lets you answer it, and lets you talk to the Chief of Staff, your standing agent. Its interface is in French, so this page quotes the labels as they appear.

![Animated tour of Fleet Desktop: Aujourd’hui lists what needs you first, and you answer a question there; each of your pull requests opens on its sheet with its checks and reviews; from there you ask for a review, reread the message and send it to Slack.](../assets/docs/desktop-tour.gif)

The window opens on **Aujourd’hui**, which sorts what waits for you by what you do of it ([ADR 0069](adr/0069-fleet-desktop-shows-one-sheet-for-each-work.md)), with your conversation with [the Chief](#le-chief) beside it (or at its foot on a phone). A work that you open keeps [its place along the top](#the-works-in-hand).

On this page: [run it](#run), [the window](#the-window), [the works in hand](#the-works-in-hand), [the page of a machine](#the-page-of-a-machine), [keyboard](#keyboard-shortcuts), [on a phone](#on-a-phone), [Aujourd’hui](#aujourdhui), [Le Chief](#le-chief), [decisions](#decisions), [orders](#orders), [agents](#observed-agents), [your pull requests](#your-pull-requests), [colleague reviews](#colleague-reviews), [PR results](#pr-results), [review requests](#first-review-request), [security](#security-and-privacy), [recovery](#recovery), [internals](#internals), [checks for contributors](#verify-r01-through-r16).

## Run

To use the window, [install it](install.md#fleet-desktop) from the latest release, open it, then [choose the machine](#read-a-real-daemon).

To run it from this repository, for the demo or a change of your own, you need Node 24, npm and stable Rust.

- **macOS**: version 13.5 or later, which Node 24 needs, with the Xcode command line tools. The built app runs from 13.3.
- **Linux**: a graphical session with WebKitGTK 4.1, GTK 3 and their development files. The [desktop CI job](../.github/workflows/desktop.yml) lists the Ubuntu packages. The window reads the daemon of the machine, or a Mac over SSH.

### Try the demo

The demo serves synthetic data over a temporary socket. It starts no worker and contacts neither GitHub nor Slack.

```sh
cd app/desktop
npm ci
npm run demo
```

1. Leave **Ce poste** selected. Answer the question that stands open on **Aujourd’hui**, then press a row (your PR or a colleague’s review) to open its sheet.
2. Press Enter in the terminal that launched it. A line over the page, or above the message field of the Chief, says **Hors connexion** and since when. The window keeps its last reading.
3. Press Enter again. The daemon comes back and the next refresh replaces the reading.
4. Close the window to end the demo.

### Read a real daemon

Open the installed window, or run `npm ci` once then `npm run desktop` from `app/desktop`. Then choose the machine at the end of the bar.

- **Ce poste** uses the local Unix socket: a nonempty `FLEET_SOCKET` first, then `FLEET_DATA_DIR/fleet.sock`, then `~/Library/Application Support/fleet/fleet.sock` (`~/.local/share/fleet/fleet.sock` on Linux).
- **macbook-work** is an SSH host alias, fixed in the code. Define it in your SSH configuration. Your SSH client must already know the host and connect without a prompt. The remote shell needs `/usr/bin/nc -U` and access to the Fleet socket. Socket overrides are read in the remote noninteractive environment. Nothing is installed there and no socket is published over TCP.

The other machine is read once you choose it, and its [page](#the-page-of-a-machine) opens when it answers. The snapshot of the first one is cleared at once. Neither falls back to the other.

For a text-only check, run `npm run probe -- local` or `npm run probe -- macbook-work`. The probe prints a timestamp, the pause status and counts, without any question, repository or thread text. It fails on a connection or protocol error.

### Build a package

After `npm ci`, `npm run package` builds a `.deb` on Linux or `Fleet Desktop.app` on macOS. See [Build a desktop package](install.md#build-a-desktop-package). To open the packaged Linux window against the simulated daemon:

```sh
npm run package
D=$(mktemp -d)
ar p src-tauri/target/release/bundle/deb/*.deb data.tar.gz | tar xzf - -C "$D"
node tests/demo.mjs --app "$D/usr/bin/fleet-desktop"
```

### Install on Android

The same window runs on an Android phone, paired with the host that it reads ([ADR 0064](adr/0064-the-phone-runs-fleet-desktop-over-a-confined-ssh-key.md)). It needs Android 11 and an enrolled fingerprint, or another biometric that Android calls strong: without one, pairing fails. If the page stays blank, update **Android System WebView** in the Play Store: the one that came with Android 11 is too old.

Take `fleet-android-arm64.apk` with a browser, since `gh run download` unpacks it. Then open it on the phone, and allow that app to install it when Android asks.

| From | For | Signed with |
| --- | --- | --- |
| The [latest release](https://github.com/Tonours/fleet/releases/latest) | Every day | The key of Fleet |
| A green [run of `main`](https://github.com/Tonours/fleet/actions/workflows/desktop.yml?query=branch%3Amain+is%3Asuccess), for seven days, once signed in to GitHub | Every day, with the last changes | The key of Fleet |
| The run of a pull request, for seven days too | Trying a change | A key made for that run, then lost |

Until the owner has made [the key of Fleet](development.md#sign-the-android-app), a release has no APK and `main` uses a lost key too: the summary of its run says so.

- **Update.** Install the next APK over the one you have: the pairing and the drafts stay. Take it from `main` or from a release, as you like. Android refuses one whose commit is older by a minute or more.
- **Another key.** Android refuses it too. Uninstall Fleet first, which erases the keys of the phone and its drafts. On the computer, find that phone with `fleet phone list` and end it with `fleet phone revoke <id>`. Then install the APK and [pair the phone](#pair-it) again.

### Turn on the alerts

A phone that is [paired](#pair-it) can [ring](#what-changes-there) when a request waits for you. Google delivers these messages, with Firebase Cloud Messaging, through a project of yours:

1. In the [Firebase console](https://console.firebase.google.com/), create a project without Google Analytics. Add an Android app to it with the package name `com.tonours.fleet.desktop`, then choose **Download google-services.json** and leave the assistant there. Move the file to `~/.config/fleet` on the computer.
2. In the [Google Cloud console](https://console.cloud.google.com/), in the same project, open **IAM & Admin**, **Service Accounts**, and choose **Create service account**. Give it one role, **Firebase Cloud Messaging API Admin**.
3. In its **Keys** tab, choose **Add key**, **Create new key**, then **JSON**. Store the file that you get in the keyring:

   ```sh
   secret-tool store --label='Fleet Firebase' service fleet-firebase < key.json
   ```

   On a Mac, store it in the Keychain, in base64:

   ```sh
   security add-generic-password -s fleet-firebase -a fleet -w "$(base64 -i key.json)" -T /usr/bin/security
   ```

   Then delete the file that you downloaded. Whoever has this key can ring your phone and clear its notification, nothing else.
4. Add the first file to `fleet.toml`, with its full path, then run `fleet restart`:

   ```toml
   [firebase]
   google_services = "/home/me/.config/fleet/google-services.json"
   ```

   In `fleet status`, `push` becomes `ready`, or says what fails.
5. On the phone, swipe Fleet out of the recent apps, open it again and allow its notifications. `fleet phone list` then ends the line of this phone with `(alerts)`, and `fleet phone test` rings it.

**What Google sees.** Your project, an id for Fleet on this phone, when a message goes, how many requests wait and since when. Never a title, a text, or the name of a project or of a computer.

**Turn them off.** For one phone, turn off the notifications of Fleet in the settings of Android. The computer stops sending once Fleet starts again there. For every phone, remove `[firebase]`, then run `fleet restart`: each one leaves Google the next time that Fleet starts there. **Oublier cet ordinateur** does it at once.

| Nothing rings | What to do |
| --- | --- |
| No `(alerts)` in `fleet phone list` | Android asks once. Allow the notifications of Fleet in its settings, then start Fleet again as in step 5. The phone needs Google Play services |
| On a Samsung | An app that you have not opened for 16 days goes in deep sleep, and [its notifications stop](https://developer.samsung.com/mobile/app-management.html). Add Fleet to **Never sleeping apps**, in **Settings**, **Device care**, **Battery**, **Background usage limits** |
| A new request shows without a sound | Android quiets the notifications that come close together, or just after a restart. Turn off [**Notification cooldown**](https://support.google.com/android/answer/9079661) in **Settings**, **Notifications**. On Android 11, **Demandes en attente** stays silent once you turned it off and on again: touch its name in the notifications of Fleet, then **Default** |
| After a restart of the phone, or **Force stop** | Unlock the phone once, or open Fleet once |
| Away from home | The computer has to be awake. Both need the internet, but the phone needs Tailscale only once you open Fleet |

### Build for Android

`npm run android` builds the APK of a release, which no phone takes until it is signed. `npm run android -- --debug` builds one that installs as it is, five times larger, and that a computer on the cable can open. Both need the Android SDK and NDK, a JDK 17 and the Rust target `aarch64-linux-android`.

The project is in `app/desktop/src-tauri/gen/android`, and its Kotlin code holds the keys, the fingerprint prompt, the alerts, the camera and the links. It targets API level 36: from 37 on, an app must [ask the owner](https://developer.android.com/privacy-and-security/local-network-permission) before it reaches a tailnet address.

## The window

One bar holds **Aujourd’hui**, the [works in hand](#the-works-in-hand), **Nouveau travail**, the search and the machine. Under it, one mounted Chief conversation stands on the right of every non-work page that leaves the left page a readable width: **Aujourd’hui**, [the page of a machine](#the-page-of-a-machine), [the page of a project](#the-page-of-a-project), **Nouveau travail**, **La commande de Fleet**, **Travaux finis**, **Ce soir**, **À ton retour**, and **Ce qu’il fait pour toi** from **900 px** (keeping at least 600 px on the left), or from **640 px** when the window is at most **560 px** high. Below those widths, the talk is not beside: only the field for the Chief stays in the foot, and **Échange** opens the full conversation over the page without losing its place (on Android, Back closes the `/` list, then the keyboard, then **Échange**). Your own pull requests and colleagues’ pull requests appear as works on **Aujourd’hui** (quiet tracked reviews and older attempts stay folded under **Suivi des relectures**) and open directly on the shared sheet (a colleague’s pull request is read-only: it shows its request, description, checks, files one by one with their patch, comments and threads, automated tracking, and **Relire sur GitHub**, never **Fusionner**, demo, proofs or corrections; when the review is no longer requested directly by name on an open, non-draft PR, or when the revision is unknown or the daemon cannot read it, the sheet keeps what it knew and links to GitHub). A narrower window shows one page, and what you open covers it, not the bar. Each pane scrolls alone.

The button at the end of the bar names the machine that the window reads, and says so when it gives no sign any more. Its menu holds **Tous les sujets**, both machines with how each one is, then **Lire à nouveau** with the state of the last reading, **Appairer un téléphone** (on a computer), and **Raccourcis**. A machine opens [its page](#the-page-of-a-machine).

- **What you must know is said once.** A source that stopped answering shows on a line under the bar, in every space: **GitHub ne répond plus depuis 08:10. L’état des PR peut dater.** The state of a PR then carries that hour. The line you write stays where it is when this one comes or leaves, as long as half of its field shows and its page can scroll, and only moves to stay in sight. Any other partial reading is written in the menu and on [the page of the machine](#the-page-of-a-machine) only. In both cases a dot marks the name of the machine, even while Fleet is paused or out of reach. When Fleet's own command no longer runs, the day [starts with it](#aujourdhui), a line says so in the other spaces, and **Voir ce qui bloque** opens its page.
- **What stops you from sending** shows on one line above the message field, with its cause: no connection and since when, a paused Fleet, or a daemon that only lets you read. The line says so when it keeps a draft, then counts the messages that wait. On **Aujourd’hui** and on the page of the machine it stands with the title, with the command that helps and the machine where you run it: `fleet resume` after a pause, `fleet topo` when the reading is too large. Standalone PR sheets have no Chief field: a failure or a pause of Fleet shows there on a line under the bar. **Aperçu limité** means an older daemon that offers only its board.
- **What you asked for.** Only the button that you pressed waits, never the page around it. After three seconds a line beside it, or over it on a phone, counts the seconds and says whether you can leave. After fifteen the button reads **Vérifier l’envoi**: it asks Fleet whether it has your act, and never sends it again. When the act did not leave, the same line says why and what you typed is still there. One more press tries again. A confirmation stays open with its act and says all this itself. Its **Annuler** becomes **Fermer**: the act goes on without it, and its page tells the rest. What only reads, such as a list, counts its seconds and has nothing to check.
- **Refresh.** While the window is visible, it reads again five seconds after the previous reading ends. Hiding it pauses the readings and returning reads at once. **Lire à nouveau** reads now and resets the retry delay. After a refusal or an incompatible reply, the readings stop until you use it.
- **What waits is said in words.** Under **Aujourd’hui**, **5 pour toi** counts the works that wait for you. **au moins 5 pour toi** says that a part of the pull requests or of the requests was not read. **Rien pour toi** stands there when none does, **relevé incomplet** when the reading leaves requests out, and **état de 10:31** once Fleet no longer answers.
- **Pages.** A name opens the page of its agent, a number the list of what it counts, a row of a list its agent. Each opens full-window with **‹** before its title. Escape or **‹** closes the one opened last and returns to where you came from. Nothing opens by itself.
- **Places are kept.** Changing space or work and coming back restores your scroll position, focus and draft, with the cursor where it was in it. So does closing a page, also one that you opened from another space. After a restart the draft is there, and the cursor at its end. An agent that you read again has the files that you had unfolded, on the same line. A window that changes size keeps them too, with what you had opened.
- **Names.** A list, a sentence and the title of a page give the words of a name, without its ticket, within 32 characters. A name that Fleet wrote for a pull request gives the title of this pull request, also once it is merged, or **PR 12** when no title is known. A number at the end of a name proves nothing alone: when neither its thread nor a list has this pull request, it stays a word, as in **Web 12 ci**. The tooltip and **Détails** give the whole name, with its ticket. Every screen gives it when another agent would read the same. When two projects use one whole name, it has its project too: **Export csv · web** for an agent, **web/export-csv** for who asked, and for who asks when both wait.
- **Dates.** `08:20`, `hier, 19:12`, `mardi, 14:05`, then `12 déc.` from the seventh day. A state read from a late source keeps its hour: **CI en échec le 12 déc., 08:10**. When the last reading is from another day, each date is whole: `12 déc., 19:12`. The page of a machine always gives the hour: `12 déc., 08:10`.
- **Zoom.** Ctrl or Command with `+`, `-` or `0`, or Ctrl and the mouse wheel. The zoom returns to 100 percent when the window closes.

**Chercher** (Ctrl or Command K) begins with **À toi**, **Sans toi** (six at most), views, decisions and checks. Once you type, it also finds **Suspendus** (orders you suspended), **Projets**, **Finis** (five at most), pull requests, agents, settings and the entries of the menu in the current snapshot. Typing sends nothing and stores nothing. When nothing matches and a project takes orders, Enter opens **Nouveau travail** with what you typed. If an entry left the snapshot or changed meanwhile, the window says **Absent du dernier relevé** and never opens a neighbour instead. Escape returns to where you were, with your draft and text selection.

### The works in hand

An order, an agent or a pull request that you open takes a place along the top, after **Aujourd’hui**, and keeps it until you close it. The day, the page of a project, **Travaux finis**, **Ce soir**, the page of a machine, the conversation, a list and the search all open it there. An order that you start takes one too, and opens unless you read something else by then. One that **Analyse des traces** starts takes its place, and leaves you where you are. A request that you answer from the day takes none, nor does a name that `J` and `K` go through.

A place has the mark of its work, its name and two or three words, such as **Un retour** or **Prêt à fusionner**. The mark of an order is a ring of five parts, one for each step from **Plan** to **Fusion**, with a bead on the current one that walks along the ring as steps pass and closes on a check at the merge. A place whose work begins to wait for you takes a light tint, until you look at it, put it off or go to the day. While you stay on the same page, a place that comes fades in, one that closes fades where it stood and its neighbours glide; when the page changes, the bar is at its new places in the first frame. A link to an order from an agent or from another order keeps the way back to where it was; opening from the bar still leads to the day at once.

- **When a work calls.** While you are in another one, a card says once which work begins to wait for you, and what it waits for. It stands in a free place of the column on the right, else over its field, else under the page. It covers nothing that you read or write, and never takes the focus. **Ouvrir** leads to what the work asks, and so does the key beside it. **Plus tard** puts it off: its place keeps the mark, and it calls again only once it has stopped waiting. Several works share one card, which holds the first one and counts the others. **Aujourd’hui** shows them all, so no card comes there.
- **Order.** Places follow the order in which you opened them, whatever happens in their works. Two that turn out to be one work, once an order takes the pull request of the other, become one. They stay on this device, apart for each machine, and on a phone for each computer that it was paired with. The window still opens on the day.
- **Coming back.** A place shows the page that you left there, on the same lines, with what you had unfolded, the focus and the text that you were writing.
- **Closing.** **×** or Delete closes a place. Its agent goes on, and what you wrote to it stays. For six seconds, **Annuler** puts the last place you closed back where it was. If you were reading it, its page opens again. Point at the notice or focus its button to pause the countdown.
- **Brouillon** means you left a message unsent. You see it while you are elsewhere, unless the work needs you, has ended or the reading is stale.
- **Once it is over**, a work keeps its place and says **Fusionné**, or **Relue** for a review that came to its end and that nobody asks for any more. **Suivie** says that this review still runs, or that it failed. One that the last reading does not have says **Introuvable**, and no other one opens in its place.
- **A view is no work.** The page of a project, the page of a machine, **Ce qu’il fait pour toi**, **Travaux finis**, **Ce soir**, **À ton retour**, **La commande de Fleet** and the form of a new work have a place after the others while they show. Its cross leads back to the day.
- **When room is short**, the words of **Nouveau travail** leave under 176 px. Names are cut to fit, but a place never has less than 136 px, nor the open one less than 184 px. Beyond that the places scroll, and fade on the side where there are more. Under 1,240 px, **Chercher** and the machine keep their signs alone, but a machine whose reading is late, or another one than **Ce poste**, keeps its name.

### The page of a machine

A machine of the menu opens its page. The window reads one machine at a time, so the menu says **pas lue** of the other one until you choose it.

- **Its title** is its name. Under it, **Fleet répond.** Once it gives no sign any more, **Ne répond plus depuis** an hour takes that place, with what to check there and **Réessayer**. What it said last stays under it, and nothing turns.
- **Travaux** lists what it had at the last reading, in the order of [the day](#aujourdhui): what waits for you, what goes on, what is halted. A pull request is there when one of its agents follows it. A blocked agent that no work has and a repository that waits for your trust are not works: the two lists after this one hold them. From ten works, eight of them show and the others are behind their number. A row opens the page that it has from the day, but a blocked agent leads to **Terminaux** even when its request is missing from the summary. An agent that you close gives its row back. A thread that Fleet [placed on another machine](configuration.md#several-machines) shows here for the owner as read-only (no conversation, terminal jump, decision or proposal, and never naming the other machine), with its draft read on demand.
- **Terminaux** lists the open sessions seen as blocked, and **Accès** the repositories that Claude Code does not trust yet, each when the daemon [offers it](#lists-that-go-further). Going to the page reads both once. The one that you asked for, from a request, a work or the search, takes focus and scrolls as close to the top as the page allows. A row under your finger or pointer stays in place as the list above it grows. Nothing reads them again until you ask: **Relever à nouveau** and **Vérifier à nouveau** each read their own. From **Toutes les demandes**, **Retour aux demandes** leads back there. A row of **Accès** opens its detail in the place of the list, and Escape closes it from anywhere on the page.
- **Lectures** dates each source of the summary and says what the last reading left out. **Relevé complet** refers to those sources. The two lists above report their own coverage. Fleet confirms that the machine rests only when every order was read and no work is there. A Fleet too old for this page has it at the end of its board.

Escape returns to the day.

## Keyboard shortcuts

| Keys | Where | Action |
| --- | --- | --- |
| `0` or `A` | Anywhere | Go to **Aujourd’hui**, where you left it. On **Aujourd’hui**, go to its first line |
| `F` | Anywhere | Go to **Ce qu’il fait pour toi** |
| Alt `1` to `9`, Alt `0` | Anywhere, a field too | Go to the first to the ninth work in hand, to **Aujourd’hui**. While its card [calls](#the-works-in-hand), the key of a work opens what it asks. The place of the key counts, not its sign, with or without Shift. On a Mac, Option, from anywhere but a field, which keeps the signs that Option writes |
| Left, Right | Anywhere (outside horizontal scrollers) | Previous, next place along the top. After the last one comes the first |
| Delete | A work in hand, along the top | Close it |
| Ctrl or ⌘ `Z` | While **Annuler** shows, outside a text field | Reopen the last place you closed |
| `N` | Anywhere | Open **Nouveau travail**. Without a project that takes orders, write to the Chief |
| `J`, `K` | **Aujourd’hui**, **Machine**, **Projet**, **Ce qu’il fait pour toi** | Next, previous work or item |
| Escape | The sheet of an order | Leave the message, then the full exchange (both together in one column). Leave the sheet for where you came from (**Aujourd’hui**, its project, **Travaux finis**, **Ce soir**) |
| `J`, `K` | Conversation of the Chief | Next, previous name or link in view |
| `J`, `K` | **Aujourd’hui** | Next, previous item |
| Up, Down | The page of an agent, or its empty field | Previous, next agent, in the order of **Tous les sujets** |
| Up, Down | A row of a list | Previous, next row |
| `/` | Anywhere | Write to the Chief |
| `L` | The page of an agent that has a pull request, the sheet of its order | Mark the file being read, go to the next one |
| `?` | Anywhere | Open help |
| Ctrl or Command K | Anywhere | Search |
| Escape | Anywhere | Leave one thing at a time: what floats, the text being written, **Échange**, the page opened last, then the answers. What you picked and wrote stays. Then return to **Aujourd’hui**, and from a row of it to its first line |
| Enter | The title of the day | Press the button of the first work. While a request stands open, or until the day is read, write to the Chief |
| Enter | The title of a machine | Write to the Chief, or read it again while it gives no sign |
| Enter | The title of the Chief or of an agent | Write in its field. On an agent that waits for you, go to its question |
| `1` to `9` | The title of the day while a request stands open, the question, or an answer | Pick or toggle an answer, or open **Autre réponse** |
| Up, Down | An answer | Move between answers |
| Enter | A picked answer | Continue, or send a single question. The button shows **↵** while Enter presses it. A question that has just taken the place of another hears it after 400 ms |
| Enter | Chief or agent message | Send. During a Chief reply, queue the message |
| Enter | Any other text | Start a line. In a form, Enter launches nothing, whichever field you are in |
| Ctrl or Command Enter | A field | Press its button: send, answer, launch, confirm. The button of a question shows these keys while you write in it |
| Ctrl or Command `.` | During a Chief reply | Stop the reply |
| Shift Enter | Chief or agent message | Insert a line break |
| `/` | A Chief or agent message, at its start or after a space | Offer the commands and the skills |
| Up, Down, then Enter or Tab | The list of commands and skills | Choose, then write the skill or run the command. Escape closes the list |
| Ctrl or Command with `+`, `-`, `0` | Anywhere | Zoom in, zoom out, reset |

Single-key shortcuts stay off in text fields, inside the answers and while a dialog is open. The title of the day, the headline and the question are the exception, and so is the page of an agent that asks a question with choices: a digit picks an answer from there and a letter keeps its meaning. The answer it picks comes back into view, and it leaves with Enter or the button only. From any other control, and from the name of anything else, a digit never answers. The arrows go on from an empty field, never from one that has words. What scrolls and has the focus keeps the arrows that scroll it: the text of an agent takes Up and Down, the changes of a file take all four. No letter and no arrow closes a page. The window opens on the title of the day, and **Continuer** leads to the question. Enter or Space on a control scrolled out of view only shows that control again. If it stays covered, neither key activates it and neither a digit nor an arrow can pick it.

If you dictate or press keys by accident, clear **Raccourcis à une touche** at the bottom of help. It turns off the digits and the letters of the spaces, `N`, `J`, `K`, `/`, `L` and `?` on this machine. A digit then picks nothing from a title, the question or the page that shows its text. The keys of the answers, the arrows, Escape, Ctrl or Command K and Alt with a digit stay active, and **Raccourcis** in the menu of the machine still opens help.

## On a phone

The [Android app](#install-on-android) is this window on one page. It reads Fleet through the one computer that it is paired with, over SSH and Tailscale ([ADR 0064](adr/0064-the-phone-runs-fleet-desktop-over-a-confined-ssh-key.md), [their link](spec/phone-link.md)). The rest of this page holds there too, except for what follows.

### Pair it

On a computer, **Appairer un téléphone** in the menu of the machine (and in search) shows the command to run and these steps. Until a phone is paired, its app shows this alone:

1. Run `fleet phone pair` in a terminal of the computer that runs Fleet. It shows a code that serves once, within two minutes.
2. Choose **Scanner le code**. Without the camera, **Coller le texte du code** takes the text that the terminal shows under it.
3. Both screens show six digits. Compare them, then answer in the terminal. If they differ, answer no.

What to press stands at the foot of these pages, or at their right with the phone held sideways. A page that has just come takes no press for 300 ms: it was meant for the one before. The phone then opens **Aujourd’hui**. The head of the day has the name of that computer in the place of **Ce poste**. **Annuler** and the back button end a pairing: the next one needs a new code.

| What you see | What to do |
| --- | --- |
| **Appairage refusé, ou code déjà utilisé ou trop ancien**, or **Ce code a expiré** | Run `fleet phone pair` again. The computer does not say which of the three it was |
| **Ce code n’est pas valable** | Take the whole code of `fleet phone pair`, and no other one |
| **Ordinateur injoignable** | Turn the computer on, and Tailscale on the phone |
| **Il faut une empreinte digitale enregistrée** | Enroll one in the settings of Android, then start again |

**Oublier cet ordinateur**, at the end of the menu of the machine, erases the keys of the phone after a confirmation. The computer keeps its side until you run `fleet phone list` there, then `fleet phone revoke` with the id of the phone. For a phone that you lost, that is the step that counts. A phone that could not erase its keys says so on the page that asks for another computer: the next pairing replaces them, and `fleet phone revoke` ends what they open. Your drafts stay on the phone, and come back when you pair it with the same computer again. The works in hand do not.

### What changes there

- **The bar is under your thumb**, on one line at the foot of the screen. It holds the day, then as many [works in hand](#the-works-in-hand) as fit with their whole place, the last one that you opened among them. **3 autres, 1 pour toi** stands for the others and opens **Travaux ouverts**, which lists them all and where you close one. So does a press on the work that shows. **Annuler** appears at the top of the list, then above the bar when you leave the list or close the last work. Where a larger text leaves room for none of them, this number stands for every work. **+** starts a new one. The search and the menu of the machine are in the head of the day. What a computer says under its bar is at the top of the screen.
- **Your fingerprint.** The phone asks for it when you approve a proposal, and when you start or abandon an order, one of **Analyse des traces** included. Everything else leaves as soon as the phone is unlocked.
- **When the phone does not sign, nothing leaves.** You get back what you were deciding, with your words, and the buttons work again. **Empreinte annulée** means that you left the prompt, or let two minutes go by. After **Téléphone verrouillé**, unlock it. **Les empreintes de ce téléphone ont changé** means that a finger was added there, which ends the key of these decisions: choose **Oublier cet ordinateur**, then pair again. A message that waited its turn starts again with **Reprendre**.
- **The back button** closes what opened last: a list, a menu, a dialog, a page. Then it goes back through the spaces that you came from. A work in hand leads back to **Aujourd’hui** at once, and so does the form of a new one that you opened from there. A work that you opened from the page of a machine leads back to that page. From **Aujourd’hui**, it leaves the app.
- **Menus, dialogs and the list of profiles** come from the bottom edge while the phone is upright. Drag one down to close it: past a third of its height, or thrown, it leaves at your speed, else it comes back. With words in its box it stays: close it with its button or with the back button.
- **A long press** on a work of **Aujourd’hui** or of a machine opens its menu there: what a press does, its pull request on GitHub, then what you can do of its order, **Reprendre** or **Suspendre…**, and **Abandonner…**. Lifting the finger chooses nothing. What asks why stands over the page until Fleet has replied. Close it before: the work then says how it goes.
- **Return.** When you put the phone away, Fleet stops reading, unless a message waits its turn. It reads again as soon as you come back, or as the phone finds its network. When what shows is more than a minute old, a line under the bar gives its hour until the reading ends: **Relevé de 08:20. Nouvelle lecture en cours…**
- **Writing.** The keyboard opens when you touch a field, never by itself. The field, its button and the list of `/` commands move with the keyboard. If you press Back as it opens, they turn back together. The field stays above it, whole, with the button that sends it. On **Aujourd’hui**, the answer that you write takes the room of the field for the Chief. The bar and the card of a [work that calls](#the-works-in-hand) leave their room to the keyboard, and come back once the keyboard has gone. With the phone held sideways, or a small one held upright, a message is one row with its button at its right. The [profile](#talk-to-the-chief) that answers by default leaves that row to your words while you write. Any other stays there, with your words over it when the row is too short for both. The lines at the top of the screen leave while you write, and so does the one above the field, unless it says what stops your message. In a message, Enter starts a line and only the button sends.
- **Shortcuts.** No key is shown, and the menu has no **Raccourcis**.
- **Alerts.** Once you have [turned them on](#turn-on-the-alerts), the phone rings for a new request, with Fleet closed and the screen off. The notification counts all those that wait, **3 demandes t’attendent**, and opens Fleet on **Aujourd’hui**, even when you had left it on another page or in a dialog. The number then goes down in silence, and the notification leaves when nothing waits any more or when you open Fleet. Only the computer that the phone is paired with rings it, and the [coordinated silence](#watches-and-silence) holds it back too.

## Aujourd’hui

The window opens on the day. Its title counts what waits for you, **Neuf travaux t’attendent, dont trois questions**, and there is one row for each. A work is an [order](#orders) with its agent and its pull request, an agent without an order, or any other pull request. It is there once, however much its agent asks. An agent that reads a colleague's pull request shares the row of that review.

The first work stands open. A question shows with its answers, as described in [Decisions](#decisions), and the next one takes its place once the daemon has your answer. Any other work shows why it waits and one button, like **Lire et fusionner**. The rows follow, the longest wait first in each group. Among the questions, one whose deadline falls within the hour goes before, then one that blocks an agent:

| Group | What is there |
| --- | --- |
| **Répondre** | An agent asks you something, or proposes an act |
| **Fusionner** | A change to read, then to merge or to arbitrate, and what an agent finished without a merge |
| **Débloquer** | What stays where it is without you: a check that fails, an agent that gives no sign, a step on your machine |
| **Relectures** | A colleague asks for your review or answers on your pull request, or a pull request is to announce |
| **Sans toi** | What goes on alone, with its state in two or three words. A question that the Chief looks at first is there too, as **Attend une décision** |
| **À l’arrêt** | The orders that wait for Fleet, paused or without its command. Each one starts again by itself |

- **A row opens the page of its work**: an order on [its sheet](#the-sheet-of-an-order), an agent full-window, a pull request on its sheet. That work is then [in hand](#the-works-in-hand). A request opens at the top of the day. Escape and the back button return to the day, on the row that you pressed, or on its title once that row has left.
- **Nothing moves under your hand.** While the pointer, a finger or the focus is on the list, each row keeps its place and only its words follow. One that no longer waits turns pale and says so. **1 travail de plus**, or **1 panne de plus**, over the title, counts what came meanwhile: press it, or leave the list, to have the new order.
- **An outage goes first.** When Fleet's own command no longer runs, it stands open in the place of the first work and counts for one, however many orders it holds. A request that already stands open keeps its place, and a line under the bar tells the outage, until you come back to the day.
- **What the reading leaves out** is said under the title, with what leads to it. The title then speaks of this reading only: **Rien ne t’attend dans ce relevé**.
- **From seven rows** in a group, or ten that go on alone, five or eight of them show and the others are behind their number.
- **In one column**, the field for the Chief stays at the foot of the day, and writes after the last messages. When the conversation could not be read, it says so over the field, with **Recharger**, and so does a device that can no longer keep your draft. A message that you send from there opens **Échange**, where its reply comes, unless you turn to something else before it arrives.
- **Without Fleet**, the day keeps its last reading with its hour. It no longer says since when a work waits, nor that others go on.
- **An order that you suspended** is not there, unless something of it still waits for you. Its [project page](#the-page-of-a-project) and the search (**Suspendus**) keep it.
- **Projets**, at the foot of the day or in search (`Ctrl K`), opens [the page of a project](#the-page-of-a-project) directly, with a count when it has proposals or decisions due.
- **À ton retour**, at the foot of the day or in search (`Ctrl K`), groups what waits by project. It then lists what moved since your last reading and what the Chief settled meanwhile. The conversation with the Chief stays beside it.
- **Ce soir**, at the foot of the day or in search, says what stops tonight without you under **Avant de partir**, with **Relancer** when Fleet can retry an order. **Cette nuit** has what goes on alone, and **Fait** the orders closed today. Rows stay in place while you act on them.
- **Travaux finis**, at the foot of the day, in search or from **Ce soir**, groups the closed orders by day and filters them by project. **Charger plus** reads older ones. The title says **Au moins** as long as some are left to read.

## Le Chief

One conversation with the Chief of Staff stands beside **Aujourd’hui**, the page of a machine, the page of a project, **Nouveau travail**, **La commande de Fleet**, **Travaux finis**, **Ce soir**, **À ton retour**, and **Ce qu’il fait pour toi** (from 900 px wide, or 640 px sideways at 560 px tall or less), with its draft, queue, attachments and reading place intact across views. In a narrower window or on a phone, its field stands at the foot of the page and **Échange** opens the whole conversation over it. A work (an order sheet, an agent page or a pull request detail) takes the whole window. When a daemon has no `dialogue` capability, no empty pane is shown beside the day.

- **Checks**, such as an access or a blocked agent, show directly on **Aujourd’hui**, and open at its top until **Fermer**.
- **Ensuite**, under a question on **Aujourd’hui**, names who waits next. Choose a name to put its request first. The rest opens **Ce qui t’attend**, one row per request.
- **Above the field**, one line at most, the first that applies: what stops you from sending and the messages it holds back, or the messages in the queue. A request that begins to wait while its question is out of view has its [card](#the-works-in-hand) there too.

### Talk to the Chief

Write at the bottom of the Chief conversation and press Enter. A message holds up to 8 KiB of text. Its box has one shape, for the Chief and for an agent, empty or not: your words, then a row that ends with the button that sends them. **↵** stands beside that button as long as Enter would send. Between 41 and 150 characters, **Maj ↵ à la ligne** tells how to start a line, where the row has the room. A press beside your words puts the caret at the nearest letter. While the Chief works, its steps and its reply appear as they come. Once it is done, the steps fold under **Étapes**. A step shows the command it ran, never what the command printed: that can hold what you wrote to your agents.

After 150 characters or two line breaks, **Agrandir** opens the message across its column, with the end of the reply above your words. This also works when you write to an agent, including beside an order. Press Escape to return to the same line. On a phone held upright, pull the handle up to expand, down to shrink and down again to hide the keyboard.

A text pasted into a message to the Chief, a message to an agent, or a new work request that holds at least 25 lines or 1,500 characters folds above your words as a single chip (**Texte collé**) with its length, except inside an open fenced code block or when pasted with `Ctrl+Shift+V` / `⌘⇧V`. Press a chip to read it whole, insert it at the caret without replacing a selection (**Remettre dans le message**), or remove it; `×` also shows **Annuler** for six seconds. `Ctrl+Z` / `⌘Z` right after pasting, removing chips or putting a chip back reverses that action while the field still holds the text it left; after any other edit it touches your words only. Folded texts count toward the message limit, stay with the draft across reloads and windows, and leave whole after your words, in the order they were pasted, separated by blank lines. Pasting an image or file alone into a direct message to an agent is refused with an explicit notice, since direct agent messages carry text only; a clipboard that carries both plain text and an image pastes its text there (with the Chief, the image is attached as before).

- **What the Chief knows.** A message in the main conversation goes out with up to 30 subjects in progress, what each one waits for, and the last 10 messages you wrote to agents in 24 hours, with their answers. When the board is busy or takes more than a second, a shorter extract of the subjects goes instead.
- **Following a reply.** A message that you send shows at once with **Envoi…**, until Fleet has it. When that lasts it counts the seconds, then offers **Vérifier l’envoi**, which [never sends again](#the-window). If it is refused, it leaves the conversation and its words come back in the field, before what you typed meanwhile. If no answer comes, it stays there with **À vérifier**, and the field goes on with your next words. It brings the view down to the end of the conversation, also when it waits in the queue. From the end, the view follows the reply. Scroll up to stop following. **Dernier message** returns to the last message. The page of an agent does the same after a message that you send to it: scroll back to its end to follow it again.
- **Older turns.** Every exchange stays open. **Messages précédents** loads more.
- **Your answers.** What you answered to an agent, from this window, a terminal or Slack, stays at its time in the conversation: the question, your words, what became of them. **Lire la demande** gives the whole text of the question. A page holds 200 of them at most, the latest, and says so once it is full. An older daemon does not tell them: those of this window then leave when it closes.
- **Profile.** The picker beside the message chooses the Claude, Codex or Pi profile that answers. If a stored profile no longer matches, Fleet asks you to choose again and never redirects the message to another one.
- **Attachments.** Add files with **+**, drop them or paste them: up to 8, 15 MiB each and 30 MiB in total. This works only with **Ce poste**. Files are copied to `exchange/attachments` in the Fleet data directory, readable by your user only. Click an image to enlarge it.
- **References.** From a PR or a review, **En parler à Fleet** opens the conversation with that PR attached. When sending is unavailable the button reads **Préparer un brouillon**. **M’en parler**, on a check or a decision that cannot be answered here, writes a message for you.
- **Two drafts.** What the window proposes has its own draft, under **À propos de …**. Yours waits, and comes back once that message has left or once its cross has removed it. The two never leave together. A proposal that you changed, sent or gave files to waits under a newer one. A window opens with the draft that this device keeps, and clears it once a message has left with exactly its words, so you do not send it twice. What you typed in a window stays there until that window sends it. The field of an agent has its two drafts too.

While the Chief replies, the send button puts your message in a queue. Queued messages stay on this device. They leave in order, one per completed reply, even while you read another space. Each keeps its profile, reference and attachments. A line above the field counts them and **Voir** lists them. Open a row to read it, or remove it with its cross before it leaves. While nothing can be sent they wait, still in reach. Once Fleet is back, they leave by themselves or the line says why they wait for **Reprendre**. After you reopen the window, the queue waits for **Reprendre** too.

While the Chief replies, the square beside the send button stops the reply, like Ctrl or Command `.`. What was written stays, with **Réponse arrêtée.** under it. What the Chief already did stays done. If nothing was written yet, your words come back in the field when it is empty. The first message of the queue then leaves: remove it first if it should not. An older daemon shows no square.

A `/` at the start of a word lists the commands of the window and the skills of the profile that answers. Type part of a name to shorten the list. A command acts at once. A skill is written in the message, so you can add words before you send it. The Chief runs the skill, or gives it to the agent that must run it. The field of an agent offers the skills of that agent, written as its harness reads them: `/name` for Claude, `$name` for Codex, `/skill:name` for Pi. The list holds the skills installed for your user on the machine of the daemon, not those of a project or a plugin. An older daemon offers the commands only.

To clear the view, open **+** beside the field:

- **Effacer l’affichage**, or `/clear`, hides the settled turns, your answers and what the Chief told by itself, on this device only. The Chief keeps its context. What comes later shows. **Afficher l’historique** brings them back.
- **Nouvelle conversation…** also makes the Chief start afresh, like `fleet fresh`, after a confirmation. When Fleet takes more than 300 ms, the field says so and the **+** turns. Fleet refuses it while a turn runs or while it is paused. Earlier turns stay stored and readable.

### Links in replies

- PR and Linear references become links with a preview. The preview uses the current snapshot and makes no network request. A click opens the page in the system browser.
- Write `owner/repo#42` for an explicit PR. A short `#42` becomes a link only when a repository heading or the snapshot identifies one repository.
- Linear identifiers become links for `PRD`, `ENG` and the team prefixes seen in the snapshot. Ambiguous references stay text.
- A thread slug or id written as inline code opens that thread, even when it sleeps. It must name exactly one mission member of the current snapshot.
- HTML and remote images stay inert.

If [`github.orgs`](configuration.md) is set on the selected daemon, it limits automatic GitHub work, the PR and review views and these links to the named owners. For example, `orgs = ["acme"]` under `[github]`. References to other owners stay text, and recorded messages stay readable.

### What moved

When the window opens, the Chief tells what moved since your last reading: who failed, who went silent, who finished, how many go on and how many did not move, the pull requests that no agent holds, then what was decided for you. The sentences come from recorded facts. No model runs to write them.

- It arrives as a message at the end of the conversation with the Chief.
- **A name opens its agent**, as long as there is one. **A number opens what it counts**, with **Tous les sujets** under them. The pull requests open their sheet directly when one is still open, a list of those PRs when several moved or one has ended, or **Aujourd’hui** when the daemon only gave a count. The agents that Fleet has deleted are only counted.
- **Tranché pour toi** opens from the number of questions settled for you in a message, and keeps what that message held: each one with its answer, the reason when one was given, the agent that asked, and who answered when it was not the Chief. When the Chief only sorted proposals, it gives their number, which opens nothing: **J’ai trié quatre propositions pour toi.** The checks that Fleet opens itself are not counted.
- **Revenir dessus** takes back an answer given to an agent, on that page or in **Ce qu’il fait pour toi**. It opens the agent with a message already started, under the question it is about. Nothing leaves before you go on with it and send it. The agent then gets the question and the answer as that page shows them, and your words. Above 8 KiB their end is cut, never your words. When it has finished or cannot be written to from here, the message goes to the Chief, and the line above it says why. While an earlier message to that agent is still to check, the new one waits. A question that no agent asked has no such button.
- **A subject is told once, by its present fact.** **Son agent s’en occupe** needs a live agent at work on it. **S’arrête là** is for a pull request closed without a merge, or a subject that was stopped: Fleet does not call it finished. A subject that waits for you is told by its request only. Once you have answered it joins the others, with what ended or failed meanwhile.
- **What you read keeps its words.** What ends or fails while the window is open comes as a new message, at its time.
- **What ended is told even when the board no longer has it.** The board keeps what ended for a day, and a hundred agents at most.

**Your first answer, your first message to the Chief or to an agent, or the first agent you open** marks what this opening told as read. Nothing else does: not scrolling, typing or refreshing. A check that you settle marks nothing, nor does an answer whose receipt comes back after a lost connection. What moves after that stays to tell. While Fleet is paused nothing is marked, and if the mark fails the next opening tells the same again.

When you come back after 30 minutes, the Chief tells what moved since that mark. This takes the place of the news you did not act on, except for those of a subject that it does not tell. When nothing ended, failed or was decided since the mark, what waits for you comes back alone. After a long absence it says **Il y a d’autres nouvelles, je te les donne ensuite**: they come with the next opening, once this one is marked.

When a later reading fails, what was told stays, and **Reprise à vérifier** shows in the place of the opening that it could not read. The app asks again at each reading of the board.

An older daemon does not tell what moved, and the window refuses a malformed list. Then the card **Depuis ton retour** appears in the conversation with the Chief. The card sums up the changes by subject, up to 20 facts at a time, and only its **Lu** marks them as read. When more remain, open the detail before **Lu**, which marks that page and loads the next one. A relaunch counts as an attempt, not as a success. Older summaries stay under **Reprises précédentes**.

### Watches and silence

**Ce qu’il fait pour toi** gathers what the Chief settled for you (**Tranché**), the threads and outgoing reviews it watches (**Surveillé**) and how it alerts you (**Te prévient**). Open it with `F`, from the header of the Chief beside **Aujourd’hui** or a machine, from the **+** menu beside the message field, or from search (**Ce qu’il fait pour toi** or **Réglage des alertes**). Your conversation with the Chief stays beside it (or at its foot in one column) with its draft, queue and scroll position intact.

**Ce que je suis pour toi** lists the threads and outgoing reviews that Fleet follows. Two threads that read the same have their project before their name. It appears when there is something to follow, when silence is on, or when you open it from search. You can stop a watch after a confirmation, and the mission keeps running. This window has no form to start one. Fleet keeps at most 100 watches.

The folded line names what needs a look:

| Label | Meaning |
| --- | --- |
| **Suivi à vérifier** | The thread is missing or failed, or a review follow-up needs you |
| **Échéance dépassée** | The deadline passed without proof of an alert |
| **Échéance sans alerte** | A deadline is coming but silence is off, so no alert will be sent |
| **Envoi d’alerte à vérifier** | Fleet reserved an alert without proof of delivery. It is not sent again from here |

**Alertes** holds one setting, the coordinated silence (**Silence coordonné**). It is off by default. To reach it, search for **alertes** or **silence**.

- With silence on, the daemon and the Herdr mod hold back ordinary questions, reminders, proposals, trust requests, PR changes, thread events, recaps and progress. Existing cards still update.
- Budget, spend, unknown effects, routine incidents, failed reviews, stopped automatic fixes, daemon health, direct replies and review deliveries to teammates still arrive.
- Deadline alerts need silence on. Fleet sends one alert per conversation and deadline when the watched thread is blocked in the last hour before it, even while paused. It tries again only when it knows that the alert did not leave.
- Held digest items stay pending and can leave once you turn silence off.

Update the Herdr mod before turning silence on, since an older mod still sends its own alerts, and check that local notifications reach you. The window itself sends no ordinary notification. A phone [can ring](#turn-on-the-alerts).

**Reminders cannot be postponed.** The daemon cannot store a wake time or wake on a new risk, so a snooze kept in the window could hide one. Stopping the watch is the explicit way out.

## Decisions

The question is the title of its request. A small line over it says who asks, for which project and since when. Its reasons are under it, then its answers, then one button.

- The question shows alone when one sentence of the text is clearly it. When no sentence is, or when the text holds two questions, the title says who waits and the full text is under it.
- What waiting costs is beside the reasons, or under them in a narrow page.
- Picking an answer never sends it. The button says what it sends, like **Envoyer « Griser le bouton »**, or what is missing. It stays at the foot of the page, on a phone once there is something to send. There it comes over the answers, and a finger that was on its way to one of them sends nothing. What keeps your answer here is said beside it, like how many characters are too many, and so is the question once its title is out of view.
- No answer leaves while its question is out of view: the button brings both back first. In a window too low for the two together, the question comes back once and the next press sends. The review of linked answers follows the same rule for each of its questions: where they cannot all show, they come back one after the other.
- The recommended option comes first, marked **Conseillé** with its reason. It is never selected for you.
- **Autre réponse** opens a free answer on a single-choice question. When you picked an option, add a note with **Ajouter une précision**. They are one text: picking an option turns the free answer into its note, and **Autre réponse** turns it back. A note never replaces the options a multiple choice requires. An answer never goes to the Chief, and a message never answers a question.
- A documented deadline is written over the question, in local time, and says when it has passed.
- Some questions compare two images at the same scale. They are beside the answers, each under its name. In a narrower window, each one is above its answer. You can enlarge them without choosing. If an image is missing or does not match its digest, the text choices stay available.
- [Linked questions](cli.md#linked-questions) go one after the other with **Continuer**. Choose **Relire** to check every answer next to its question. **Modifier** takes you back to that answer. Fleet sends the answers together only after you confirm. If a question changed, none leave. The Herdr card only points to this window for them.
- Another request, another space or another page sends nothing. Your draft stays on this device, with the question it answers.
- A request that cannot be answered here, such as a check, a watchdog or a group of failed threads, has a button for its window when there is one, and **M’en parler**.

The button reads **Envoi…** until the daemon has your answer. When that lasts, [what it waits for](#the-window) shows beside it. The next decision then takes the place by itself, its button under the pointer that pressed the last one, with **Réponse remise** over it when every agent has your answer. When one sleeps, a sentence over the question says so, and changes in its place once it wakes up. What you press at that moment was for the one before: a press that begins in the first 300 ms does nothing there, nor Enter or Space on a button or choice for 400. The answered question stays in the conversation: on one page, right under the next request. It says which agents have your answer, which ones will get it when they wake up and which ones cannot be reached. A send that is refused or uncertain keeps the place until you settle it: it names the answer that left, even once the window opens again, and **Vérifier l’envoi** asks Fleet for its receipt and sends nothing.

If the question changed meanwhile, Fleet refuses the answer. The request then shows the question as it is now, says what you had answered and marks the words that changed. Nothing stays picked: pick again, or bring back what you wrote with **Reprendre mon texte**. Among linked questions, each one is marked as added, removed, changed with both versions, answered elsewhere or unchanged, and waits for your review. Compatible drafts carry over.

A question that waits for nothing any more leaves by itself. If you had picked or written something, opened it from **Toutes les demandes**, or if the pointer is on it, it stays with the answers that it had and says who answered it, when and what, or that its agent took it back. When the reading leaves requests out, it may still wait: **Toutes les demandes** holds it.

Limits: 4,096 characters per answer, its choices included, and 7,800 UTF-16 units per recipient, for all its answers. The question says how many characters are too many, even when they are only choices, and its button waits.

### Lists that go further

The window shows a summary. Three lists read more, only when you open, continue or reload them. Each needs a daemon that offers it to the owner.

| List | Shows | What you can do |
| --- | --- | --- |
| **Toutes les demandes** ([protocol](protocol.md#owner-queue)) | Every unknown effect, open question and proposal, beyond the limits of the summary | Open a question that can be answered here. [Decide a proposal](#decide-a-proposal). Others show their ids and the `fleet context` command to run on the host |
| **Accès** ([protocol](protocol.md#access-checks)) | Configured repositories that Claude Code does not trust yet: project, rank and a short reference, never a path | Copy the `fleet config show` command to identify the repository. Grant trust in Claude Code, then choose **Vérifier à nouveau** to refresh the list |
| **Terminaux** ([protocol](protocol.md#blocked-agents)) | Open sessions observed as blocked, with their rank, opening time and a short reference | Check the terminal on that machine, then choose **Relever à nouveau**. The list cannot tell what the agent needs |

The first one opens at the end of **Ce qui t’attend**, and from the search. The last two are on [the page of the machine](#the-page-of-a-machine), and the search leads there too, as **Accès par dépôt** and **Agents bloqués**.

- What could not be read is counted apart, even when the entire configuration is unreadable. It is never shown as trusted or as not blocked. **Aucun agent n’attend dans un terminal** appears only when every open session was read.
- If the phone cannot sign the first reading, you can retry it in the same section.
- Under hc a row reads **Vu bloqué ou en erreur**, because hc reports both the same way.
- **Toutes les demandes** expires two minutes after its first page, or when an entry changes. Choose **Recharger la liste**.
- Reading these lists decides nothing. Only a proposal that you confirm is approved or rejected. They live in memory: a refusal, a failed board reading, a daemon restart or another machine erases them. Drafts and receipts are not affected.

### Decide a proposal

An [action an agent asks for](concepts.md) waits as a proposal. Open it in **Toutes les demandes** to read what Fleet will receive: the action, each argument, and what Fleet checks again before it acts. The summary comes from the agent and nobody checked it. A character that would not show, such as one that reverses the text, has its code in a frame.

- Choose **Approuver** or **Refuser** after the arguments, or press **1** or **2**. Neither is preselected. Enter opens a separate confirmation with **Annuler** focused. A refusal needs a reason and takes an optional note of up to 1,000 characters. This device keeps both if sending fails or Fleet restarts on the same database. Reopen the proposal and choose **Refuser** to find them again.
- Fleet decides a proposal once. If the reply is lost, the window reads the proposal again and says what became of it. It never sends the decision twice. If the proposal still waits, it closes: reload the list before you decide again.
- **La proposition attend toujours** means that nothing was decided. When Fleet refuses to apply it as it is, the file it changes may have moved since: ask the agent to propose it again. `fleet context --proposal <id>` on the host reads the proposal and decides nothing.
- Approving a configuration or a project makes Fleet reload it or restart. A restart erases the list. If Fleet wrote it but does not use it yet, the window shows the reason that Fleet gives.

A daemon that does not give all of `item`, `approve` and `reject` to the owner shows the ids alone. An unknown effect is still settled on the host. When the reading names the proposal, its request gives the commands to copy. Read it with `fleet context --proposal`, check the result at the source, then tell Fleet whether it succeeded or failed with [`fleet settle`](cli.md#fleet-settle-proposal-id-donefailed). **Vérifier** reads the board again. It never repeats the action.

## Orders

[Orders](cli.md#fleet-order-start-fleet-order-show-and-fleet-order-abandon) ([protocol](protocol.md#orders)) appear on **Aujourd’hui** while they are open (a suspended one only when something of it still waits for you), on their [project page](#the-page-of-a-project) (including suspended orders), in **Travaux finis** once closed, and in **Ce soir** when they need attention before the night. Each one opens its [sheet](#the-sheet-of-an-order).

- The state of an order is two or three words and a sign, and its sheet says the same in a sentence. A ring with an arc goes on by itself, and one at a time turns. An orange sign waits for you. **Au terminal** means that the agent needs you there. Fleet cannot read the prompt. Red is stopped until you free it, and says by what: **PR fermée**, **Sans contrôle**, **Relecture en panne**, **Agent perdu**, or **Bloqué** when its agent was woken several times and brought nothing new. Grey needs nothing from you, but for two of them: with **À l’arrêt** Fleet's own command no longer runs, and with **En pause** the order waits until you run `fleet resume`.
- Under an order that you can merge or arbitrate, one line names what nothing proves, the gravest first, as [the foot of its sheet](#the-sheet-of-an-order) does. An orange sign says that one of them is worth a look before. It holds nothing back: you decide. Once merged, the line says how the checks that GitHub does not require were when Fleet saw the merge.
- With **Avec le Chief** the agent of an order asked something. The Chief answers it, or hands it to you: it is then counted, and waits for you since that moment.
- When Fleet's own command no longer runs, the orders that need it stand still. **La commande de Fleet** stands first on **Aujourd’hui** and counts for one however many it holds. Its page names the machine and the file that is gone, or the last error, and gives the update command for how this Fleet was installed (or all three [ways of installing it](install.md#update) when the daemon is older or the install is unknown). It also puts back a file that Fleet's own copy has lost, without a newer version. The orders that it holds are named together under **À l’arrêt**: each one starts again by itself, and **Voir ce qui bloque** on its sheet or under the bar opens that page.
- A remark is what a review found and did not grade as serious: it holds nothing back ([ADR 0072](adr/0072-a-review-blocks-by-what-it-found.md)). Wherever you can merge an order, its sheet counts the ones that the last reviews left, and **Relecture** has each of them.
- **Travaux finis** has the orders that ended, **Fusionné** when the PR is merged, else **Abandonné**. One merged before its checks passed or its review was given keeps a dash there. **Charger plus** reads 25 more.

The orders are read from any space. A daemon that can tell of a change does it at once, an older one is asked every 20 seconds. When a reading fails, the last one stays, with its hour. **Relit la PR** on a line says that Fleet has to read that PR on GitHub again before it knows more. You merge on GitHub, never here.

When the daemon lets you act:

- The Chief can write an order for you ([ADR 0060](adr/0060-the-chief-writes-an-order-and-the-owner-starts-it.md)). It shows whole in its reply, with the reserved names it writes as a path, and nothing starts before **Lancer**. Then **Voir l’ordre** leads to it.
- **Nouveau travail** starts one from a sentence, with `N` from any page. Name the project there, as a word of its own: the page says that it read it, and starts the work in it. When the sentence names none, or more than one, the page asks you and starts nothing. The project that you take in the list wins over the sentence.
- That page lists the files and folders that no order of the project may change, then says which of them the request names ([how a name counts](cli.md#fleet-order-start-fleet-order-show-and-fleet-order-abandon)). You can start it all the same. The name of the work comes from the first words of the request, and you can change it. What you typed stays after a refusal, when you go elsewhere and when the window closes. You can leave the page while the work starts: once back there, you read what came of it.
- The words of an order that goes on lead to it, and start nothing. An order that is only close to what you write is named beside the button, and you can start yours all the same.
- Under the request, **Résultat attendu** and **À ne pas changer** take one sentence each, if you want. The agent reads them with the request, and they cannot change once it started. An older daemon takes none: the two fields are not there.
- **Suspendre…** asks why, then [Fleet starts nothing more for the order](cli.md#fleet-order-suspend-and-fleet-order-resume). Its line says **Suspendu** and the agent shows your reason. It no longer waits for you. **Reprendre** takes it up where it is.
- **Relancer** starts a stopped order again. When its agent can take messages from this window, you can give it a hint before it restarts. A failed send keeps your words. If only the restart failed, the agent already has the hint. If work advanced while you were writing, you can send the message alone or discard it.
- On an order to arbitrate, the card beside its agent's words gives three ways out: **Faire corriger** sends a message to the agent for another version, **Faire vérifier** starts one more review of the present version by another model than its agent's, and **Écarter l’objection** (**Accepter cet écart** when the result contradicts your request) sets it aside on this device only so you can merge on GitHub. **Abandonner…** asks why, then leaves the agent, the branch and the PR as they are. What you wrote there, or under **Suspendre…**, stays until it is done. On a phone, the menu of its work in **Aujourd’hui** has **Reprendre**, **Suspendre…** and **Abandonner…** too.
- An order that you act on stays on the page, whatever the list puts first since. Read another one meanwhile: once back, its button still says for how long. If its reply is lost, the window looks for the act in what Fleet has before it says **Pas parti**.

### The page of a project

Open a project from the foot of **Aujourd’hui**, from its name on an order sheet, or from **Chercher** (`Ctrl K`). Each name counts its proposals and decisions. A project can still appear after it stops taking new work. Open a work under **En cours** or **Finis** and Escape takes you back to its row. Another Escape or **Aujourd’hui** takes you back to the day.

- **Étapes** and **Réservé** show the [rules of the project](cli.md#fleet-order-workflow-project). Etabli sets the minimum. Under **Code**, write one instruction per line, up to ten. The field marks the part of an instruction past 300 characters. Add up to five steps. After **Retirer**, **Annuler** or Ctrl Z (Cmd Z on Mac) brings a step back for six seconds. Inside a field the key still undoes typing.
- **Revoir** shows what goes and what takes its place. Only **Enregistrer** writes the file. Ctrl Enter (Cmd Enter on Mac) does each in turn. A draft stays on this device. If another window changed the file, compare with the current version before saving again. Only new work takes the new steps.
- **Appris** shows what came back in recent work. **Ajouter** puts the proposal in the draft. **Écarter** sets it aside without saving your other changes. **Ce que tes ajouts ont changé** counts how often the problem came up before and after each addition.
- **Analyse des traces** shows what a model found in the traces of the last orders ([study](cli.md#fleet-order-study---run----start-improvement-id----dismiss-improvement-id----experiment-improvement-id----record-file-file)): each improvement with its cause, the quotes and the whole request. Above them it says what the study read: its orders by project and by agent, and how much of their traces. Each improvement names the orders it rests on, and one of an earlier study stands under what that study read. **inconnu** is what a study did not keep, never zero. **Lancer** starts it, **Écarter** sets it aside. A study starts by itself when ten closed orders have new evidence, including owner corrections, or with **Analyser maintenant**. An improvement of Etabli's rules goes through an agent, not an order: it stays in **En cours** with what that agent does until its PR is merged, even when the agent is over, and counts for you once that PR is ready, the agent asks or is over. Once the agent left the board, only **Analyse des traces** tells where it was started.

### Follow an improvement

Open **Travaux finis** (from the foot of **Aujourd’hui**, **Ce soir**, a project page or search) and select an order. On its sheet choose
**Noter le résultat** or **Corriger le résultat**.
Record the main cause and any later PR. For an abandonment you can confirm
which order took over. The suggested links need your judgement.
The [phone example](screenshots/factory-outcome.png) shows how to report
a defect even when you do not yet know the cause.

On the project page, under **Analyse des traces**, check the measure, the evidence and the cost before you
edit the brief or choose a reason to set the proposal aside. You can compare
variants from the [owner terminal](cli.md#test-a-proposal). Inspect the
imported result here before deciding whether to include it in the brief.
In the [example study](screenshots/factory-study.png), one order has
incomplete traces. Expand **Mesures** to see how many orders contributed
to each measure.

The **Projets** badge includes pending proposals and decisions due for
confirmation or review. An ended agent can still have an open PR. The owner
count includes that improvement once, even if a merge check is also due.
On a read-only screen, the list gives the title and ID of each decision
to look up with `fleet order study` in the owner terminal.
Use **Voir le suivi** to follow a decision. A merge leaves the proposal waiting
for **Confirmer la mise en service**. Use **Dresser le bilan** once you have
observations and **Revoir le bilan** to correct them. A finding of harm asks
you to consider a rollback. A missing work record keeps the result unknown.
If another device saved a newer revision, the form keeps your text and refuses
to overwrite it. Review the change and reopen the form. Offline controls
wait for the connection.

Under **Appris**, **Suivi des règles** shows recent use, recurrences, free space
and suggestions that could not fit. **Retirer du brouillon** changes the
draft alone. Review the diff before saving. See [how Fleet chooses comparable
orders](factory.md#read-the-numbers).

### The sheet of an order

On the left, what the change is worth. On the right, who works on it and, at the foot, what is left to you. An order that you start opens here, and so does one that the Chief names, on the step it speaks of. Opening an order from **Aujourd’hui**, its project page, **Travaux finis** or **Ce soir** shows its sheet full-width at once. Going back returns the keyboard to its row.

- **At launch**, the plan shows how long Fleet has been starting the agent. When the agent arrives, the next line says what it is doing. The first version appears as soon as it arrives.
- **Question** stands at the top of the sheet whenever the order's agent waits for your answer. You answer it directly inside the sheet. On a phone held sideways, the question and its reasons sit on the left and the answers on the right when there is room. If a question arrives while you are reading lower on the sheet, **Aller à la question** stays at the foot and takes you back up to it. If the question is answered or withdrawn elsewhere while you are writing, the sheet says so, keeps your draft on screen and moves focus to the title. Returning to **Aujourd’hui** restores the focus and scroll you left.
- **Version 4 est là** keeps the files, checks and review you are reading in place. The agent and the status keep up with the work. Choose the notice to read the new version from the top. A commit without a new version says **Un nouveau commit est là**. Before you can merge or settle an objection, the button at the foot takes you to the change first. When you return to the sheet, it shows the latest version.
- **The steps** stay in sight over the left side. They say where the order is and lead to the part of each one: **Changement**, **Contrôles**, **Relecture** and **Fusion**, after **Résultat** when you wrote what you expected. Before a first version, **Plan** and **Code** stand in the place of the first two. The one you read is highlighted. When GitHub or a reviewer refuses a version, that step is red and has what was found, and **Changement** is under way again. What Fleet reads once more, or what a new version puts in doubt, is grey until it is sure again.
- **Ce qui bloque** comes first when the order stops. It reads the structured hold (`held`) from the daemon (kind, machine, missing file or reviewer command, and install kind on a Fleet command outage) and falls back to the sentence for an older daemon or an unknown kind. It names the cause, the evidence Fleet has and when it read it. **Reprendre** lists the ways out in place of **Fusion**. The checks, the review and the files stay below. When a command is needed, **Copier** takes the whole line, even on a phone where it scrolls sideways. **Vérifier** reads the order again. For a reserved file, check the exact path before allowing it.
- **Résultat** shows before and after captures on computer and phone widths (`B` switches **Avant** / **Après**), framed on the vertical band that changed with a toggle to show the whole page, and **Essayer la démo** when GitHub reports an active preview deployment. Clicking or tapping a point on **Après** places a numbered correction kept as a share of the picture with its commit, numbered and sent in the same message as line corrections, and reopening at the width where it was made; if a later version changes the commit or picture, the point says so and never leaves for an unseen version. On a phone, a computer-width picture slides sideways under the finger while a phone-width picture fits. When no picture is present, the section plainly shows the recorded checks or expectations instead; an unreadable image never hides the rest. Under **Résultat**, each sentence you wrote at the start also appears with what the review says of it ([ADR 0065](adr/0065-an-order-shows-its-owner-what-they-expected.md)): **montré** and where, **contredit**, or **non vérifié**. Rare actions (adding manual observations, sharing captures, publishing checks, requesting review) open from **…**.
- **Changement** has the files of the version, read one by one as on the [page of its agent](#read-and-write-to-a-thread). Its step counts what is left, **3 à lire**, then **tout lu**. When its agent pushed since the version that the checks and the review are about, a line names both. When that reading is not there, a link leads to the files on GitHub. **Travaux voisins** names the other live threads and open PRs that change [the same files](cli.md#fleet-order-plan), with these files, and says which of them the PR of a thread has when it is not all. It also says when Fleet could not read all of them. It holds nothing back: you decide which one goes on.
- **Brouillon** lets you inspect a started agent’s worktree on demand before its first push — under **Code** on an order sheet, discreetly beside the published change while the agent writes a later version, and on the page of any agent with a worktree on whichever machine the window is connected to — when the daemon offers `desktop.agentChange` ([protocol](protocol.md#draft-worktree-change)). Opening reads once (never polling), shows the file count, added and removed lines, **pas encore commité** when uncommitted changes exist, the read time, per-file notices for secrets (name only), binary files, oversized files and partial listings, **Lire la suite** for further pages (each page is its own snapshot, and **Relire** starts over from page 1), and **Relire** without moving the open file, scroll position or focus; closing cancels any in-flight read, and drafts carry no read mark, judgement, merge or GitHub line comments and never persist file text locally.
- **Contrôles** has the checks one by one, what failed first, then what GitHub does not require. Press a failed check (required or optional) to read the failing step and the end of its GitHub Actions log in place on demand, once per commit (and per run on a PR sheet; reopening after a moved commit or unavailable log reads again once), with **Copier**, **Ouvrir sur GitHub** and a compact address copy. The link opens the daemon's check address when it has one; on an order, states without a check address (including when Fleet is cut off) link to the PR's checks page on GitHub (`<pr>/checks`), and on a PR sheet they keep the row's address. When several failed checks share a name (or the check list is partial), a PR row whose address differs from the Actions log says so and links to its own address, and an order notes the shared name. Non-Actions checks, empty logs, expired or unreachable logs (**Réessayer**), moved commits and unavailable logs each say so in place; an older daemon without `desktop.checkLog` or an order without a known PR repository, number and full commit keeps plain rows. **Preuve plus faible** says that the base branch [requires no check](factory.md#when-the-base-requires-no-check): the ones that ran on the PR count instead. It names the files of the CI that the PR changes.
- **Relecture** has what the reviewers found, and its round from the second one on: **Relecture, tour 2**. The Chief, who answers an agent in your place, can lift a serious objection that way: a line says so there. After the last round of a review, an objection that only its agent answered waits for you: the line says **Une objection**, or how many, and the sheet puts **Une objection à trancher** beside the agent's words with the serious findings, their round and version, a link to what changed since, and what the agent answers as plain text that nobody checked. While that version is still checked, the card shows the findings and the foot says **La fusion attend les contrôles et ta décision**. Nothing is chosen in advance and each way shows its consequence before its own button: **Faire corriger** sends a message to the agent with a receipt saying whether it takes it right away or at the end of its turn, **Faire vérifier** runs one more review, and **Écarter l’objection** (**Accepter cet écart** when an expectation is contradicted) unlocks **Fusionner** on this device only for this exact version and review round, forgotten on a new version, round or running review ([ADR 0068](adr/0068-an-objection-that-only-its-author-answered-waits-for-the-owner.md), [ADR 0069](adr/0069-fleet-desktop-shows-one-sheet-for-each-work.md)). **Revenir dessus** takes the choice back. **Aller à l’objection** at the foot closes the exchange and focuses the card, never a choice. A merged order goes on saying in **Relecture** that only its agent had answered.
- **Parcours** shows the plan, the time spent and the number of versions. **dit par l’agent** marks what Fleet did not check itself.
- **Its agent** has what it does now and since when, then its last words. **Travaille encore** says that it goes on with something else, once nothing more is asked of it here. Write to it under its words, as on [its page](#read-and-write-to-a-thread).
- **Échange** or `T` opens and closes the thread. Messages, versions, checks and review results appear in time order, with the latest at the bottom. On a phone the thread fills the page. Even when the agent is gone, you can still read what happened to the order.
- **Un nouveau message** appears if you went up to read. Press it to reach the first new message. At the end, a long answer stops where you can read its first line.
- **The foot** says where the order is and what the decision stands on, and has one button at most, the one that the order waits for. When the order stops, a small screen shows **Choisir comment repartir** there, which leads to the ways out, and each of them waits for its own reply. What else you asked waits for its reply in the foot, a suspension or an abandonment too: the button says what goes on, a line over it for how long, and why when it did not leave.
- **To merge,** the foot says what is proved, then names what is not: an expectation that the review contradicts or did not see, a test file that the change deletes or keeps from running, a change of the CI, an objection that the Chief lifted, a base that requires no check, an optional check that failed, still runs or was not read, the remarks and the files left to read, and what only the agent says. Each name leads to its place, and none holds the merge back. **Prêt, à regarder** says that one of them is worth a look before. **Fusionner #241 sur GitHub** opens the PR, where you merge it. The button then says **Attend GitHub…** for a minute, and opens the PR again if you press it.
- **Once it is merged,** the ring closes, and the foot names what the merge did not wait for. **Suivant** opens the next work that waits for you and closes the tab of this one. **Fermer l’onglet** only closes it.
- **An older reading** says its hour in the foot: **Prêt, d’après l’état de 08:45**. When Fleet gives the order no more, the button opens its PR and no longer says to merge it.
- **Autres actions** has what else the order can take, and **Temps et jetons**, the time and the [tokens](factory.md#what-an-order-costs) of each step, where **au moins** says that an agent did not tell all of them. **Voir son travail** opens the page of its agent. **En parler à Fleet** puts the order and the part you read over the message field: the Chief gets them with your words, and reads the evidence itself.
- **From 1,240 px,** the checks and the review stand beside the change, once one of them has something to say or you have to decide.
- **In one column,** under 900 px, or under 640 px in a window at most 560 px high, the agent comes under the title. The steps slide sideways, and the files of the change are folded.
- **A small foot,** under 900 px or in a window at most 560 px high, is one line that opens, with the button. Before a merge that line has what nothing proves, in a few words. The button beside it opens the exchange, over the page in one column.
- **Without a connection,** the sheet says why and of when it is, and nothing on it tells that work goes on.

## Observed agents

After ten minutes without a sign from a working agent, its page shows when it last moved. **Relancer** sends the message shown there to that agent. On the computer, **Ouvrir son terminal** shows the session when the host offers it. A blocked terminal needs an answer there.

**Tous les sujets** holds every agent of the reading once, also those that sleep or have finished. It opens when you ask for it: from the menu of the machine, the search, or a list that a number opened, taking the whole window.

- Its groups are **À toi**, **En échec**, **Sans activité**, **Au travail**, **Fini** and **En pause**, then **Autres activités**, which belong to no mission. **En pause** is an agent that sleeps, that waits for the Chief, or whose terminal waits.
- A row is a name and what it does. An agent that waits for you says its question there when it is short.
- There is no filter. The search finds a name.
- Rows open one after the other, and the list keeps its place. Opening a row shows the agent over the list, and Escape gives the list back.
- What a number counts opens in the same list, and nothing else. An agent that left the reading keeps its row, which says so.
- A row and the page of its agent give the present fact beside the name, by the first rule that matches:
  1. It waits for you: its terminal is blocked, or it asks a question that the Chief does not decide.
  2. It is done: its work is over, or its pull request is merged. The work is in the branch, so an agent that fails after the merge stays done.
  3. It failed: the agent, its checks, or a conflict that its pull request shows.
  4. It is silent: **Sans activité depuis 14 min**, once it has given no sign for ten minutes.
  5. It is done: its pull request is ready to merge, and its terminal is not at work.
  6. Else it is what Fleet sees of its terminal: **En cours**, or **Actif au relevé** when the reading is late.
- When a rule before the fourth one gives the fact, a silence stands beside it: **CI en échec · Sans activité depuis 14 min**.
- Neither the [note](cli.md#fleet-note---text-text----clear) of an agent nor the phase it [announced](cli.md#fleet-activity---json-report) takes the place of its present fact. The search and **État et liens** say the phase apart: **Phase annoncée · Tests**.
- The state of a pull request carries its hour while GitHub does not answer: **CI en échec à 08:10**. What Fleet reads in a terminal stays as it is.
- An empty list does not prove that all work stopped. **Voir les agents bloqués** checks the open sessions when the daemon offers it.
- Only a row that matches exactly one thread opens a page. Fleet checks the daemon, the thread and the session again at each refresh, and never substitutes another agent.

### Read and write to a thread

The page of an agent takes the whole window, centered in one readable column for its messages and field. You open it from its name, and Escape or **‹** returns to where you came from, keeping your place.

- **Its page** has its name and its state, then one line that folds its work: **18 min de travail, jusqu’à 08:35**. Under it is the whole text of its question with its images, or the last thing it said, then what it says since and what you wrote to each other. A question stays there once it is answered, until its agent asks again. The last thing it said stays when it asks. When the agent also says in its terminal the answer it gave you, word for word, the page shows it once. The same answer in other words shows like anything it says.
- **The fold** holds its mission, what it said before, what was typed in its terminal and what other agents told it. What came after the text of the page opens under that text, and the line says **Travail depuis 08:35** when nothing is older. **Messages précédents** loads older ones. It skips tool contents and internal reasoning, and says when history is missing.
- **It is read** when it shows and when the thread moves, and every two seconds when you opened it. What comes never moves what you read, except a question that takes the place of the one before: it shows from its first line. `J` and `K` read an agent once you have stayed on its name for 150 ms.
- **A question is answered in one place.** A thread that waits for you shows its question and **Y répondre**, which opens it on **Aujourd’hui** (a digit picks an answer directly when the question has choices).
- **A finished thread** has a page too: its state, its pull request, its last words. Nothing can be written to it, and a draft left for it does not keep its page when you come back. Its field, **Demander une suite au Chief…**, writes to the Chief about it. A message that you had not sent when it finished waits on its page. **Le reprendre avec le Chief** moves it to the field for the Chief, where you send it or remove it. When this device cannot keep it there, the thread keeps its copy. While a message about the same question is on its way to the Chief, it waits.
- **Its pull request** is under these words: its state, its title, one sentence on its checks where a failed one leads to its own page, then **Changement**, its files. The PR is read when it shows, when it gets a commit and when its state moves, then every five minutes while it shows, for what its state does not tell: one check that ends among others, or new commits on its base. One line with its state and its link to GitHub remains when the PR is merged, closed or not yours, or when the daemon is older. The description, the comments and the demo live on the PR’s own sheet.
- **Changement** is read file by file. Each file is **à lire** or **lu**, and the words beside the title count what is left. `L`, or **Marquer lu** under the lines, marks a file, folds it and goes on to the next one. `L` marks nothing that did not show: from elsewhere, or on a file whose lines are folded or out of view, it leads to them first. On a folder it takes the first file to read there. A file is read for one version of it: once its changes are others, it is to read again. A press counts for the changes that were there when the pointer or the keyboard came: when others took their place since, it leads to these and marks nothing. When its patch was cut, each commit puts it back, and so does another base branch, because nobody saw what changed past the cut. **Remettre à lire** takes the mark back, and this device alone keeps the marks.
- **Depuis ta lecture** appears beside **Tout** when a pull request moved to a new commit after its whole change had no file left to read (every page loaded, not truncated — the same condition as **Plus aucun fichier à lire**), on a daemon that supports `desktop.sinceRead`. Scrolling or marking only part of a change never records a commit; opening a sheet records one only if every file of the new commit is already marked read. The sheet starts on **Tout** and does not remember the choice across sheets; switching back and forth keeps your reading place. Steps, the merge footer and the unread count over **Fusionner** always come from the whole change in both views. **Depuis ta lecture** uses the same file-by-file list, marks and line remarks, paged by 20 with **Fichiers suivants**, behind the delayed loader, with **Réessayer** when out of reach. Marks share the version key of the same file in **Tout** in both directions (up to four unloaded pages of **Tout** are checked silently first before offering a mark, without affecting **Fusionner**), and files no longer in the diff carry no read mark and appear neutrally as **plus dans le changement** once the whole list is known. In linear mode, removed lines open no line correction, and corrections whose line is outside the delta stay above the list as **pas affichée ici**. After a branch rewrite, a line notes that only files whose own change differs are listed with their full patch against the base, and hunks without line numbers show no line number and offer no line remark. When the earlier commit is no longer in the pull request, the sheet says **La version que tu avais lue n’est plus dans cette PR.** and brings the whole change back at its place. An incomplete comparison says so, and an empty one offers **Voir tout** one press away. Older daemons and unread pull requests show today's page unchanged.
- **At first** every file to read is unfolded from 2,200 px, the first one from 1,200 px, none below. A window that gets narrower folds none of them. Over twelve files they are by folder, and one at most is unfolded until you unfold others. What a tool wrote comes last and is not to read: lock files, snapshots, minified and generated files. **Fichiers suivants** reads the next 20 files.
- **The lines** have their numbers, and slide sideways while the page stays. The sizes come from the lines that show: **au moins** says that some are missing. A file whose lines are cut or missing says **extrait**, **image**, **renommé** or **sans aperçu** in place of its size, and leads to its place on GitHub. Fleet does not have the lines that did not change: it says how many there are.
- **To correct a line**, click or tap it while its agent can receive a message. On the keyboard, use `J` and `K` to move between changed lines, then `C` to write. The box opens beside the line on a wide order sheet and below it elsewhere. Enter starts a new line. Escape returns to the code. Each correction holds 1,024 characters. A longer one stays with the others until you shorten it.
- **Renvoyer** sends all the corrections in one message, with an optional note. You can also press Ctrl+Enter or Command+Enter. On a phone, tap a number to reread a correction or the message button to add the note. While corrections wait, the tab says **À renvoyer** and the order sheet hides the merge action. You have six seconds to undo a removal with **Annuler**, Ctrl+Z or Command+Z outside a field.
- **This device keeps your corrections** across tabs and restarts. A new commit waits while you write. If Fleet cannot find a line again, its correction stays above the files and you can still send it. After you send, the next version shows which lines changed, stayed the same or disappeared.

To write to a thread:

- Press Enter to send, up to 8 KiB. Fleet types the whole message into the agent's terminal at once. Claude takes it while it works, Codex and Pi when their turn ends. Above 6,000 characters it types a reference, and the agent reads the message with it. An agent that sleeps is woken to read it.
- **Envoi…** shows until Fleet has the message, then for how long when that lasts, with **Vérifier l’envoi**, which [never sends again](#the-window). You can go on typing. When it could not leave, your text is back in the field, before what you typed meanwhile, and the line above says why. **À vérifier** means that no answer came: the message stays there, and the field goes on with your next words until you check it. **En file** means that Fleet accepted it and the agent does not have it yet, **En file · l’agent finit d’abord son travail** that Codex or Pi takes it when its turn ends. **Remis à l’agent** means that the agent has it, **Répondu** that it answered. An answer does not prove the result.
- The message and its answer appear on the thread page and in **Échange** on its order. Sending takes you to the end and leaves the field ready for the next message. Fleet keeps them apart from everything it shares: the journal, the log, Slack and the other agents only get a reference. The agent's terminal and session file show them, like anything you type there, and the [watchdog](superagent.md) reads that terminal if you turned it on. Its report can repeat what it saw there. While Fleet types the message with herdr, any account of that machine can also read it in the list of processes, because herdr takes the text as an argument.
- The Chief reads the last 10 messages you wrote to agents in 24 hours, with their answers, in its own terminal and when you write to it here. Its terminal and session files then show them too. A run started from Slack, on a schedule or by another agent never gets them, and the Chief is told not to copy them elsewhere.
- Only mission threads have a page. Older daemons offer direct messages without the transcript. The page stays when the thread falls asleep and when it wakes. When the connection is lost, or while Fleet is paused, you go on writing there: only the sending waits. When the thread leaves the reading, the page keeps what you read and your draft, and nothing can be written there. When Fleet restarts or when the thread has another session, a page that you opened, or where you write, does the same until you open it again.

**Ouvrir son terminal**, behind **Détails**, asks Fleet to show the terminal of the agent in herdr, on the machine that the window reads. The window of herdr does not come to the front by itself. When this agent has no open terminal, its page says so. A phone does not offer it, nor does a thread without a session.

**État et liens**, behind **Détails** too, separates what Fleet observed from what the agent [declared](cli.md#fleet-activity---json-report): terminal state, phase, dependencies, PR, and the last verified result of that thread with its revision. **Succès observé** means that Fleet saw the result but does not know when it completed.

## Your pull requests

Your open pull requests appear on **Aujourd’hui** under the gesture they wait for (**Fusionner**, **Relectures**, **Débloquer**) or under **Sans toi**, and are searchable via **Chercher** (`Ctrl/⌘ K`). Partial PR coverage (`N PR lues sur M`) is reported under **Lectures** on [the page of the machine](#the-page-of-a-machine).

Select a PR — from **Aujourd’hui**, the search, or an open tab — to open it as a work on the same sheet as an order (with an older daemon that lacks `personalDetail`, the sheet opens in snapshot-only mode with its GitHub link, revision, results, review request, and Chief handoff):

| Section | Content and limits |
| --- | --- |
| **Le retour** / **Relecture** | The last 20 general comments and the first 20 review threads, with 5 comments each, cut at 750 characters; **Confier à un agent** (up to 4,096 characters) or **Demander une relecture…** (1,200 bytes) when ready to announce |
| **Résultat** | Shown when linked Fleet proofs exist for this commit: before/after captures, picture point corrections when a live mission agent listens, and full checks |
| **Changement** | File-by-file reading (`L` to mark read), optional **Depuis ta lecture** vs **Tout** view after a new commit, pages of 20 files up to 3,000, each patch cut at 4,000 characters |
| **Contrôles** | GitHub checks, up to 50, counted apart from Fleet checks; press a failed check to read the end of its GitHub Actions log in place on demand (when `desktop.checkLog` is supported) |
| **Description** | Text, branch and revision |
| **Démo** | The preview deployment of this exact commit: ready, pending, failed or inactive, with a link to copy |

A partial reading says how much it received. Zero results or a green sample do not prove that everything passes. The foot lists what is proved and what is not, dates the reading when GitHub is silent, and offers **Fusionner** on GitHub only when the PR is in **À fusionner**, present in the reading, online, without unsent corrections, and on the commit the owner has read (a push while open replaces **Fusionner** with **Lire le nouveau commit** first). A push replaces the detail of the previous revision. PRs from your forks are readable too. **Mission liée** names the one mission that has this pull request. When several of its agents hold it, the state is the one that needs you first, so a failure is told before the work that goes on or is over.

## Colleague reviews

Reviews requested on GitHub appear on **Aujourd’hui** under **Relectures** (up to the 50 oldest requests, in which case the headline says **Au moins** and the fold names the 50-request limit). Tracked reviews (including unrequested alerts, quiet reviews, completeness gaps, and **Charger les anciens essais**) stay folded under **Suivi des relectures** at the bottom of **Aujourd’hui**, with alerts and GitHub outages surfaced in the closed summary, and every review that the page has read is searchable via **Chercher** (`Ctrl/⌘ K`): an older one once **Charger les anciens essais** has read it.

A review opens on the shared sheet with its title, its status, the description, GitHub checks, files one by one with their patch (`L` to mark read), comments and review threads, and **Suivi automatique** and **Essais précédents** below (read-only: no merge, demo, proofs or corrections). When the review is no longer requested directly by name on an open, non-draft pull request, when the revision is unknown, or with an older daemon or unavailable source, the sheet keeps what it knew and links to GitHub. **Charger les anciens essais** reads further back.

Read the status with care:

- Only **Approbation GitHub confirmée** is an approval, and only for the commit it names. A new push leaves it in the history.
- A local opinion, a reported one or the end of an agent does not prove that anything was published.
- Slack messages and reactions are followed apart. A local request may have no Slack destination.
- GitHub returns at most the 50 oldest requests, before filters. An empty list does not prove an empty queue.
- When GitHub is unreachable, the last reading stays with its date.

## PR results

**Voir le résultat** opens the checks Fleet recorded for one of your PRs: scenarios, captures, API output, and who tested what on which commit. The same dialog opens from **Voir le résultat et le suivi** in **Ce qu’il fait pour toi**.

It needs a PR you opened from a branch of the same repository, linked to exactly one [managed mission](#missions-and-plans). Other PRs keep their ordinary detail. A mission can have no check yet: ask its worker to [report checks](cli.md#report-a-check), or choose **Ajouter une vérification**.

- The summary counts the checks of this revision, such as `2 réussis · 1 bloqué`. Choose the blocked count to reach the first blocked scenario. **Bilan inconnu** means that nothing can be concluded.
- The latest observation of each scenario counts, on the commit it tested, up to twelve scenarios per commit. Earlier ones keep their date, steps and author.
- After a push, the scenarios to repeat come first. **Rejouer ce scénario** reuses the steps, and you record the new result. A move of the base branch alone changes nothing.
- **Compléter** finishes a blocked check. **Tester à nouveau** adds your own observation. Text drafts are kept per scenario and revision. Choose image files again after reopening one.
- **Demander une correction** writes to the implementation worker, if exactly one is active. The request waits until the agent answers. Check the fix yourself.
- Captures are PNG files of at most 300 KiB, 4,096 pixels per side and 32 MiB once decoded.

If the latest reading fails, the last result stays readable with its date.

### Sharing and publication

Captures stay in Fleet until you share them. Look at both images first: Fleet cannot spot private content in a picture.

1. **Partager ces deux captures** names the repository and who can read it. Fleet then pushes the two PNG files on a separate branch, `fleet-evidence/<PR>/<proof id>-<digest>`. The implementation branch does not move, so the checks stay valid. Links in the PR point to the verified commit of that branch. It can trigger CI, and the images can stay on GitHub even after you delete it.
2. **Préparer la section Vérifications** previews the text for the PR body. Read every field. Missing images are listed, and **Texte seul** leaves them out.
3. **Publier sur la PR** writes the section and keeps the text around it. The body is limited to 60,000 bytes. A change since the preview asks for a new one.

The published section describes the commit it names. It says nothing about a later push. GitHub offers no conditional update of a PR body, so another writer can still collide with Fleet between its last reading and its write.

## First review request

**Demander une review** sends one Slack message about your open, non-draft PR to a [configured destination](slack.md#first-review-request).

1. Open the PR’s sheet from **Aujourd’hui** or **Chercher**, open **Voir le résultat**, publish an up-to-date **Vérifications** section, then choose **Demander une review**.
2. Choose the destination and edit the message, up to 1,200 bytes. Fleet sends it on one line. Mentions, angle brackets, slashes and backslashes are refused, so that no link or path slips in. Fleet adds links to the PR and to its checks.
3. Read the preview. It names partial checks and missing captures. Make sure that everyone in the channel can open the repository.
4. **Confirmer l’envoi dans Slack**, then **Envoyer la demande**. This authorizes one message.

The preview binds the commit, evidence, audience, text and scope. A push, a changed section or another destination asks for a new review of the draft. The message requests no GitHub reviewer, approves nothing and merges nothing.

**Retirer le suivi** stops any later use of the permission after a confirmation. A message already leaving can still arrive.

**Aujourd’hui** also lists **Demandes existantes** with the reviews for PRs that no row shows, for example during a GitHub outage or without proofs. The list covers requests seen on this device and up to 40 active follow-ups. A request sent from another device can be absent until you open its PR.

## Follow an outgoing review

With [review follow-up](slack.md#follow-up-on-your-own-pr) enabled before you confirm a request, Fleet handles the technical feedback on that PR. The preview says so and gives the scope. It then needs an approved plan for the current mission and PR branch: without one, the request is refused. With follow-up off, your confirmation covers the first Slack message and nothing after it. You can close the window meanwhile.

What Fleet does:

- It reads the PR again two minutes after each successful check, and before each piece of work. It takes up to four due requests every 30 seconds, oldest first.
- It gives technical feedback to a worker. Independent work continues while a product question waits for you on **Aujourd’hui**.
- It answers comments on GitHub. Then it asks the same Slack thread for another look, once the checks pass and the published section is up to date. A push alone never sends that message, and neither does time or a restart. An approval of the current revision cancels it, while technical feedback can still be handled. Feedback you have not settled holds it back.

What stays with you:

- **External feedback.** For an outside or unknown author, **Examiner le retour** opens it on GitHub. **J’ai traité ce retour** records locally that you handled that version. An edit asks again.
- **Large sets.** Fleet handles up to 24 pending items, from complete pages of up to 100 comments, reviews, threads and CI checks, with 20 comments per thread. Beyond that, review by hand.
- **Repeated failure.** After three assignments on the same feedback and commit, Fleet stops and asks for an inspection.
- **Suivi à vérifier.** It covers a partial reading, an unreadable identity or a reading more than five minutes late. A failed reading is retried after five minutes.

**Actualiser la demande** shows progress and **Activité du suivi**. The follow-up line in **Ce qu’il fait pour toi** gives the last successful reading, the last attempt and the next one.

Withdrawing, closing or merging stops new work, and reopening the PR does not restore the permission. The PR also stays out of the automatic fallback fixes, so that two repairs never compete. Withdrawal cannot recall a sent message or interrupt a worker for certain. The worker checks its assignment before it pushes.

### When a worker fails with an open question

Refresh the request. If **Examiner la question précédente** appears, read the question and the earlier request. If the question is obsolete, only you can retire it. This withdraws that question locally and records its id in **Activité du suivi**. It is neither an answer nor a message. The next worker must ask again about anything still unclear.

Fleet offers this only for the same PR, mission, approved plan, account, project and branch, once the earlier request has stopped, its worker has failed and a new follow-up is active. It is refused while Fleet is paused or the follow-up is disabled. Grouped questions and those asked before the assignment stay protected.

- With an older window, read the question with `fleet context --question <id>`. Use `fleet answer-question` only for a real decision. A failed worker cannot receive it.
- If Fleet refused a worker report, check that the assignment is still current, then ask that worker, if it is still active, to submit it again: `fleet thread steer <thread> --request 'Recheck the current assignment and retry only the refused report'`. Never replay an external action.

## Security and privacy

**Who can connect.** The daemon checks each caller, local or remote, and the window never tests a permission by trying a write. A private refusal clears the private view and turns off its controls, while the board keeps refreshing. Only enable remote use on a Mac whose owner you verified.

**What a message to the Chief can do.** It starts the selected profile with its tools and the permissions of the host. Fleet checks the owner, the profile and the pending turn, but it does not isolate the provider process from the rest of the machine. Read the profile before you send sensitive content.

**What the window can do.** Its only system permission is the zoom. Its content policy allows no network connection. Links must use HTTPS and open in the system browser. SSH runs without prompts, with strict host key checking and no port forwarding.

**What stays on this device.** Drafts, the message queue, pending operation keys and display choices live in the local storage of the window, by source and database. The marks of the files that you have read and the last commit SHA read per pull request (up to 500 PRs) live there too, whichever the source. The snapshot lives in memory and closing the window discards it. Attachments are the exception: they are copied to the Fleet data directory, and the window does not delete them.

**What leaves the machine.** A capture, a PR section and a Slack message each need their own confirmation, with the destination named. The Chief and the follow-up work within the permissions you gave them. A profile sends its conversation to its provider. The [alerts of a phone](#turn-on-the-alerts) go through Google, without a word of what waits.

## Recovery

One rule covers every case: after a lost reply, check the original operation before you do anything again. Checking never sends it a second time.

| What you see | What to do |
| --- | --- |
| **Hors connexion depuis** an hour, or **Ne répond plus depuis** on the page of the machine | Wait: retries come after 10, 20, then 30 seconds. The last reading stays, and **Réessayer** reads now |
| The daemon answers without a snapshot | Wait: retries start at one second and double up to 30 |
| Access refused or incompatible daemon | Retries stop. Fix the cause, then **Lire à nouveau**. After a private refusal, choose the other machine or restart the window |
| **Relevé trop volumineux depuis** an hour | The reply is over 16 MiB. Use `fleet topo` |
| **Fleet est en pause, rien ne part.** | You can read and check receipts. New sends wait until you run `fleet resume` |
| **Vérifier l’envoi** in the place of a button | Fleet has not answered for 15 seconds, or its reply was lost. The press reads what Fleet has and sends nothing. You can also leave: what you asked for shows once it is done |
| **Envoi à vérifier** on a Chief message | **Vérifier l’envoi**. If the receipt cannot settle it, read the conversation, since the message may have arrived. **Oublier le suivi local** then removes the local record only, after a confirmation. It keeps the draft and leaves the queue paused |
| The queue is paused | A changed conversation, profile or interrupted turn stopped it. Read the queue, then **Reprendre**. **Reprendre après ce tour** is off while older messages show |
| **Envoi à vérifier** on a message to an agent | **Vérifier le reçu**. **Réessayer le même envoi** appears only once no receipt was found, and reuses the same operation |
| **Stockage local indisponible**, or **Le brouillon reste seulement dans cette fenêtre** | Drafts stay in memory and are lost when you close the window or choose the other machine. Fleet suspends answers if it cannot save the operation id |
| A publication or a share without a reply | **Consulter l’opération**, then **Vérifier la publication**. No other publication can start for that PR meanwhile. If another section appeared, compare it with the last verified one first |
| GitHub still shows the previous section, or none | **Relire la PR et lever le blocage** retires the pending publication only. It sends nothing. A late write can still arrive, so prepare a new preview |
| Someone edited or removed the published section | Restore the last published section by hand on GitHub, with its markers, then prepare a new one |
| A share stopped before its branch exists | Add a new observation to share another pair, or publish the text alone |
| **Envoi à vérifier** on a review request | **Vérifier dans Slack**. If its history is incomplete, look yourself and enter the exact message timestamp, in seconds with six decimals. Only a message from the right bot with the marker of the request proves delivery. Until then no other message leaves |
| A review request refused, or cancelled before it left | Prepare a new preview |
| The PR cannot be read | **Consulter la demande existante** and **Vérifier les demandes** still read the local history and allow a withdrawal, as long as the daemon answers |

### Work without the window

The daemon, the CLI and Herdr work without the window. If it is unavailable and a group of linked questions waits, release the group from the CLI:

1. Read one open question with `fleet context --question <id>`.
2. Escalate it again with a changed description and a valid recommendation: `fleet escalate <id> --text 'Which screens? (individual reply)' --recommend <key>`. The same wording would keep the group.
3. Check each question again, then answer with `fleet answer-question`. For several choices, give the full list with `--text`.

Answers sent one by one can resume work separately. If they must go together, wait for the window.

### Upgrade and roll back

- Upgrade the daemon, the watchdog and the CLI together, and the Herdr mod with them. An older daemon refuses a database that a newer one migrated. See [Database upgrades and rollback](operations.md#database-upgrades-and-rollback).
- To go back to an older window, keep the current daemon and database.
- Before you stop using the window, turn coordinated silence off, stop the watches, settle pending sends, shares and publications, and withdraw the review requests that must not resume. Finish or abandon managed missions and check that their workers stopped.
- To halt follow-up work, disable `slack.review_followup` and restart. Enabling it again resumes the requests already confirmed, so withdraw those that must stop for good.
- Remove `slack.review_followup` and `slack.review_request_channel` before an older version reads the configuration.
- Restore a backup only after a failed migration and before anything new was written, or into a separate data directory. Never replace newer receipts with an older database.

## Missions and plans

A managed mission is a Linear issue that Fleet takes from ticket to PR, with a plan you approve. PR results, review requests and follow-up exist for these missions only.

**The current window has no screen to start one.** The import of a ticket, the draft of an idea, the plan approval, the mission advice and the abandon control belonged to the retired **Fil**, **Flotte** and **Avec Fleet** spaces. The daemon still offers `desktop-ticket`, `desktop-plan`, `desktop-advice` and the start of a watch to an owner client, and no CLI command replaces them. Existing missions keep working, and the start decision of a ticket still appears on **Aujourd’hui**.

What the daemon still guarantees, whatever the client:

- The start decision and the plan approval are separate. Only the displayed version of a plan can be approved. A changed ticket or destination asks for a new review.
- Creating an issue reserves its UUID. After a lost reply, a retry reuses that UUID and the same content, and Fleet never retries by itself. A duplicate, a rate limit or a failed retry must be reconciled in Linear.
- Abandoning a reservation prevents any later start, even if Linear created the issue meanwhile. Abandoning a mission asks its agents to stop and withdraws the pending start decision.

The [Linear page](linear.md#desktop-missions) gives the admission and pause rules, and [the setup](linear.md#set-it-up).

## Internals

This part is for contributors and for people who write another client.

### Transport and scope

The Tauri window passes a source and typed requests to Rust. The Rust client opens the socket, or starts SSH with a fixed command, and negotiates once per connection.

1. `hello` must advertise protocol 1 and the expected access classes for `status` and `board`.
2. `status` gives the process id and the pause state. The board must come from the same process.
3. The daemon verifies the caller of the requested operation. A success proves permission for that operation only. The window claims no Fleet session.

| Limit | Value |
| --- | --- |
| Outgoing request | 1 MiB |
| Reply | 16 MiB, or 256 KiB for the lists of [Decisions](#lists-that-go-further) |
| Deadline of a reading | 25 seconds, reconnection included |
| Deadline of a proof, a PR detail or a review request | 210 seconds |
| Reuse of an idle connection | Under 20 seconds, for snapshots, history and proof files. If the connection is lost, one reconnection |

A refusal is final and never falls back to another method. Features are negotiated in groups:

- The three readings (`desktop-snapshot`, `desktop-feed`, `desktop-reviews`) go together with access class `any`. Without them the window shows the limited board.
- The conversation group needs every method as `owner-terminal`.
- Decisions, proofs, review requests, the three lists, agent discussions, the terminal of an agent and the fresh start each negotiate apart, so one can be missing without the others.

The [protocol](protocol.md) describes each operation.

### Projection v1

- **`desktop-snapshot`** returns the board fields the window uses, with `daemon.pid`, `daemon.startedAt`, the first journal and review pages, mission membership and omission counts. Use `board` for everything. A member carries its `fact` with live signals and a note, and its `base` without them. A `fact` names the Chief for each blocked thread, a `base` says `Answer question` while a question of the thread waits for you. When an older daemon sends no `base`, the window cuts the signals from `fact` and finds the asker by its name. The `pr` of a member keeps its last `title` after the merge, when `board.prs` no longer holds it. For the owner alone, a thread placed on another machine also appears in `desktop.missions[].members[]` with `remote: true`, `kind`, `branch`, a dispatch-bound `generation`, `privateRoot: null`, `session: null`, and no machine name, SSH alias, remote path or other Fleet epoch; a thread id that is also local or shared by two remote machines omits the remote thread, and non-owner sessions receive the local snapshot unchanged. It accepts the previous cursor and up to 300 thread ids. The journal watermark covers one SQLite transaction. Panes, watchers and PRs are observed apart, with their own dates.
- **`desktop-feed`** pages the journal: a cursor (`epoch`, `seq`, `witness`), a limit of 50 by default and 100 at most, and one bound, `before` or `after`. Events are ascending. A changed epoch, a cursor ahead of the journal or a witness that does not match resets the reading. A pruned part has an explicit boundary. A deleted thread keeps its id, and a slug never stands for identity. No screen shows this journal today.
- **`desktop-reviews`** pages the retained attempts, newest first, with a total and a continuation key (`epoch`, `at`, `id`). Page limits are the same. While **Aujourd’hui** or a review sheet is visible, the client refreshes one loaded page per snapshot. If a continuation changed, it drops the following pages so that none is skipped.

### Operations and receipts

Every write that returns a receipt carries an operation id. The window saves it before sending, except for **Retirer le suivi**: after a lost reply there, reopen the request to see its state. The same id with the same content returns the stored receipt, even after a pause or a restart. The same id with another content is refused. A mark as read, the silence setting and a new conversation have no receipt.

- **Chief messages** need `messageCapability` version 2. `profileIdentity` binds the id, provider, model and fingerprint of the profile. A retry must match the original profile. If the profile changed, `desktop-operation` still reads the receipt.
- **Decisions** are checked as a whole, then answers, journal, receipt and deliveries are committed in one transaction. A stale revision returns `state=conflict` with the current facts. An older client can still answer one independent question of a group, which invalidates the group. The daemon refuses a partial answer to a grouped multiple choice. Drafts keep option keys and image digests, never the images. A terminal write interrupted before its acknowledgement can repeat after recovery. Reading a receipt never triggers a delivery.
- **Drafts** carry over from individual questions and up to ten linked predecessors when tokens and rules match. The latest edit wins.

### Interface rules

The window uses React, TypeScript and Vite, with a design system on Tailwind CSS v4 and Base UI ([ADR 0046](adr/0046-fleet-desktop-owns-a-tailwind-and-shadcn-design-system.md)). Tokens and sizes live in `app/desktop/src/style.css`, components in `src/components/`. What the window becomes is in [Desktop design](desktop-design.md). The desktop has its own Cargo workspace and lockfile, so the CLI builds without the windowing stack. `npm run build` writes the licences of bundled packages to `dist/licenses.md`.

| Element | Rule to preserve |
| --- | --- |
| Buttons | At most one filled button per space or dialog step. While a decision is pinned, **Envoyer** is outlined. A red word confirms something destructive. A plain button is a ground and a hairline: its word names it, so that line needs no 3:1, a field does. An act that cannot be done yet is a line and a quiet word |
| Colour | Greys lean to blue by a few levels, which nobody reads as a colour. An orange sign marks a choice that waits, with its words in the text colour. Warnings, failures and successes also carry an icon and words. A colour is a ground in two places only: under what changed while you answered, and the pale one of a line that a change adds or removes, which has its sign |
| Shapes | Lines of 1 px divide the window. Corners are 9 px for a card, 8 for a control, 6 for what sits inside one, 5 for a key: the inner one is always the smaller. A mark is round, always beside its word. A shadow only under what floats over the page, and at most 2 px of it under a control |
| Text | Geist, and Geist Mono for code. Both come with the app. The sizes are those of ADR 0069, one variable each in `style.css`: title 24 px on 31, lead 18 on 25 for what the first work of the day asks and the name of a dialog, text 14 on 20, fact 12.5 on 18 for the facts of a row, of a place along the top and those over a question, code 12.5 on 20. What is read at length, a reply or a question, is 14 on 22. On a phone, a title is 22 on 28, and what is read or written at length is 16 on 24. The page of a machine takes the sizes of the day |
| Distances | 4, 8, 12, 16 or 24 px between two things and around them, in the components, the dialogs and pull request sheets. Every page has the sides of a sheet (`--column`): 32 px, 26 on a small laptop, 20 on a phone, 18 sideways. The column at the right is as wide for the Chief as for who holds a work (`--right`), so nothing shifts from one page to the next. Under 1,040 px the Chief gives back up to 20 px (`--chief`), for the title of the day to hold on one line |
| Disabled controls | Say why beside the control and keep the draft editable |
| Waiting buttons | What a press asked for is on its way: its button stays pressed, as wide and focused, and takes no other click. After 300 ms it is full again and a mark turns on it, beside a word when there is room for both, and what the press holds back greys. An answer that comes sooner changes nothing on the screen. A button that leads to a page (`atOnce`) says its word in the frame of the press, and is wide enough for it. `Button` waits by itself for the promise that its `onClick` returns, and `AlertDialog` for the one of `confirm`. It stays open until then, or until one closes it, which leaves the wait to its page. Behind it, no line of the page changes. When `confirm` gives `false`, the act was not done: the question says why and keeps what was typed. For what a menu started, the button of the menu waits |
| What lasts | `until` in `src/waiting-line.tsx` follows a call that has left, and sends nothing itself. `WaitingLine` ends the row of the act: from 3 s, in the place of its hint, the seconds and whether one can leave. On a phone it stands over the act and takes its room from the page above it: the act stays under the finger, as long as that page can scroll. From 15 s the button reads the receipt instead: what only reads has none, and goes on counting. The acts of a row stay as they were pressed until that is over, whatever is read since, and those of an order are held until its list is read again. A failure that can have reached Fleet reads that receipt a second later: **Pas parti** is only said of what Fleet does not have. It is written in the same line, in red, and as a warning while nobody knows. An act that takes the place of another one by itself lets a press of the mouse or the finger fall for 300 ms. So does the page under a question that leaves by itself. A message, which has no button of its own, says the same under itself (`Leaving`). Once a question asked from a work’s menu is closed, that work carries the button and its line |
| Request | The question stays above its answers. Picking one does not move the button under them. This button stays at the foot of what scrolls, over the field of the message, and nothing it can hide has the focus |
| Focus | A ring of 2 px in `--ring`: 2 px outside a control, on the line of a field, inside what goes to the edges of its list. An answer or a message shows it on its box. What is only read has a line in the text colour at its top. **Increase contrast** in macOS turns all of them to a ring in the text colour. Closing a dialog returns the focus to the opener |
| A work that calls | One card, in `src/Call.tsx`. Each foot asks for it by the name of its seat (`useCall`), and a page without one has a row under it. Its free place (`src/free.ts`) is found again in the same frame, at each scroll and each change. What it must never stand on is in `blocks` |
| Hand | What is under the hand answers in the same frame, and goes back to rest in 100 ms. `src/press.ts` marks what is pressed (`data-press`), what the page has put under a pointer that stays still (`data-still`, no shade until it moves) and what the hand has just left (`data-back`, the only thing that fades). What is off takes neither a press nor a hover. A line of a list and what unfolds wait 70 ms under a finger, because a scroll starts there too. A hover is written with `hover:`, or `@variant hover` in the styles, and takes `--accent`, which each ground sets so that it shows |
| Marks | One mark turns on a page for what goes on by itself, in twelve steps and 3 s: the last one in sight, since a page goes from its list to what is open. The others show it still. `src/loop.ts` rests it when the window is hidden, when it is out of sight and after 60 s without a hand, and what is drawn again wakes nothing. The mark of a press turns in 1 s and goes on. With less motion asked, the first is still and the second goes from full to half |
| Motion | What arrives on the page takes 180 ms, what leaves 120 ms. A script reads these times from the styles (`src/motion.ts`). On Android, `Keyboard.kt` gives `src/softKeyboard.ts` the path and timing of the keyboard, and from Android 14 `Back.kt` gives `src/leaving.ts` the progress of the predictive back gesture so the page behind shows under the leaving one while the bar stays still (sheets drop 72 px, hung menus dim, and reduced motion skips the travel). On a phone, a horizontal swipe on the bottom bar glides edge-to-edge between works in bar order (resisting at the first and last work, jumping directly under reduced motion, and inactive on a computer). The page moves with transforms and changes height once, when the keyboard has risen or starts to leave. A keyboard focus shows at once. What has arrived does not arrive again when its space is shown once more. After an answer, the next question rises from under it in 240 ms, and the card keeps its height until that one is read. A space comes from its side in 240 ms, the page of a machine from the right. On both the day and that page, a row glides to its new place, one that leaves fades, and none of them moves under a hand. What a finger lets go of goes on at its speed and slows down to its place, without a bounce (`spring`). No other refresh moves anything, nor does live output, and nothing moves when the system asks for less motion |
| Dialogs | Title and actions stay in place while the body scrolls. In a short window, the whole dialog scrolls. The second click of a double click never sends what just appeared. A dialog comes from 8 px under its place and can be read after 45 ms, a menu comes from 4 px on the side it hangs from. What closes is gone at once and the page answers: what fades then is a picture of it as it was, which takes no press (`src/fades.ts`). On a phone held upright (`upright` in the styles), a dialog, a question, a menu and the list of profiles are sheets: as wide as the window, on its bottom edge, which they rise from and go back to. The search keeps its form |
| Sheets | `Grip` makes what it stands in follow the finger (`src/drag.ts`). Each move is written on the sheet and on its veil, never on what is above them, which would work out the styles of all their lines again. What scrolls in a sheet keeps its scroll. A box with words in it is a draft: its sheet never leaves with the finger |
| Reading place | Refreshes, new replies and older pages never move the reader |
| Text fields | One field is under every text, in `src/components/ui/textarea.tsx`. It is as high as its text, or as its hint while it is empty, up to a number of whole lines, that its box can set: 18 for the request of a work, 8 for a message, 6 for why an order stops, 14 elsewhere, at most 9 on a phone and fewer in a low window. Past them it scrolls. An expanded message takes the height of its column while its footer keeps the conversation in place (`src/Larger.tsx`). The text fades where it goes on, never on the line that one writes, and a thread at its right says where one is in it. In the last 6 % of what the daemon takes, the field, or under a question the line of its button, says what is left, in characters or in bytes, as the daemon counts it. A longer text stays whole: what is too long is red where it is, the same line says how much that is and how much it takes, and its button waits. On a computer nothing underlines or corrects a word, whatever the setting of the Mac. On a phone the keyboard helps with a sentence, never with a name, a path, a command or a search ([ADR 0074](adr/0074-a-phone-helps-with-a-sentence-never-with-a-name.md)) |
| Touch | Under a finger (`pointer: coarse`), a control has 44 px each way and a field its text of 16 px, or the phone zooms on it. A name in a sentence keeps the height of its line. A work opens its menu under a finger that stays 450 ms on it, and holds the list (`useHold`). A finger is heard on what it touches (`heed`): the page hears nothing more of it once a row that changes has taken that away. `phone` in the styles means a narrow window or a finger. What only a phone needs waits for the finger, or for `host` in `src/phone.ts`, so that no window of a computer moves |
| Back button | What closes with Escape or **×** goes through `useBack` in `src/back.ts`, the one place that writes in the history |
| Screen edges | The page and what floats stay between the bars of Android, `--above` and `--below`. A WebView older than 144 may not know where they are: the app then only gives it the room between them. The digits of the pairing are larger than the three sizes, 40 px on 48 |

The tests of [the four journeys](../app/desktop/tests/journeys.spec.ts) cover the WCAG AA criteria they name, such as single-key shortcuts, visible focus and status messages. They are not a certification.

### Compare a PR on desktop

Every pull request runs a visual comparison between its base and its head. To run it from a clean checkout of the head:

```sh
cd app/desktop
npm ci --no-fund --no-audit
npx playwright install --only-shell chromium
node --test tests/visual/pixels.test.mjs tests/config.test.mjs
node tests/visual.mjs --base "$(git merge-base origin/main HEAD)" --head "$(git rev-parse HEAD)" --out "$(mktemp -d)"
```

For a stacked PR, use its target branch instead of `origin/main`. The output directory must be empty.

The runner builds both commits apart and renders them with the same data, clock, fonts and browser, at 1280 × 800, 1440 × 900 and 1920 × 1080 in both themes. It renders the base twice to prove that rendering is stable.

- One pixel that differs by one level fails the check. So does a missing frame or another size. There is no tolerance.
- CI uploads `desktop-visual-<head SHA>`, even on failure. Read `manifest.json`, the `base` and `head` folders and the marked pixels in `base-vs-head`. File names give width, theme and scene, for example `1280-light-personal-pr.png`.
- `manifest.geometry` gives the bounds of dialogs, to tell a moved dialog from a changed window.
- Two builds that have not the same spaces, or not the same bar, exit 2 and ask for a human review, even when their shared scenes match. Such a change is declared in `tests/visual/manifests.mjs`.

The approved prototype is `tests/visual/Fleet-Desktop.html.gz`. To capture the component states in both themes:

```sh
npm run build
OUT=$(mktemp -d)
FLEET_STATE_GALLERY=1 npx --no-install playwright test tests/states.spec.ts --output="$OUT"
find "$OUT" -name etats.html
```

## Verify R01 through R16

The [release rehearsal](desktop-rehearsal.md) lists sixteen scenarios with the evidence to require. `sh scripts/check.sh` runs the checks of CI, including the desktop ones ([development](development.md)). To run the desktop ones alone, from `app/desktop`:

```sh
npx playwright install --only-shell chromium
npm run check             # React and TypeScript
npm run test:components   # window configuration, data projection and components
npm run test:flows        # reconnection, the other machine, refusal and recovery
cd src-tauri
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --locked --bins
cd ..
```

`CHROMIUM_PATH` can name an installed Chromium instead. Also run a real daemon through restarts. This check uses a fresh configuration without projects and stops only its own child:

```sh
cargo build --locked --manifest-path ../../Cargo.toml --bin fleet-daemon --bin fleet
node tests/restart.mjs
```

| Evidence | What it establishes |
| --- | --- |
| [Journal and history](../crates/fleet/tests/desktop.rs) | Paging, late links, retained attempts, and agreement with the board over the local socket |
| [Native contract](../app/desktop/src-tauri/tests/connection.rs) | Socket selection, method order, refusals, old or malformed peers, deadline and mismatched daemon |
| [Window](../app/desktop/tests/window.spec.ts), [shell](../app/desktop/tests/shell.spec.ts), [spaces](../app/desktop/tests/spaces.spec.ts), [search](../app/desktop/tests/palette.spec.ts) | Navigation, keyboard, dated outage, late response after a change of machine |
| [Page of a machine](../app/desktop/tests/machine.spec.ts) | Whether it answers, what it works on, how old each reading is, what each failure says, the other machine, the keys, the forms of the page |
| [Day](../app/desktop/tests/day.spec.ts), [its works](../app/desktop/tests/works.test.mjs) | Each work once and under its gesture, the numbers of the title and of the bar, rows that stay under a hand, what stops Fleet, the four forms of the page |
| [The works in hand](../app/desktop/tests/tabs.spec.ts), [their record](../app/desktop/tests/in-hand.test.mjs), [the keyboard of a phone](../app/desktop/tests/keyboard.test.mjs) | The ring, what takes a place and what does not, how places share the room, what each one brings back, its keys, and the bar under a finger |
| [A work that calls](../app/desktop/tests/call.spec.ts), [its free place](../app/desktop/tests/free.test.mjs) | One card said once, which one it holds, what it never covers, what it leaves in place, its key and its presses, how it comes and leaves |
| [Decisions](../app/desktop/tests/decision.spec.ts), [conversation](../app/desktop/tests/talk.spec.ts), [queue](../app/desktop/tests/queue.spec.ts), [stop](../app/desktop/tests/stop.spec.ts), [what waits](../app/desktop/tests/waiting.spec.ts), [what moved](../app/desktop/tests/moved.spec.ts), [return](../app/desktop/tests/return.spec.ts), [watches](../app/desktop/tests/tracking.spec.ts) | Answers and conflicts, lost acknowledgements, reading place, alerts |
| [Agents](../app/desktop/tests/agents.spec.ts), [PRs and reviews](../app/desktop/tests/work.spec.ts), [results](../app/desktop/tests/result.spec.ts), [review requests](../app/desktop/tests/request.spec.ts) | Discussion, groups, evidence, sharing and requests |
| [Beside](../app/desktop/tests/beside.spec.ts), [its pull request](../app/desktop/tests/pull.spec.ts), [its page and the lists](../app/desktop/tests/pages.spec.ts), [columns](../app/desktop/tests/columns.spec.ts) | The thread page, the PR under its words, each draft to its own thread, the keys from one thread to the next, what a window that changes size keeps |
| [Pairing](../app/desktop/tests/pairing.spec.ts), [phone](../app/desktop/tests/phone.spec.ts), [touch](../app/desktop/tests/touch.spec.ts), [back button](../app/desktop/tests/back.spec.ts), [predictive back](../app/desktop/tests/leaving.test.mjs) | On two sizes of phone: what a failed pairing says, what you keep when the phone does not sign, the return from sleep, targets, bars and keyboard, the history and predictive gesture behind the button, and a computer that has none of it |
| [The hand](../app/desktop/tests/press.spec.ts), [what turns](../app/desktop/tests/loop.spec.ts), [a button that waits](../app/desktop/tests/pressed.spec.ts), [what lasts](../app/desktop/tests/waits.spec.ts) | What answers in the same frame, what fades, the one mark that turns and when it rests, what is said after 3 and 15 seconds, a receipt read without a second send |
| [Android keyboard](../app/desktop/tests/soft-keyboard.spec.ts), [its path](../app/desktop/tests/soft-keyboard.test.mjs), [on the emulator](../app/desktop/tests/android/link.mjs) | The field, act and messages in both orientations, a reversal in each direction, a finger, lost focus, reduced motion and a missing resize. The Android 36 image exercises the keyboard. The WebView on the Android 30 image only runs the native checks |
| [Writing](../app/desktop/tests/writing.spec.ts) | Every text of the window, from one table: the keys, the growth, the limits |
| [Correction](../app/desktop/tests/correction.spec.ts) | A decision taken back: who gets the message, what it says, and the drafts that wait under it |
| [Restart](../app/desktop/tests/restart.mjs) | A real daemon, a stopped socket, receipt recovery and the CLI fallback for linked questions |
| [Demo](../app/desktop/tests/demo.mjs) | The native window and a real local transport against a simulated daemon |

Browser tests use simulated replies in Chromium. Record checks in the native WebKit window and on a real phone apart.

### Rehearse with the demo

Type these words in the terminal that launched `npm run demo`, then refresh. They change what the window displays. The Rust suites test the daemon itself.

| Scenario | Steps |
| --- | --- |
| Decisions (R07, R08) | Answer two linked questions, open a pull request or colleague review, come back and change the first answer from the review. Send once and check both recipients. Restart the demo for each conflict and type `replace`, `outside` or `withdraw` before sending |
| Results (R11) | Open **Affiner les droits** from **Aujourd’hui** and its result. Compare the captures, complete the blocked test and review the section. Type `push` and reload: the earlier checks move to the history |
| Review request (R12) | Preview a message, then type `push`: the old confirmation fails. Reload, repeat a check, publish the section and prepare a new preview. Then type `lost` before confirming, then reopen the request to find the receipt. In another run, type `unknown`, confirm, withdraw, type `found` and check the request: the late delivery stays withdrawn. `refused` simulates a refusal. The receipt is simulated and nothing reaches Slack |
| Follow-up (R13, R14) | Confirm a request, then type `decision`, `unavailable` and `updated` one at a time. Type `obsolete` before withdrawing, and retire the earlier question from **Examiner la question précédente** |

For real storage, run `cargo test --locked --test thread_questions --test thread_wake -- r07 r08` and `cargo test --locked --test linear` from the repository root.
