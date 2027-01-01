# Daily improvement

The optional owner-authorized job analyzes the previous closed UTC day. Its default
calendar is 09:00 Europe/Paris. It proposes at most three actions. Its only automatic patch
class is a verified broken relative Markdown link; any resulting PR is a draft
and the job never merges it. [ADR 26](adr/0026-owner-scheduled-improvement-job.md)
records the authority and the exception to normal daemon proposals.

The job runs as the LaunchAgent `com.tonours.fleet-improvement`, on macOS only. Run the installation steps below to install it on a Mac, or to stage a new version after a fleet update, then verify its native model invocation, calendar, rollback and repeat behavior there.

The job is separate from the daemon. Fleet ticks already spend a model call;
this LaunchAgent runs deterministic collection and a gate first. An empty day,
or evidence already covered by pending/rejected action fingerprints, uses no
model. One daily Pi invocation uses the existing `zai/glm-5.3` profile with
`max` thinking, without tools, extensions, skills, MCP or context files. A job-private Pi profile disables agent/provider retries, compaction, cache warming and telemetry; global Pi settings stay unchanged. The pinned Node executes the pinned Pi entrypoint explicitly. A fixed
`/bin/zsh -lic` trampoline loads native environment authentication. No key is
copied into job state or arguments, and there is no provider fallback.

## Evidence and limits

The unchanged token analyzer supplies private aggregates and snapshot hashes.
These are Claude transcript metrics, classified by location proxies; Pi and
Codex usage is unmeasured. Owner/unknown sessions stay out of the model pack.
No transcript text, tool arguments or error strings reach Pi. A deterministic
sample of up to eight files supplies structured error flags and controls;
an unmarked result is not proof of success and an error flag is not a defect.

Up to 100 PRs and 100 current-head inline review comments are listed for
`Tonours/fleet`. This excludes review summaries, deleted comments and stale-head
comments. Reaching either limit is partial coverage. Selected private Fleet
review text and up to 1 KiB of anchored document context are sent to the judge;
they are untrusted data and never authorize commands. Actions must reference evidence of their own category; judgments explicitly distinguish actions, no action and insufficient evidence. Reviews default to
`unverified`, including resolved discussions. No recall or causal savings claim
is inferred from review agreement, token totals or confidence.

The pack contains at most 12 records and 32 KiB. Final text is limited to
16 KiB, each streamed event to 512 KiB and total streaming traffic to 64 MiB
(Pi emits repeated partial messages). The process group is killed after 180 s,
on stream overflow, or when its supervising IPC process disappears. Record
reported usage by category; unavailable usage stays unknown.

## Install and operate

Use Node 24 or newer. Install only this package, without lifecycle scripts:

```sh
npm ci --ignore-scripts --prefix scripts/daily-improvement
node --test scripts/daily-improvement/*.test.mjs
node scripts/daily-improvement/install.mjs stage --source /absolute/fleet \
  --home /opt/me --node /absolute/node --pi /absolute/pi \
  --gh /absolute/gh --git /usr/bin/git --shell /bin/zsh
```

`stage` returns a content-addressed private root under
`~/.local/share/fleet-improvement/versions/`. Files are written and verified in
a private temporary sibling before the complete version is renamed into place.
A failed write removes that temporary directory; a SIGKILL can leave a `.stage-*`
directory, which a later stage ignores. An existing published version is verified
and never silently repaired or overwritten. Run `npm ci --ignore-scripts` in
that root's `scripts/daily-improvement`, then activate it. Staging intentionally
does not copy or install dependencies; this explicit install is required before
activation. Activation imports the pinned runner and validates its configuration,
so dependencies must resolve before the launcher, plist or service is changed.
This preflight is independent of the previous day's blocked/unknown status:

```sh
npm ci --ignore-scripts --prefix /absolute/staged-root/scripts/daily-improvement
node scripts/daily-improvement/install.mjs activate --root /absolute/staged-root
~/.local/bin/fleet-improvement status
~/.local/bin/fleet-improvement run
~/.local/bin/fleet-improvement report
```

