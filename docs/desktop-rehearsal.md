# Desktop release rehearsal

Use an isolated daemon and the [verification commands](desktop.md#verify-r01-through-r16). Keep the service, watchdog, CLI and Herdr mod from the same revision. The window is optional. Do not use a production socket, repository, Linear team or Slack channel for the rehearsal.

## Stages

1. Save a separate database copy, check its integrity and record the schema and head. Run the [migration and restore drill](../crates/fleet/tests/storage.rs) before changing any existing installation. Start the compatible daemon first. Leave review follow-up and coordinated silence off.
2. Open the window in observation only. Compare the Fil, Flotte, Reviews and personal PRs with the daemon board. Confirm the selected host, last successful read and negotiated methods. This is an operator procedure. Opening a compatible window does not enforce a read-only role.
3. Exercise conversation and choices, then import and planning. On a private test repository check the proposed PR body and capture links. Only with separate permission test an actual publication, a first message and then delegated follow-up. Enabling follow-up requires a restart and fresh consent for a new request. An earlier enabled delegation can resume when re-enabled.
4. Verify local alert delivery, the updated mod and the alternative channels. Enable coordinated silence last. Test a dated risk before depending on it. A missing source or unconfirmed notification needs attention.
5. [Return to the previous controls](#return-to-the-previous-controls). Retain pre- and post-run records, the exact revision and any unverified conditions. Stop at a failed check.

## Acceptance checks

The [window flows](../app/desktop/tests/feed.spec.ts) check visible state with controlled replies. The [native tests](../app/desktop/src-tauri/tests/connection.rs) and [restart exercise](../app/desktop/tests/restart.mjs) check transport. The Rust suites below exercise the daemon and storage with simulated services. The last column reports the isolated L8 rehearsal. Match the R-number to the window tests or the named suite. Each observation covers the indicated fixtures only.

| Case | Starting point and gesture | Evidence to require | Observed in the rehearsal |
| --- | --- | --- | --- |
| R01 | Open locally and over the test relay, interrupt the connection, restart and try an older peer. | [Window](../app/desktop/tests/window.spec.ts) shows dated data. Native probe recovers, unsupported commands stay hidden and denied clients cannot write. | Native probe reconnected to the temporary Mac daemon over the test relay. Window tests retained the date and stopped on refusal. |
| R02 | Page through 1,200 events, including duplicates. Add 47 and switch spaces. | [Journal](../crates/fleet/tests/desktop.rs) and Fil preserve the anchor and unique retained entries. An epoch change invalidates old pages. | R02 kept the anchor through paging. The journal detected a restored database and gaps. |
| R03 | Open five projects with 30 agents and eight choices. Answer the first. | The next question replaces it. Seven remain reachable. Two unsampled missions have no estimate. | R03 rotated to the next decision and left missing estimates blank. |
| R04 | Compare the same PR number in two repositories after three pushes, an earlier approval and a Slack failure. | Reviews and Mes PR keep attempts separate. The [review suite](../crates/fleet/tests/reviews.rs) distinguishes the checked head from message delivery. | R04 kept separate histories. The prior approval did not mark the latest revision approved. |
| R05 | Draft a Zendesk message, visit MCP and rotate the session. | The draft, anchor, focus and MCP history survive. Restart preserves the read mark and one model dispatch. | R05 recovered the draft. The socket exercise counted one simulated dispatch across restarts. |
| R06 | Add two ordinary questions, a blocked deadline and a lost source. | [Interruptions](../crates/fleet/tests/interruptions.rs) records one warning, no ordinary alerts under coordinated silence and a dated loss of observation. | R06 and the notifier restart test preserved the deadline alert. No device notification was sent. |
| R07 | Draft two of three answers, reopen, revise and submit twice. | No early delivery. One complete [decision](../crates/fleet/tests/decisions.rs) receipt and one resumption per recipient. | R07 recovered one grouped receipt. The daemon resumed only unconfirmed recipients. |
| R08 | Change an option or answer elsewhere. Restart after committing. | Compatible drafts survive a conflict. The socket restores the committed receipt. Only missing deliveries resume. | R08 rejected a stale group. The Mac restart exercise recovered the committed receipt. |
| R09 | Import while polling, cancel creation, then lose the acknowledgement. | [Linear](../crates/fleet/tests/linear.rs) retains one mission. No creation after cancellation. Check the first attempt before retrying. | R09 retained the mission across a lost acknowledgement with simulated Linear. |
| R10 | Revise a plan, restart, try the old approval, approve the new plan and surface a shared component. | No early launch. The approved revision binds the implementation. Independent checks can run during arbitration. | R10 and Linear tests refused stale approval and held implementation until approval. |
| R11 | Record screenshots, API results and missing checks, add owner observations and push. | [Proofs](../crates/fleet/tests/common/proofs.rs) preserve authorship, human PR text, historic results and checks still due. | R11 and the daemon tests kept separate authors and earlier evidence. The Mac socket restored a capture. |
| R12 | Change audience and text. Push, confirm again and lose the reply. | [Outgoing requests](../crates/fleet/tests/common/outgoing.rs) reject stale consent, then retain one delivery or explicit uncertainty. | R12 rejected the stale preview and recovered one delivery with simulated Slack. |
| R13 | Duplicate mixed feedback and let CI turn green before the owner decides. | One assignment and one product choice. Require renewed checks, two responses and one request to the original audience. | R13 reopened the plan, PR and two replies with one reminder from SQLite. CI and service responses were simulated. |
| R14 | Withdraw before the reminder and close the PR. | No later dispatch or merge. Prior outcomes remain visible. Inspect any unresolved delivery separately. | R14 and delegated review tests retained the history after withdrawal and stopped on close. |
| R15 | Replay ten hours with keyboard, narrow layout, enlarged text, alternating themes, sleep and outage. | Fil stays bounded with no duplicate displayed IDs, lost draft or blocking overflow. The notifier remembers the deadline across restart. | R15 retained a draft over ten simulated hours. The feed stayed within 200 entries. A separate notifier test checked deduplication. |
| R16 | Upgrade a populated copy, restart, reopen a mission and leave Desktop. | Storage preserves active work and receipts. Check the CLI and Herdr board, no repeated delivery and a separate restorable backup. | R16 and the storage test recovered the open choice from a separate v87 backup. The earlier probe read the new reply. CLI and Herdr checks used separate fixtures. |

## Local proof index

The rehearsal bundle includes `preuves/resultats.md` for the scenario index, `preuves/index.html` for the native walkthrough and `SHA256SUMS` for the packaged files. The index points to the exact candidate logs in the test checkout under `.workflow/l8/`. Match the candidate prefix to the source checksums and the Linux, Mac, relay, compatibility and history logs. These local artifacts stay outside Git. To reproduce them on another host, start with the verification commands above and record which providers and devices still need a live check.

## Return to the previous controls

Pause work and stop initiating new actions. Inspect uncertain deliveries at their recorded destinations and keep their operation keys. Never retry because a search returned nothing. Restore the earlier alert policy while the current client is available. Eligible suppressed notices can appear. Withdraw delegations that must never resume. Disable `slack.review_followup` and restart the matching daemon. Check that watches show disabled or stopped. Close the window and use the [CLI and Herdr recovery procedure](desktop.md) to review remaining questions. Recheck the board and receipts before resuming.

Keep schema 88 and a reader for all current decisions. Restore an older backup only to a separate directory or before any newer changes. Never overwrite newer decisions or deliveries. The [operating guide](operations.md#database-upgrades-and-rollback) covers the service and backups.

## Limits

These exercises combine several isolated fixtures. A controlled clock models a workday. A recreated service reads the complete mission from SQLite, while separate daemon starts test real socket recovery. Simulated providers, recorded screens and a test relay do not certify live integrations, notification settings on a particular device, a packaged installation or production approval.
