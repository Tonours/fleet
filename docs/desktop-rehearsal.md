# Desktop release rehearsal

Use an isolated daemon and the [verification commands](desktop.md#verify-r01-through-r16). Keep the service, watchdog, CLI and Herdr mod from the same revision. The window is optional. Do not use a production socket, repository, Linear team or Slack channel for the rehearsal.

## Stages

1. Save a separate database copy, check its integrity and record the schema and head. Run the [migration and restore drill](../crates/fleet/tests/storage.rs) before changing any existing installation. Start the compatible daemon first. Leave review follow-up and coordinated silence off.
2. Open the window in observation only. Compare **Aujourd’hui** and **Le Chief** (and the sheets of your open PRs and colleague reviews) with the daemon board. Confirm the selected host, last successful read and negotiated methods. This is an operator procedure. Opening a compatible window does not enforce a read-only role.
3. Exercise conversation and choices. On a private test repository check the proposed PR body and capture links. Only with separate permission test an actual publication, a first message and then delegated follow-up. Enabling follow-up requires a restart and fresh consent for a new request. An earlier enabled delegation can resume when re-enabled.
4. Verify local alert delivery, the updated mod and the alternative channels. Enable coordinated silence last. Test a dated risk before depending on it. A missing source or unconfirmed notification needs attention.
5. [Return to the previous controls](#return-to-the-previous-controls). Retain pre- and post-run records, the exact revision and any unverified conditions. Stop at a failed check.

## Acceptance checks

The [window flows](../app/desktop/tests/window.spec.ts) check visible state with simulated replies. The [native tests](../app/desktop/src-tauri/tests/connection.rs) and the [restart exercise](../app/desktop/tests/restart.mjs) check transport. The Rust suites named below exercise the daemon and storage with simulated services. Record what you observed, the revision and the host for each case.

R02, R09 and R10 have no screen in the current window: test them through the daemon only ([why](desktop.md#missions-and-plans)).

| Case | Starting point and gesture | Evidence to require |
| --- | --- | --- |
| R01 | Open locally and over the test relay, interrupt the connection, restart and try an older peer. | The [window](../app/desktop/tests/window.spec.ts) shows dated data. The native probe recovers, unsupported commands stay hidden and denied clients cannot write. |
| R02 | Page through 1,200 journal events, including duplicates. Add 47. | The [journal](../crates/fleet/tests/desktop.rs) keeps unique retained entries. An epoch change invalidates old pages. |
| R03 | Open five projects with 30 agents and eight choices. Answer the first. | The next question replaces it. Seven remain reachable. |
| R04 | Compare the same PR number in two repositories after three pushes, an earlier approval and a Slack failure. | PR and review sheets keep attempts separate. The [review suite](../crates/fleet/tests/reviews.rs) distinguishes the checked head from message delivery. |
| R05 | Leave a draft in the Chief conversation, visit another space and rotate the session. | The draft, reading place, focus and history survive. A restart preserves the read mark and one model dispatch. |
| R06 | Add two ordinary questions, a blocked deadline and a lost source. | [Interruptions](../crates/fleet/tests/interruptions.rs) records one warning, no ordinary alerts under coordinated silence and a dated loss of observation. |
| R07 | Draft two of three answers, reopen, revise and submit twice. | No early delivery. One complete [decision](../crates/fleet/tests/decisions.rs) receipt and one resumption per recipient. |
| R08 | Change an option or answer elsewhere. Restart after committing. | Compatible drafts survive a conflict. The socket restores the committed receipt. Only missing deliveries resume. |
| R09 | Import a ticket while polling, cancel creation, then lose the acknowledgement. | [Linear](../crates/fleet/tests/linear.rs) retains one mission. No creation after cancellation. Check the first attempt before retrying. |
| R10 | Revise a plan, restart, try the old approval, approve the new plan and surface a shared component. | No early launch. The approved revision binds the implementation. Independent checks can run during arbitration. |
| R11 | Record screenshots, API results and missing checks, add owner observations and push. | [Proofs](../crates/fleet/tests/common/proofs.rs) preserve authorship, human PR text, historic results and checks still due. |
| R12 | Change audience and text. Push, confirm again and lose the reply. | [Outgoing requests](../crates/fleet/tests/common/outgoing.rs) reject stale consent, then retain one delivery or explicit uncertainty. |
| R13 | Duplicate mixed feedback and let CI turn green before the owner decides. | One assignment and one product choice. Require renewed checks, two responses and one request to the original audience. |
| R14 | Withdraw before the reminder and close the PR. | No later dispatch or merge. Prior outcomes remain visible. Inspect any unresolved delivery separately. |
| R15 | Use the window through sleep and outage with keyboard, narrow layout, enlarged text and both themes. | No lost draft or blocking overflow. The notifier remembers the deadline across restart. |
| R16 | Upgrade a populated copy, restart, reopen its work and leave Desktop. | Storage preserves active work and receipts. Check the CLI and Herdr board, no repeated delivery and a separate restorable backup. |

## Return to the previous controls

Pause work and stop initiating new actions. Inspect uncertain deliveries at their recorded destinations and keep their operation keys. Never retry because a search returned nothing. Restore the earlier alert policy while the current client is available. Eligible suppressed notices can appear. Withdraw delegations that must never resume. Disable `slack.review_followup` and restart the matching daemon. Check that watches show disabled or stopped. Close the window and use the [CLI procedure](desktop.md#work-without-the-window) to review remaining questions. Recheck the board and receipts before resuming.

Keep the current database schema and a daemon that reads it: an older one refuses it. Restore an older backup only to a separate directory or before any newer changes. Never overwrite newer decisions or deliveries. The [operating guide](operations.md#database-upgrades-and-rollback) covers the service and backups.

## Limits

These exercises combine several isolated fixtures. A controlled clock models a workday. A recreated service reads the complete mission from SQLite, while separate daemon starts test real socket recovery. Simulated providers, recorded screens and a test relay do not certify live integrations, notification settings on a particular device, a packaged installation or production approval.
