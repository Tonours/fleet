---
status: accepted
date: 2026-12-30
tags: [mobile, security]
affected_components: [crates/fleet/src/daemon, crates/fleet/src/cli, app/desktop]
---

# The phone is alerted through the owner's Firebase project

The owner answers and approves from their phone ([ADR 0064](0064-the-phone-runs-fleet-desktop-over-a-confined-ssh-key.md)), but nothing told them that a request waited. Android lets an app look every 15 minutes at best, and cuts its network while the phone rests. Slack alerts, but it is not required.

**Google's push service carries the alert.** Firebase Cloud Messaging wakes a phone at rest, without a permanent notification, a drain on the battery or another app. The daemon sends, and the app of Fleet shows. The owner chose it on 2026-12-30, with a line held open over SSH as the other choice.

**Each owner has a project of their own.** Nothing of it is in the repository or in the APK. `[firebase]` names the file that the console gives and the keyring item of a service account. The host gives the options of the project to a paired phone over SSH.

**A message is a state, never an order.** It holds one opaque id for each request that waits, by the rules of Slack for each kind, and no text, title, project or computer. The app counts the ids, rings for one that it has not seen, and opens itself on a tap. What goes is the state of that moment, never a queue: the next message makes up for one that was lost.

**A new request wakes the phone, the rest waits.** An id that a phone was not sent goes at once with high priority. Any other change waits until the last message is 3 minutes old and lets the phone sleep: past 20 messages in a row that replace each other, Google lets one go every 3 minutes. A request rings once, without a reminder.

**`ring` signs and `curl` carries.** Google wants a claim signed with RSA, which the daemon could not do. `ring` is already in the app, through its SSH client. Both requests go through `curl`, as those of Slack do: the secrets on its standard input, HTTPS only, no redirect, and never to an address that a file gives.

The exact terms are in [the link between the phone and the host](../spec/phone-link.md#alerts).

## Considered options

- **A line that the app holds open over SSH.** No third party, but a permanent notification, some battery, a third key, and a phone maker that can stop it.
- **ntfy on a server of the owner.** The same mechanism with one more app, one more server and an account.
- **WorkManager.** Every 15 minutes at best, and no network while the phone rests.
- **Messages that Google Play services show by themselves.** The text would go through Google, and nothing could take a notification away or keep it from ringing twice.
- **The title of a request, encrypted for the phone.** A number does not need it. It can come later without changing the rest.

## Consequences

- Google learns the project, the installation, when a message goes, how many requests wait and since when. It does not learn what they are.
- The owner has to make a Firebase project and keep the key of a service account in the keyring. Whoever takes that key can ring the phone and clear its notification, nothing else.
- An alert needs the host awake and on the internet, and the phone on the internet. The phone needs the tailnet only to open Fleet.
- A phone without Google Play services gets no alert.
- Only the host that the phone is paired with sends, not its second source.
- `ring` adds C and assembly to the build of Fleet, on Linux and on macOS.
- Slack stays as it is. An owner with both is told twice.
