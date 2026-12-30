---
status: accepted
date: 2026-12-30
tags: [mobile, desktop, security]
affected_components: [app/desktop, crates/fleet/src/cli, crates/fleet/src/daemon]
---

# The phone runs Fleet Desktop over a confined SSH key

The owner wants on an Android phone everything that Fleet Desktop does. Slack covers answers, approvals and the Chief, but shows neither the factory, nor the PRs, nor the proof of a check, and it needs a Slack app.

**One application.** Fleet Desktop gets an Android target with Tauri. The interface, its seven commands and the typed client library stay the same: the phone adds a transport beside the Unix socket and the `ssh` program. A second interface would drift: this one changes many times a day, and its tests already run at 390 px.

**SSH is the link.** The desktop already reads the work Mac over SSH. The phone has no `ssh` program, so its transport is an SSH client in Rust. It joins the host by its tailnet name. Fleet opens no port and adds no HTTP server. The daemon knows the owner as it does for any SSH login ([ADR 0053](0053-on-linux-the-owner-is-told-by-ancestry-and-environment.md)).

**The key opens Fleet, not a shell.** Its line in `authorized_keys` has `restrict` and a forced `fleet phone bridge`. Whatever the phone asks for, the host runs that command, without a terminal or a port forward. The bridge takes the closed list of methods of the desktop and refuses the rest. It also takes attachments, which the desktop writes on the disk by itself. It relays to the work Mac with the link that the host already has, so that Mac gets no new key.

**Two keys, both made in the Android Keystore,** which signs and never gives them out:

- The everyday key signs only while the phone is unlocked. The bridge refuses it what engages the owner: approving a proposal, an advice or a plan, starting or abandoning an order.
- The decision key asks for the fingerprint at each signature. Its connection takes one decision, then closes. A new fingerprint on the phone ends this key.

**Pairing goes by a code on the screen of the host.** `fleet phone pair`, which only the owner's terminal may run, shows a QR code for two minutes: the host, its SSH fingerprint and a one-time key that can only enroll. The phone sends its two public keys, the terminal shows their fingerprint, and the owner confirms it. `fleet phone list` and `fleet phone revoke` read and end a phone.

A trial on 2026-12-30 with OpenSSH and the Rust client `russh` 0.66 held: a P-256 key that only returns a signature opens the session, the forced command replaces the one asked for, and a terminal, a port forward, an expired key and an unknown host are refused. The Keystore itself is not tried yet.

The exact terms are in [the link between the phone and the host](../spec/phone-link.md).

## Considered options

- **The web build as an installed app, behind an HTTPS gateway.** The first proposal here, refused by the owner. It needed a server and a session to protect.
- **An app with Tauri over that gateway.** The same server to protect, for no gain over SSH.
- **An ordinary SSH key on the phone.** It opens a whole shell.
- **The fingerprint checked by the app alone.** A modified app would skip it. With a key per use, the host sees the difference.
- **A native app.** A second interface to keep level with the first.

## Consequences

- The host must be awake and the phone on the tailnet.
- The decision key proves a fingerprint for one connection, not for the exact text shown. A phone taken over while it is unlocked could swap the decision that the owner signs.
- Fleet writes in `authorized_keys`: only its own marked lines, and never those of the owner.
- The limit of ADR 0053 stays: a hostile process of the same user can add its own key.
- An APK has to be signed and installed by hand, and its signing key kept.
- Shortcuts and zoom have no use on a phone. Showing an agent in herdr moves the screen of the host.
- Notifications come later: without a push service, Android only lets the app look from time to time. Slack keeps alerting. [ADR 0071](0071-the-phone-is-alerted-through-the-owners-firebase-project.md) adds them.