Activation checks the runtime, source/config/binary pins and Paris host timezone,
then installs `com.tonours.fleet-improvement` in the owner's GUI launchd domain.
The absolute launcher clears Node preload/debug variables before Node starts.
Changing a pinned binary requires restaging; do not edit the manifest to bypass
the check. The job checks timezone every run. A sleeping Mac may run later on
wake; there is no backfill. Reports list skipped UTC days since the last retained
completion. A first manual run is not evidence of the next scheduled run.

### Native routine records and owner edits

Activation registers `fleet-improvement` under
`~/.claude/state/routines/fleet-improvement/`. Set `ETABLI_ROUTINES_DIR` at
activation to bind another records directory. Scheduled runs use the saved
binding. Fleet supplies that same directory to the installed owner command.

```sh
~/.local/bin/fleet-improvement capabilities
~/.local/bin/fleet-improvement editor fleet-improvement
~/.local/bin/fleet-improvement edit fleet-improvement "$revision" '{"description":"Review the previous UTC day","slots":[{"weekday":1,"hour":9,"minute":30}]}'
```

The capability is `{"routine_editor":1}`. Open the editor to get the SHA-256
revision and current fields. A save takes a JSON object of changed fields.
Use an empty string to clear the description. Slots replace the whole calendar.
Saving verifies the installed launcher, plist and loaded service. A description
change leaves the service loaded. Calendar changes require an idle service and
a clear ten-minute window for both calendars, checked again with a five-minute
margin before unload. Success returns the effective fields and their revision.
A busy save exits 75. On conflict, reopen the editor. After an interrupted save, open the
editor again. When the transaction is recognizable, it returns the original
revision and fields with `pendingChanges`. Review these and pass the returned
revision and changes to `edit` when idle. Opening the editor leaves the runner
admission lock available. The producer stores the previous and requested manifest
bytes in private state until it verifies the change.

Each admitted job invocation writes its own v1 running and terminal records to
`last.json` while it holds the daily owner lock. Both process identities are the
native runner's. Terminal outcomes go to `runs.jsonl`, rotated to `runs.1.jsonl`
at 250 lines. An `off` file in the routine or registry directory skips the work.
Status, report, disposition and editor calls produce zero run records. Earlier
versions can have gaps in history. The native writer does not derive launches
from old daily reports or expected slots.

`status` and `report` read existing artifacts and never open a writable Harness.
They show up to three proposed actions and a prepared PR URL when one qualifies.
The action register is private `actions.json`, with fixed category/target/action
fingerprints, evidence, rollback and validation information. Pending/rejected work suppresses repeats; new review heads/IDs invalidate stale hypotheses, and verified/reverted outcomes may be reassessed on changed evidence. Each fingerprint retains up to 100 compact revisions. A pending link can be prepared on a later free day without another model call. Human pushes on a generated PR are recorded as stale proof, rather than failing daily collection. Explicit operator
dispositions use the key from that register:

```sh
~/.local/bin/fleet-improvement decide --key <64-hex-key> --state rejected --label refuted
~/.local/bin/fleet-improvement decide --key <merged-key> --state observing --label unverified
~/.local/bin/fleet-improvement decide --key <observed-key> --state verified --label confirmed
```

Only the operator assigns confirmed/refuted labels. GitHub reconciliation moves
prepared records to merged, or rejected when closed without merging; it does not
verify quality. `reverted` is an operator-recorded outcome, not a command to revert.

A fingerprint with 100 retained revisions is reported with `historyFull: true`
and omitted before another model call. Other evidence can still be analyzed.
The current record, retained history and uncertain effects are preserved for
operator maintenance. An input saved before a model intent is re-gated on
resume; an already claimed input remains frozen for safe effect reconciliation.

## Weekly audit

An `audit` durable phase runs before collection, without a model call or an
external write. It reads the default local daemon database at
`<home>/Library/Application Support/fleet/fleet.sqlite` with SQLite `readOnly`
and `query_only`, in one read transaction. A custom `FLEET_DATA_DIR` is not read
by this separately staged job. Missing/incompatible data is reported as
`audit-source-unavailable`, rather than as zero decisions, and is retried on
another daily run. It does not block the daily analysis. A source exceeding
10,000 rows per category refuses with `audit-source-limit`.

The first successful daily run in a Monday-to-Sunday UTC week captures the
**last closed Monday-to-Sunday UTC week**, including the window start and
excluding its end (the capture week's Monday). The job's `--day` identifies its
closed daily day; a late first run, on a Thursday say, still captures the
previous calendar week, so the week key and the window always agree. Each day
keeps its own copy of the audit, so a resumed day never reports a later week's
sample. It freezes up to five
distinct decisions; later runs in the same week reuse that sample even if Fleet
records change. Missed weeks are not backfilled. The window remains explicit in the report
and `report` marks a saved week older than seven days.

Candidates come from records already maintained by Fleet:

- Decider approvals: proposals decided by `interlocutor`, with `decided_at` in
  the window and an approved/executing/completed/failed/unknown outcome.
- Automatic replies: answered Fleet questions attributed to `interlocutor`,
  `thread:<id>` or `specialist:<agent>`, dated by `answered_at`. Owner answers
  and unattributed answers are excluded.
- Autofix passes: the latest `pr_autofix` fixing claim that reached its worker,
  dated by `claimed_at`, with its real pass number and reviewed head. A claim
  that has not been delivered, or a later clean/exhausted state, is excluded.
  `updated_at` also changes on review requests and is not the pass timestamp.

The `pr_autofix` table is no longer written ([ADR 0038](adr/0038-retire-pr-review-watch.md)), so autofix candidates come only from rows that earlier runs left.

Coverage is explicitly `fleet-records-partial`. Questions and proposals retain
current outcomes, not every historical revision. `pr_autofix` stores one mutable
row per PR, not a pass journal, so earlier or already cleared passes cannot be
reconstructed. GitHub replies written directly by workers are not separately
attributed in these tables; they are not inferred from comments or counted as
Fleet question replies. This audit describes the recorded candidate population,
not all autonomous activity.

Candidates are ordered by SHA-256 of the versioned audit seed, the capture week's Monday,
and the decision ID. Taking the first five gives a reproducible random sample
independent of query order. Duplicate IDs count once. If only two candidates
exist, the report says two available and lists two; it never fills the sample
from outside its window.

The existing private state root (`~/.local/share/fleet-improvement`, mode 0700)
contains `audit.json` for the current week and
`weeks/<capture-week-monday>/audit.json` for the frozen report. Each selected
decision also has a mode-0600 JSON evidence snapshot in that week directory,
including its source table/key and recorded answer or pass/head. Approval and
question links open that private snapshot; an autofix link opens its GitHub PR
and retains a separate `evidenceUrl` to the snapshot. Weekly snapshots remain
until operator removal, independently of daily raw-evidence retention.
No audit evidence is sent to Pi or published in a PR.

The same read-only snapshot supplies `audit.factory`. It uses the closed UTC
week above, with the opening instant included and the next Monday excluded.
It adds no candidate to the sample.

| Counter | When it counts |
| --- | --- |
| `orders` | Delivery or abandonment at order closure |
| `studies`, `proposed` | Completed or failed studies and their proposal count when the study ended |
| `decisions` | Improvements started or dismissed when the owner decided |
| `learning` | Outcome and cause assessments, confirmed restarts, dismissal reasons, activations, verdicts and experiment results recorded that week |

Within `learning`, only the last revision of a given kind for the same order
or improvement in the window counts. An abandonment stays in `orders` even
when the owner records its cause with an unknown delivery outcome. An older
dismissal without a reason counts as `unspecified`. Before schema 109, a
week with dismissals reports them under `learning.dismissals.unspecified`
and leaves the other learning measures `null`. A later week can count
a correction again. It cannot change an earlier frozen report.

These are counts alone. Missing tables or unreadable values make the affected
group `null`. Zero means the query succeeded. More than 10,000 matching rows
from one source make the weekly audit unavailable with reason
`audit-source-limit`. The week remains open for a later retry.
Weeks saved by an earlier release may have no `factory` at all. The daily judge
receives none of these aggregates.

A reader of `audit.json` sees the window,
selected/available counts, coverage and links. Missing files, unavailable reads,
empty weeks and old saved weeks remain distinct. A source failure replaces the
current audit pointer with an unavailable status rather than presenting an older
sample as current. `fleet-improvement status` and `report` include the audit of
the completed daily run. Previously completed days keep their original reports
and are not replayed; restage the job to include the new pinned source file.

## Publication

Only these source files qualify: `docs/operations.md`, `docs/threads.md`,
`docs/agents.md`, `skills/fleet/references/output.md`. The old relative `.md`
target must be absent, the link must occur once, and the replacement must be a
regular document under `docs/` or `skills/fleet/references/`. Contained `..` is
allowed; symlinks, escapes, control-character paths, complex/fenced/commented Markdown and unverifiable heading
fragments are refused. Candidate search is bounded to 1,000 files, depth eight,
and eight offered IDs. Pi selects an ID during its single daily call.
The action target must identify exactly one cited link proof at that target.
Preparation accepts CRLF line endings while retaining the other whitespace
checks; it never normalizes the source bytes.

At most four link proofs are offered and retained. If the optional oracle
refuses the tree or a document (including invalid UTF-8 or a size violation),
that day offers no link repairs; usage and review collection still proceeds.
`linkCoverage` in the pack and `coverage.links` in the report expose the refusal
as `unavailable`, or a four-proof limit as `bounded-partial`. Applying a patch
still requires a fresh successful oracle run, without relaxing its refusals.

The oracle qualifies simple paragraphs, not arbitrary Markdown. It skips quotations, indented continuation lines, list markers followed by more than one space, paragraphs containing backticks/HTML/backslashes, and files with a fence outside column zero, an HTML block, `$$` or a bare CR line ending. LF and CRLF stay supported without normalizing source bytes. Heading anchors use the same qualifier. These deliberate false negatives keep code examples out of automatic drafts; ordinary prose and single-space list links remain eligible.

The host recomputes the oracle, applies only the href change in an isolated
worktree, checks the diff and revalidates `origin/main` before the first push.
Repository identity uses the stored origin URL, so the documented native Git
SSH `insteadOf` rewrite remains effective.
The pinned `gh` path is shell-quoted when used as Git's credential helper.
First push uses an empty expected lease. A global open generated PR blocks
another. Ownership requires a retained preparation receipt and the same head repository/owner; a fork or unrelated branch prefix is not adopted. Public title/body are fixed host text; no private evidence or model
prose enters them. If no eligible link exists, no PR is created. Publisher tests
with fake GitHub do not establish that a real PR was published.

## Recovery and retention

Pi Durable uses real SQLite audit/collect/judge/prepare/publish checkpoints, isolated per UTC day so yesterday's task cannot execute today's handlers. A separate
SQLite EXCLUSIVE transaction provides the process owner lock; SIGKILL releases
it. Every model invocation, push and PR create has a fsynced input-hashed intent
before spawning. A missing result remains `unknown`; the job never blindly
resubmits a paid call. On a later explicit invocation, up to three failed-task
reconciliation passes may reuse artifacts/receipts and check existing remote
effects. Ambiguous negative lookups stop. This protects against process crashes,
not power loss or a malicious process with the same UID.

The first repository clone uses a private `.clone-*` sibling and a promotion
receipt written only after clone success. Interrupted incomplete clones never
become the managed repository; a completed promotion can resume after a crash.
Missing or foreign promotion paths refuse. No existing unmarked repository is
adopted or deleted.

If collection detects a dirty or index-locked managed checkout, it preserves
the files and lock, continues metrics/review analysis, and disables link
inspection and publication for that day. Reports expose the fixed repository
coverage reason and `repository-unavailable` publication status. Restoring that
checkout requires operator inspection; the job never resets, cleans or deletes
unknown working changes or an index lock. A foreign origin still blocks the day.
Repository command failures, including an SSH authentication refusal while
cloning or fetching or a network timeout, also allow usage and review collection to
continue; that day completes without link drafts and is not retried. The report records
`coverage.repository: command-unavailable` and disables link inspection and
publication with `repository-unavailable`; it never publishes from a stale base.
Check the managed repository's native Git access (the host's SSH key for the
rewritten GitHub remote) before expecting new link drafts.
If a required phase still fails, private `status` and `report` retain its underlying
coded error in `reason` (lowercase letters, digits and dashes, at most 64), such as `command-unavailable` for review retrieval or
`sample-source-changed` for collection. `daily-phase-failed` is the fallback for
any other thrown value, so a path or parsed text never reaches status. Command stdout/stderr is not copied into status.

The phase catch also retains the latest failure for that day in
`durable/YYYY-MM-DD.failure.json` under the private job state directory. It
contains only `day`, `phase` and `message`; the message is bounded to 2,000
UTF-16 units without splitting a surrogate pair. Thrown strings are retained;
values without a readable text message use the coded fallback. The directory
is private (`0700`) and the artifact is atomically replaced with mode `0600`.
Unsafe targets are refused. A diagnostic write failure never replaces the
original coded failure or prevents its recovery checkpoint. A successful retry
preserves the diagnostic for local inspection; it is not copied into status,
reports, logs or generated PRs. Inspect this file locally after a scheduled
failure, and keep its contents private.

After a retained, input-bound PR-create intent, recovery accepts a same-owner,
same-repository PR on the recorded branch even if a human marks it ready or
changes its head. A changed head is recorded as stale while the original commit
proof is preserved. Without that intent, the exact prepared commit and draft
checks still apply; a fork or mismatched intent is never adopted.

An incomplete local preparation stays unknown for that day and never re-enters
its filesystem mutations. An unchanged pending link may use another day's new
branch without another judge call, after the normal source and publication
checks. No partial worktree is automatically removed or force-reused.

An expired input for an unresolved claimed judge remains unknown or blocked for
operator reconciliation. Empty current evidence cannot turn it into a completed
no-action day, and no replacement input or new paid call is created.

Selected raw evidence expires after 30 days and per-day aggregate reports, including baseline metrics and source-manifest hash, after
90 days. Completed judge receipts are compacted to output hash/model/usage after 30 days; pending action records remain available. Compact pending/unknown effects and action/day fingerprints are retained;
the 1,000-record cap refuses new work rather than evicting uncertain state.
Only the manifest hash and bounded collection fields are persisted, not the
full per-file manifest or unused review copies. The artifact limit stays 4 MiB.
The SQLite files and small effect receipts retain orchestration metadata.
Expired no-effect day directories are removed before checking the day capacity.
Completed SQLite checkpoints still prevent replay after their reports expire.
Preparation and uncertain-effect receipts remain intact; 1,000 retained days
with such artifacts still refuse new work rather than evicting recovery proof.
Investigate `latest.json` and per-day receipts locally; do not delete an intent
to force a retry. Unknown paid calls need an operator decision outside this MVP.

Rollback unloads only the managed job and restores the previous absent launcher
and plist, preserving private state:

```sh
node scripts/daily-improvement/install.mjs rollback --home /opt/me
```

Rollback checks the owned targets and the idle loaded service, unregisters the
manifest, and preserves settings and execution history. Re-activate the same
root, or stage another version and activate it after rollback. The current
installer reads the previous 09:00 receipt format and preserves the owner's
calendar across version changes. A pre-editor runner retains its original
commands and recording behavior until upgraded.
