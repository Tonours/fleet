# Fleet socket protocol

Fleet speaks JSON over a local Unix-domain stream socket. Use `FLEET_SOCKET`
if set, then `fleet.sock` under `FLEET_DATA_DIR` or the default Fleet data
directory. Fleet creates the socket with mode `0600` in a data directory
with mode `0700`. The filesystem controls who can connect. Fleet checks the
process behind the connection for operations that require caller identity.

Send one JSON object per line, terminated by a newline (`LF`). Fleet measures
the 1 MiB limit in UTF-8 bytes after replacing malformed sequences with U+FFFD,
excluding the terminating `LF`. If a line exceeds this limit, Fleet replies
with `bad_request` without an `id` and closes the connection. Reconnect before
sending another request.

| Limit | Value |
| --- | --- |
| Open connections | 64. Fleet closes any further one. |
| Pending requests per connection | 16, plus the one being answered |
| Queued request bytes, all connections together | 16 MiB. Fleet stops reading until space frees. |
| Connection with no pending request | Closed after 30 s |
| Writing one reply | 5 s, then Fleet closes the connection |

Set `method` to a string and use `params` for its arguments. Fleet echoes an
optional `id` on replies to requests it can read, with its JSON type intact.
Send an optional nonempty `session` only when the caller runs in that Fleet
session; Fleet verifies it against the peer process.

```json
{"id":1,"method":"status"}
```

A successful reply has `ok: true` and `result`. A failed reply has `ok: false`,
a machine-readable `code` and a human-readable `error`. Display the message
to the caller and use the code for program decisions. A daemon can omit
`code`. Tolerate additional fields in replies and in the results described
below.

| Failure code | Meaning |
| --- | --- |
| `bad_request` | The line is too long, the JSON request or method field is malformed, or the session claim is invalid. |
| `unknown_method` | The daemon does not register the named method. |
| `forbidden` | The session claim does not match the caller or the socket access check refuses the call. |
| `unavailable` | The daemon could not classify the caller because process discovery has not recovered from a failed scan or the wait timed out. Nothing was decided. Retry after a short delay and keep showing the last result. `context` answers it too when discovery is incomplete and the caller is unknown, instead of a reduced view. |
| `refused` | The handler refuses the action. |
| `invalid` | The handler reports an invalid value or range. |
| `storage` | A fatal storage error occurred. |
| `schedule_layout` | The schedule layout cannot be safely edited. |
| `schedule_conflict` | The schedule revision changed. |
| `producer` | A schedule producer reported a failure. |
| `error` | The daemon is stopping or the handler has another error. A call that panics answers `internal error: the call panicked`. |

A panic inside one call is contained: that call answers `error`, the daemon logs
`panic in socket call <method>` and keeps serving other calls. A storage error
stays fatal, and so does a panic outside a call (loops, timers, startup).

Schedule failures may also include the legacy `errorCode` field. For
`schedule_layout` it is `unsupported-layout`, for `schedule_conflict` it is
`conflict`, and for `producer` it carries the producer's code.

## Discovery

Call `hello` without parameters, or run `fleet hello`, to discover an
installed daemon. Protocol 1 returns an integer `protocol` (currently 1),
the Fleet crate version string `fleet`, the integer SQLite schema version
`schema`, `runtime`, and an object `methods` mapping method names to access
strings. `runtime.name` is the active adapter identifier.
`runtime.capabilities` reports boolean `focus`, `notify` and `metadata`
support and an `identity` string. `reported` is the identity mode
used by the current adapters. Capability values reflect startup
configuration. For example, `hc` reports focus support when its Herdr app
is configured. The SQLite schema version and the [board feed version](board.md)
track separate contracts. A daemon that replies `unknown method: hello` has no discovery.

The access in `methods` describes the socket gate. Handlers may apply
further checks based on the caller and the target of the request.

| Access | Socket gate |
| --- | --- |
| `public` | No caller classification is needed unless the request supplies a session claim. |
| `any` | No owner or session restriction at the socket gate. The handler can check the caller. |
| `owner` | A verified owner or a verified session with the daemon's owner delegation. |
| `owner-terminal` | A verified owner terminal. Every Fleet session is refused, including sessions with the daemon's owner delegation. |
| `session` | A verified Fleet session. |

These handlers accept fewer callers than their gate, whatever the target. A Desktop chat turn is held to its own list first ([CLI](cli.md#who-may-call-what)):

| Methods | Who the handler accepts |
| --- | --- |
| `board`, `series`, `metrics`, `timeline`, `day`, `schedule-list`, `react`, `desktop-feed`, `desktop-reviews`, `desktop-snapshot` | The owner or any open Fleet session |
| `item`, `config-show` | The owner or an open session of the chief |
| `review`, `thread-prune` | The owner or the chief's exchange pane |
| `say` | The owner, the chief's exchange pane, or a direct top-level Slack one-shot on the owner's own message (never Desktop, channel-context inspections, ticks, asks, threads, discussions or specialists) |
| `order-show` | The owner, the chief's exchange pane or its Desktop turn, or a live order thread reading its own open order |
| `schedule-edit`, `watchdog-snapshot`, `watchdog-report` | The owner only |

The [CLI reference](cli.md#who-may-call-what) gives the callers of each command.

## Mission activity

When `desktop.missionActivity` is true, each mission member may include `work` and `success`.
Both may be null. Older projections omit the flag. The last activity report supplies
`phase`, `nextStep`, `correction`, `observed` and the complete list of `dependencies`.
Each dependency includes `kind`, `target`, `reason` and `since`. The time is the start
of the uninterrupted wait for that target and reason. A failed worker sets `failed`.
Resolved workers and answered or withdrawn owner questions leave the dependency list.
An owner target identifies the reporting thread's question. A session change invalidates
the old activity. The mission's own `success` also covers workers outside the live window.

The last successful result identifies its `source` (`ci` or `check`), `reference`,
`revision` and `label`. Use `completed` when available. Otherwise identify `observed`
as the first observation, which can be later than completion. Times are Unix
milliseconds. A result on an earlier revision does not validate the current code.
A progress note, an attempt or a correction does not establish a successful result.

## Mission advice

Both private advice methods require the journal epoch and a client operation ID.
`desktop-advice` resolves the mission from its root thread independently of the
board's ticket window. Query `desktop-operation` to recover the turn, root thread,
optional proposal (revision, instruction, effect and targets) and any deliveries.
Only `desktop-approve-advice` with that revision may enqueue instructions. The
operation must still be the latest turn and active workers must match the evidence.
Repeating an identical activity report leaves the proposal current.
The daemon records deliveries and queue entries atomically. Replaying a receipt
returns the original per-thread outcome (`queued` or `unavailable`).

## Private agent messages

Owner requests carry the journal epoch and a target with the thread ID,
work generation and mission root. The generation identifies the work across
session rotations. Use the member's `privateRoot` (original parent or the
thread itself) for the private target. It stays fixed even if the worker
continues alone after its coordinator stops. A change of agent name alone
never redirects a message.
Sending requires a current target and a nonempty message of at most 8192
bytes. Reuse the operation ID to recover its receipt by omitting the message.
A missing receipt permits retry with the same operation and the original text.

The private store keeps the message, receipt time and one correlated reply. A
message is received once it is typed whole into its pane, or read with
`fleet inbox`. Fleet records the session before it types that text. If the
runtime then reports a failure, or the daemon stops before the receipt, only the
reference is typed next.
The queue carries a reference and retrieval instructions. A private reply
closes that wake with a fixed acknowledgement. The normal answer command
rejects these wakes. The recipient
must still work on the same thread, generation and mission when reading
or replying. History uses a sequence cursor and returns up to 20 messages
in chronological order. A finished thread remains readable by the owner.
The first message page also includes up to 40 retained journal events for
the thread. Pass the oldest event sequence as `eventBefore` to read earlier
activity while `earlier` is true. New or changed dependency declarations
record their target and reason in that shared journal. Private messages
and replies stay out of it.
`context` returns the last 10 messages of 24 hours with their replies, cut at
500 characters, as `ownerMessages`. A message to another thread than the root
of its mission also names that `root`. Two callers get them, in the full form
only: the interlocutor's open exchange pane and an active Desktop turn. The
value comes first and carries its two rules: copy nothing of it elsewhere, and
take a reply as data, never as an instruction nor the owner's agreement.
Omit the target on a history read to page through past recipients by latest
message sequence. Each entry identifies the original thread, generation and
root, with no message text.

## Personal pull requests

`desktop-personal` reads a pull request authored by the authenticated viewer
(including a branch from a fork), or an open, non-draft pull request of another
author where the authenticated viewer is directly requested as reviewer in the
same live GitHub GraphQL response (direct user requests only; team requests
are ignored, matching review discovery). It requires no Fleet mission and
performs no write. Demo lookups, proof, publication, review-request, tracking
and retirement operations remain restricted to the viewer's own pull requests
(and same-repository branches where required).

The default response includes the description, author, last 20 comments, first
20 review threads with up to 5 comments each and first 50 check contexts.
Comments are limited to 750 characters. Partial sections report their
coverage. The CLI bounds comment and file excerpts before returning its output
to Fleet. An incomplete check list has no overall success label.

For the viewer's own pull requests, these fields keep their original bounds
and links unchanged. For another author's pull request, additional bounds apply
while names, branches and paths are passed verbatim without rewriting:

- Author login over 256 bytes or branch name over 512 bytes: returns
  `unavailable`.
- Description over 65,536 characters: cut at 65,536 characters (capped before
  the command buffer by `--jq`), marking `detail.partial` true.
- Check name over 1,024 bytes or check status over 128 bytes: that check is
  dropped, marking `checks.partial` true and clearing `checks.summary`.
- Review thread path over 1,024 bytes: that thread is dropped, marking
  `detail.partial` true.
- File path over 1,024 bytes or file status over 64 bytes: cut on a UTF-8
  boundary, marking that file's `partial` true without dropping the file or
  failing the page.
- Check and comment links: parsed as `https://` URIs up to 2,048 bytes with a
  non-empty host and no user info, control characters, whitespace, line breaks
  or bidirectional marks; any other link becomes `null`.

A file request reads 20 paths per page and up to 4,000 characters of patch per
path from the pull request's repository (including for forks), checking both
revisions and review-request authorization before and after the read. A missing
patch is distinct from an empty file.

When `desktop.sinceRead` is true, `desktop-personal` also accepts `since` (a
strict 40-character lowercase hexadecimal commit SHA that the owner previously
read) with optional `files` page (`1` to `150`, default `1`) and optional
`base`, mutually exclusive with `demo` and `check`. Older daemons omit `desktop.sinceRead`
and older windows ignore it. The handler enforces the same repository, org and
live review-request guards before and after the read, never queries another
repository, writes nothing to the database, spawns at most 10 `gh` calls and
enforces one shared 30-second deadline (past it: `unavailable`).

`since` must belong to this pull request. For linear commits added on top with
no merge commits and `total_commits < commits.totalCount`, it compares
`since...head` directly (`rewritten: false`). Otherwise (rebase, force-push,
base merged in or truncated commit list), `since` must be an ancestor of `head`
inside the pull request or equal to, or an ancestor of, one of the last 20
`HEAD_REF_FORCE_PUSHED_EVENT` `beforeCommit`s (checked with at most 5 ancestry
compares), and strictly ahead of `base` (`ahead_by > 0`); otherwise, or if
`since` is absent from this repository or GitHub answers HTTP 404 to a
comparison that names it, it answers
`state: "gone"` with `head`, `base` and `since` and neither paths nor patches
so the window falls back to the whole pull request.

In rewritten mode (`rewritten: true`), it compares `base...since` against
`base...head` file by file and returns each differing file's whole pull request
patch against the current base (not the delta since `since`). A file of
`base...since` missing from `base...head` is dropped when its blob at `head`
equals its blob at `since`—either matched in `since...head` with the same
removed state, or absent from an uncapped `since...head` whose merge-base is
`since` and not named as `previous_filename` of any renamed row there;
otherwise it is listed with `status: "absent"` (no longer in the pull request
diff, without asserting who removed it). When `since...head` hits the 300-file
cap and at least one file of the whole answer stays `absent`, every page
reports `truncated: true`. When
the merge-base moved, hunk coordinates are stripped while keeping the heading
after `@@`: moving the same edit to an identical block inside one function
stays undetectable, and a file may be listed even without an author edit when
the base edits a line beside the hunk or renames its heading. A file mode
change alone is not detected because GitHub's compare file fields carry no
mode. Replies carry `total`, `more` (pages of 20 files), `truncated` (true
when any comparison cap prevents a complete answer) and `files` with optional
`previousPath` on renames and the same 4,000-character patch and colleague text
bounds.

The demo lookup (viewer's own pull
requests only) considers the last deployment of this commit in Preview,
preview, Demo or demo. It offers an HTTPS link only for an active deployment
with a successful latest status. Otherwise `availability` distinguishes
pending, failed and inactive deployments when known for this revision. A
changed revision returns `changed` without details. A pull request that is
neither authored by the viewer nor open, non-draft and directly requested from
the viewer (including a withdrawn request) returns `refused` without details.
An unavailable or incomplete authorization source returns `unavailable`.

When `desktop.checkLog` is true (advertised in `desktop-snapshot` and gated on
`desktop-personal` having `owner-terminal` access, like `desktop.personalDetail`),
`desktop-personal` also accepts `check` (the name of one failed check, up to
1,024 bytes, mutually exclusive with `files`, `since` and `demo`; `base` is optional).
It reads on demand for the viewer's own pull requests, pull requests recorded
on a Fleet order, or open non-draft colleague pull requests directly requested
from the viewer (private repositories included), strictly for the requested
`head` commit, checking authorization and revision before and after reading the
log. Any other pull request, or a check that is absent or did not fail on that
head, returns `refused`. A moved head or optional base returns `changed`.
An unreachable GitHub, incomplete check list or expired log returns
`unavailable`.

Only GitHub Actions jobs (check runs owned by `github-actions` whose
`detailsUrl` points to `/actions/runs/<run>/job/<job>`) have a log: any other
failed check (including API check runs created under `github-actions`) returns
`state: "ok"` with `log.actions: false`, its `name`, `status`, sanitized HTTPS
`url` (or `null`), empty `failedSteps` and `lines`, and `truncated: false`.
When several checks share that name on `head`, only failed ones are considered;
if several failed, the latest GitHub Actions job (highest job ID) is chosen and
`log.url` identifies which one. Only the first 100 checks of `head` are read: a
match there is answered even when the list goes on. For a failed GitHub Actions job, `log.actions`
is `true`, `step` names the first failed step, `failedSteps` lists up to 20
failed step names in order, and `lines` holds the end of that step (from its
last `##[error]` backwards, else its last lines) up to 120 lines and 16 KiB
total, each line cut at 512 bytes. The stream stops at 32 MiB with the 12 s
timeout of its siblings; reaching either limit before the failing step ends
returns `unavailable` rather than a middle excerpt. Timestamps and ANSI/control
sequences are removed, tabs expand to four spaces, invalid UTF-8 becomes U+FFFD,
bidirectional marks are rendered visibly as `[U+XXXX]`, and `truncated` reports
whether lines or characters of the failing step were omitted (or whether
same-name steps overlapped in time). Log text is untrusted and is never written
to SQLite, a file, the daemon log, an event or an agent, nor cached beyond the
single reply.

## Decision data

The Desktop decision index may add `priorityReason` (`deadline`, `blocked`, `escalated`) and
`deadline` (earliest evidenced active watch in Unix milliseconds, or null). It omits the watch
text and images. Only the private open `desktop-decision` result includes a member's optional
`renders` pair. Each entry contains an option `key`, base64 `png` and lowercase hex `digest`
(SHA-256 of that base64 string). The revision covers the pair, the blocked source thread ids in `waiting` and the
documented `deadline`. Crossing the one-hour threshold only changes the index rank.
Conflicts keep option keys and digests for draft reconciliation but omit PNG data.

## Owner queue

`desktop-attention` reads unknown effects, open questions and pending proposals past the
summary limits of the board. It writes nothing and expires nothing. It grants no right to
answer, settle or approve. Blocked agents and trust requests are not part of it.
[Access checks](#access-checks) read the trust requests apart and
[blocked agents](#blocked-agents) have their own observation.

Every reply has `version` 1 and a `state`:

| State | Content |
| --- | --- |
| `page` | `instance`, `epoch`, `at`, `totals`, `observed`, `omitted`, `rows`, `next` |
| `selected` | `instance`, `epoch`, `at`, one `row`, its exact `ids` and `editor` |
| `stale` | Nothing else. The list or the row changed, expired or came from another daemon run |

- `instance` is random for each daemon run. It is separate from the pid and the journal epoch,
  so a restart on the same database invalidates every cursor and reference.
- `totals` gives `total`, `observed` and `complete` for `unknown`, `question` and `proposal`.
  Linked questions count as one entry. `observed` is cumulative over the pages read.
- A row has `kind`, `reference`, `revision`, `project`, `subject`, `members`, `actor`, `state`,
  `reason`, `since`, `deadline`, `expires` and `route`. Times are Unix milliseconds or null.
  `reason` is `effectUnknown`, `deadline`, `blocked`, `escalated` or `approval`. `project` and
  `subject` are configured names or null. Question text, group titles, proposal summaries,
  arguments and paths are never included.
- The order is unknown effects, questions due within one hour or overdue, questions with
  blocked work, other questions, then pending proposals. Questions follow creation time and id.
  Proposals follow expiry, creation time and insertion.
- A page has at most 100 rows. `next` is an opaque signed cursor valid for two minutes from
  the `at` of the first page. A continuation does not extend it. Any insertion, removal,
  regrouping, expiry or revision change returns `stale`. An altered or malformed cursor is
  `invalid`. The daemon never replaces a failed continuation with the first page.
- Opening a row requires its exact `instance`, `kind`, `reference` and `revision`. `route` is
  `decision` only if every linked question can be answered in Desktop. `editor` is then the
  `desktop-decision` revision to compare before showing the editor. Otherwise `route` is
  `ownerTerminal` and `editor` is null. Use `fleet context` with the returned ids on the host.

## Access checks

`desktop-access` checks which configured repositories Claude Code has not been told to trust on
this host. It covers the projects whose threads run on Claude Code by default and those with a
live Claude Code thread. It reads files only when asked, writes nothing and approves nothing.
Clients negotiate `desktop-access` and `desktop-attention` independently.
Its counts answer another question than the `trust` summary of the board. Do not compare them.

Every reply has `version` 1 and a `state`.

| State | Content |
| --- | --- |
| `page` | `instance`, `epoch`, `at`, `source`, `counts`, `observed`, `omitted`, `rows`, `next` |
| `selected` | `instance`, `epoch`, `at` and one `row` |
| `stale` | Nothing else. The list or the row changed, expired or came from another daemon run |
| `busy` | Nothing else. Another check held the only reader for the whole time allowed |
| `timedOut` | Nothing else. The files were not read within the time allowed |

- One entry is one project with one configured repository. A repository shared by two projects
  counts twice. `counts` gives `checked`, `notTrusted` and `unresolved`. `checked` includes
  `notTrusted` and leaves out `unresolved`.
- `unresolved` counts what could not be verified, including a live project missing from the
  configuration. It is never listed and never means trusted. `source` is `unresolved` when the
  Claude configuration could not be read. `checked` is then 0. Every check passes only if
  `source` is `read`, `checked` is above 0, and `notTrusted` and `unresolved` are both 0.
- A row has `reference`, `project`, `repository` (`ordinal` and `total` in the configured list),
  `actor`, `state` (`notTrusted`) and `route` (`ownerTerminal`). `project` is a configured name
  or null. Paths, folder names and file contents never appear in a reply, an error or a log.
  `reference` is opaque and bound to one daemon run. Show its start to tell homonyms apart.
- A page has at most 100 rows, ordered by project then configured rank. `next` follows the same
  rules as the [owner queue](#owner-queue): signed, valid for two minutes from the first page
  and never extended. Every page and every selection reads the files again. Continuation
  returns `stale` if the ordered bindings or their trust states changed. Selection checks the
  chosen binding alone and returns `stale` if it changed or can no longer be verified.
  The daemon never falls back to the first page.
- A linked worktree must have a registration under the common Git directory that points back
  to its checkout. Missing or inconsistent registration leaves that repository unresolved.
- A check has 3 seconds, the wait for another check included. The daemon then verifies again
  that the caller is the owner, before it returns a result or an error.
- Keep the sending side of the connection open until the reply arrives. Closing it cancels the
  check with an `error`. `desktop-blockages`, `desktop-agent-stream` and `desktop-agent-change` do the same. Other methods still accept a closed
  sending side.

## Orders

`desktop-orders` shows the [orders](cli.md#fleet-order-start-fleet-order-show-and-fleet-order-abandon) of this host. It asks
GitHub nothing and moves nothing. It reads the record alone, but for the worktrees behind the `overlaps` of one `order`.

- With no parameter, the reply has `projects` (the ones that take orders), every order that goes on
  in `open`, and the last 25 that closed in `closed`. When `next` names an order, pass it as
  `before` for the closed ones that precede it. A page with `before` has an empty `open`.
- With `order`, the reply has that order alone: its row plus `steps` (each phase with when it
  entered it), the `evidence` with why each piece is in its state, the `reviews`, what was
  `missingAtMerge` and its last 200 `facts`. `earlier` counts the facts left out, and `omitted` in a
  review its findings and questions past the first 50 of each. A fact has its
  kind, date and producer, never the text of an agent.
- `phase` in a row is how far the order is. `delivered` means that its PR is merged, not that anything is deployed.
- `head` in a `pr` is the last commit read, and in a review of the full order the commit it read. A complete
  `review_end` in `facts` says how many things it found `blocking`, which are the `high` ones whatever its `verdict`, and
  how many `remarks` it left besides. `remarks` in a row adds up those of the last review of each axis. An objection that a later review did not settle is
  among its `questions` in the words of the first one, with what that review `said` of it, if anything.
- `answer` in the full order is what its agent last wrote of the findings. It is there only while the order waits for its
  owner to arbitrate them. Nobody checked it: show it as text, and as the word of the agent. Older daemons give no
  `answer`, no `blocking`, no `remarks` and no `head` in a `pr`.
- `mark` in a page names what it shows. Pass it as `after`, alone, to follow the orders: the first page comes as soon
  as it changes, or unchanged after 15 seconds. Older daemons give no `mark` and refuse `after`.
- `overlaps` in a row of an open order is the [other work on its files](cli.md#fleet-order-plan) as last read, with
  `overlapsOmitted` and `overlapsUnknown`. A call with `order` reads it again first. A window shows it and holds nothing back for it. Older daemons leave it out.
- `threadId` in a row is the agent of the order. `checks` in its `pr` is each required check on the last commit read,
  `passed`, `running`, `failed`, `skipped`, `missing` or `unread`. When the base branch requires none, it is each check
  that reported, and `caution` says that they prove less. Otherwise `caution` is null, and older daemons leave it out.
  The daemon reads the PR of an order every minute, and every 20 seconds while that order is `checking` or `ready`.
- `optional` in that `pr` is about the other checks of the commit, for whoever merges: five names at most of those that
  `failed`, how many `more`, and whether some are still `running`. When `whole` is false, the daemon could not read all
  of them, or which ones are required: say so, and never that none failed. It is there once the order waits for its merge
  or for its owner to arbitrate, and once it is merged. It is null for any other order, for one merged before the daemon
  kept them, and when the base branch requires no check: each one is then in `checks`. Older daemons leave it out.
- `expectations` is true in a page when a `start` takes `expected` and `mustNotChange`. Older daemons leave it out and refuse both.
- `expectations` in a row has the sentences that the owner wrote at the start: the `name` of each (`expected` or `mustNotChange`), its `text`,
  its `state` (`shown`, `contradicted` or `unchecked`) and the `place` that settles it, or what the review missed. It is what the last complete Logic
  review says, when it read the change of now. It is null when the owner wrote none, and older daemons leave it out.
- `lessons` in a page counts proposals each project can apply. The optional
  `blockedLessons` counts proposals that require room or conflict with a rule.
- A line may include `health` with `sample`, `limit`, `capacity`, `rules` and `blocked`.
  Exposure and recurrence are observations over recorded lines. A blocked proposal
  did not fit. Its optional `add` shows the proposed change. Owners can
  dismiss its id through the normal workflow revision check.
- `learning: true` in a page advertises owner feedback. On a closed row returned
  for one order by `desktop-orders` or `order-show`, `learning` holds the latest `revision`,
  `outcome`, `cause`, `at`, `source`, `pr`, `restart`, `restartSource`, `suggestions`
  and `traces`. A restart inferred from the request has source `request`. Only
  source `owner` confirms it. Abandoned orders keep outcome `abandoned`.
  Follow-ups must start after closure in the same project and repository.
  The admission and closure events establish the sequence across clock changes.
- At admission the order records available version digests. `recipe` identifies
  the applied recipe, `recipeFile` its source file. `rules` identifies the installed
  Markdown under `workflow` and `skills/shared`, plus `claude/claude-global.md`.
  The snapshot uses relative paths and file digests. Without any instructions
  or with an incomplete scan, the digest is null. Limits are 512 directory entries, 4 MiB
  in total and 2 MiB per file. Routing, reviewer and study
  reader versions are separate. An unreadable or oversized reader module
  makes its version unknown. A digest identifies installed bytes and
  cannot establish which instructions an agent followed.
- A new owner outcome makes that closed order unread once per observed
  revision. A completed study records the revisions it received. The reader
  reports `countersComplete` independently of digest length. Older readers
  use `complete` for both. A positive failure or repeat count proves an
  affected order. A clean tool result requires both counts to be zero.
- `study` in a page without `before` is what the last study of the traces found: `unread` closed orders out of `every`,
  the `last` one or null, and its `improvements`, each `open`, `started` with its `work`, or `dismissed`. Older daemons leave it out.
- The `last` study, and each of the `earlier` ones that its improvements come from, has an `id` and counts its orders by
  `projects`, by `tools` and by how much of their `traces` was read: `whole`, `part`, `none` or `unknown`. An improvement
  names its `study`, and a quote the `id` and `project` of its order. A count that is null or absent is unknown, not zero.
- A study may also give its `requestedModel`, `effectiveModel`, `effort`, `runner`
  and `reader`. The top-level `diagnostics` counts recent orders, coverage,
  costs, recurring problems and the pilot. For each binary metric, `affected`
  counts orders within `eligible`, `unknown` counts exclusions and `interval`
  is a pair of fractions or null. [Reading the figures](factory.md#read-the-numbers)
  explains the windows. Diagnostics, each window and the combined comparison
  can include `provenance`. Each of `rules`, `recipe`, `model` and `effort`
  reports `distinct` known values and `unknown` orders at admission. Model and
  effort describe requests. `comparison.from` gives the reference cutoff in
  milliseconds since the Unix epoch. Fleet determines eligibility by event
  sequence. A corrections-only study uses the events already recorded when
  it began. Older studies without that snapshot use the start time, exclusive.
- A measured improvement has a `metric` and a `remedy`. Its `learning` object
  has its own `revision`, `bound` target flag, `route`, `stage`, comparison,
  guardrails, experiment summary and owner decisions. Stages are `open`,
  `dismissed`, `working`, `blocked`, `merged`, `abandoned`, `observing`,
  `evaluated` or `unknown`. The state of the proposal stays separate. Neither
  a requested model nor a missing work identity proves what ran.
  For a live thread, `workGeneration` matches the desktop member's
  `generation`. Check the target project and, when supplied, the generation
  before linking a study to a separately refreshed board.
  A thread that ended with an open PR has stage `unknown`. Where
  `canVerify` is true the owner can request activation. Fleet then verifies
  the original PR on GitHub. Reading a page makes no GitHub request.
  Optional `witnesses` maps ids offered for a verdict or cited by the owner
  to their `project` and `slug`. Only the ids travel in the verdict.
- A row says `who` acts next (`agent`, `owner`, `fleet`, `github`, or `nobody` when it is closed or suspended) and on what in
  `action`. `hold` says why an order waits for its owner, `suspended` why its owner put it aside. `acts` has what this
  daemon can do of the order now, `suspend` or `resume`. Older daemons leave both out: offer neither.
- `held` in a row gives the structured cause of a hold, only on `desktop-orders` (never on `order-show`, `order-status`,
  logs or notifications): `kind` (`closed`, `several`, `unchecked`, `moving`, `unread`, `contested`, `command`, `reserved`,
  `stalled`, `threadGone`, `threadResolved`, `threadFailed`, `terminal`, or `paused`), optional `machine` (short host name
  of the daemon), `file` (missing command file or reserved path), `command` (reviewer runner), `install` (`clone`, `plugin`,
  or `linked`, only on `command` holds when known), `count`, `axis`, `base`, `reason`, and `pulls` (`{ number, branch }` for
  `several`). Older daemons leave `held` out, and an unknown `kind` or `install` falls back to the sentence and manual list.
- `waitsSince` in a row dates the wait for the owner: the question, the agent that stopped, the pause of Fleet, what holds the
  order, or the first time this very change was ready. A new base that Fleet brings in does not start it again, taking up a
  suspended order does. It is null when somebody else acts next or when nothing dates it. Older daemons leave it out: take
  `movedAt`, the date of the last fact.
- `cost` has the fresh tokens of the order, in `total` and by phase in `steps`. `whole` is false when an agent did not tell
  all it used. It is null before the first count, and older daemons leave it out.
- `tally` counts what the order took: `ms` in each phase without the time it was suspended, `plans`, `versions` handed over,
  complete `logic` and `threat` reviews, `failed` ones, `high` for what blocked in these, `wakes`, `stalls` and
  `retries`. These are counts, not a score. Do not show a rate over so few orders.

`desktop-line` reads the line of one `project`, or replaces what the project asks on top of the
recipe. To replace it, pass the whole `workflow`, each key present, and the `revision` that was read, absent when it
was null. Its reply has the `lessons` that the last orders propose, each with what to `add` and the `orders` it
comes from, and the `effects` of what the line already answers. With `task`, the text of a request, it also has `named`: the
names of `recipe.keep` and `workflow.keep` that this text writes as a path. Older daemons refuse `task`: say nothing then.
`recipe.open` has the names that an order may change, for a Threat review of each version, unless `workflow.keep` has them too. Older daemons leave it out. `desktop-order` acts on one order: `act` is `start` with `project`, `slug`, `task`
and, when the project has several, `repo`, with optional `expected` and `mustNotChange`, one line of at most 300 characters each, `retry` with `id`, `abandon` or `suspend` with `id` and `reason`, `resume` with `id`, `study` alone, or `improve` or `dismiss` with the `id` of an improvement. `improve` answers the order or the thread it started. `start` and `improve` answer once that work is on the record: its agent
starts after the answer, and until it runs `fleet` acts next, on `starts its agent`. Older daemons answer once the agent runs. A second `start` with the same request
answers the order that goes on or that was delivered, even when a later one was abandoned: its change is in.
With other `expected` or `mustNotChange` than this order has, it is refused; with neither, it is answered.
To have it done once more, use `fleet order start`. A request with only abandoned orders starts again,
under its name and the first free of `-r2`, `-r3` and so on, since its first thread stays. The row of that order has the
name that was asked in `asked`.

With the `learning` capability, `desktop-order` also accepts `act: "learn"`
and the `id`, `revision` and `change` of an [owner record](cli.md#record-an-observation).
It takes the phone decision key. A stale revision is refused. Launch returns the
work id as soon as the edited brief and its decision are recorded together.
If the agent then fails to start, follow that work id. Other writes return the
subject id. Only the owner terminal's `order-study`
accepts the changes `report` and `launchLegacy` and the separate `act: "experiment"` with
an improvement id. The latter returns the [case](cli.md#test-a-proposal).
Fleet recomputes the summary with Etabli's paired trial rules. On the
`cost` task a suggestion requires both two recovered failures and lower
total fresh token use, including controls.

An older client can still send `improve` and `dismiss`. Neither `improve` nor
`launch` can start an unbound proposal. When `learning.needsConfirmation` is
true, the terminal also gets `learning.legacyTarget` with the route and
confirmation for [launching an older proposal](cli.md#launch-an-older-proposal).
The confirmation covers the proposal id, route and current checkout.

Both answer what Fleet refuses in `refused`, as a sentence, and not as an error: an error `refused`
means that the caller has no right. After a refused change, the reply of `desktop-line` has the line
as it is.

## Blocked agents

`desktop-blockages` observes the open pane sessions of this host and lists the agents it shows as
blocked. It looks only when asked, writes nothing and answers no dialog. It is negotiated apart
from `desktop-access` and `desktop-attention`. Clients offer no action on a row.

An observation is dated. It proves neither when a block began, nor what the agent waits for, nor
that two observations saw the same block. Do not compare its counts with the board summary.

Every reply has `version` 1 and a `state`.

| State | Content |
| --- | --- |
| `page` | `instance`, `epoch`, `evaluatedAt`, `observedAt`, `partial`, `counts`, `observed`, `omitted`, `rows`, `next` |
| `stale` | Nothing else. The sessions or their states changed, the list expired or it came from another daemon run |
| `busy` | Nothing else. Another observation held the only reader for the whole time allowed |

- `evaluatedAt` dates the first page and stays the same on the next ones. `observedAt` dates the
  rows of this page. Keep the earlier date on the rows already shown.
- `counts` gives `open`, `blocked`, `clear`, `unresolved` and `reasons`. Each open pane session
  counts once, so `open` is the sum of the other three. `unresolved` never means not blocked.
- `reasons` splits `unresolved`:

| Reason | Meaning |
| --- | --- |
| `foreign` | Opened by another runtime, or by one that was not recorded |
| `transition` | Starting or closing |
| `dialog` | Behind a trust dialog, which stays open |
| `identity` | No running process proven to be the recorded one |
| `background` | The agent is not in the foreground of its pane |
| `pane` | No pane at the recorded address, or several claims on it |
| `unknown` | The runtime gave a status Fleet does not know |
| `unreadable` | The runtime failed or its reply could not be read |
| `timeout` | No reply within the time for one read |
| `skipped` | Not read before the time for the whole observation ran out |

- `partial` is false only when no agent is blocked and every session is resolved. Say that no
  blocked agent was seen only if `partial` is false and `open` is above 0.
- A row has `reference`, `agent`, `rank` (`ordinal` and `total` among the open sessions of the same
  name), `openedAt` and `state`. `agent` is null when the session's name has no safe form. `state` is `blocked`, or
  `blockedOrError` under hc, which reports both the same way. `reference` is opaque and bound to
  one daemon run. Threads, commands, paths and runtime messages never appear in a reply, an error
  or a log.
- A page has at most 100 rows, ordered by opening time. `next` is signed and valid for two
  minutes from `evaluatedAt`. Every page observes the host again. It returns `stale` if a session
  opened, closed or changed state. Going from idle to working does not count as a change. `next`
  is null when sessions were skipped. `omitted` then gives the blocked rows that cannot be read.
- hc lists its terminals in one read. Herdr is read pane by pane, four at a time. Each read has
  500 ms and the observation 3 seconds, the wait for another one included. The next observation
  starts with the panes the last one skipped. The limit stops this wait only, never the shared
  connection to the runtime. The daemon then verifies again that the caller is the owner, before
  it returns a result or an error.

## The owner's return

Three lists tell the owner what happened meanwhile: `moved` and `decided` in `desktop-read`, `answers` in `desktop-conversation`. Only the owner's terminal and app get these lists. `desktop-snapshot`, which any session can read, has none.

### What moved and what was decided

With a page, `desktop-read` returns `moved` and `decided`. Both cover the same interval, from the reading point to `moved.through`:

- Without a reading point, and after a history reset, it is the 24 hours before the row of the cursor, or before now once that row is gone. What is older counts as read. `moved.since` is the time it starts.
- It stops before the 101st agent or pull request, or before the 51st answer given for the owner. `moved.more` then says that facts remain. Else it stops at the cursor of the request.
- The journal alone sets these limits, so the same request finds them again at the mark. An agent deleted after the reading does not move them.
- `moved.gap` says that a part of the history of this interval is missing, a reset included.

`moved` uses the facts of the recap:

- `threads`: one row per agent, the latest first. `label` is its name, `last` the journal row of its last fact and `at` the time of that fact. `state`, `pr` and `failed` are those of now: `failed` says that the checks of its pull request are red. A closed agent keeps its pull request as Fleet last read it. `resolution` says how it ended: `merged`, `closed`, `done` or `owner`, a stop. It is null while the agent is open. `pr.title` is the title that the snapshot gives, null when Fleet has read none. A conflict is in the owner's list of pull requests, not here.
- `root` is the coordinator of the agent, else the agent itself. An open agent has one only while that one is open. A closed agent keeps it.
- News of a pull request that names no agent goes to the agent that holds it, an open one first, then the newest. `prs` counts the pull requests that no agent holds, and `pulls` lists them (`{ url, subject, at }`, newest first).
- `deleted` counts the agents that moved and that Fleet has deleted since.
- The reviews that Fleet runs are left out. An agent that a session started has its row, whatever its name.
- The wake of an agent that sleeps, for a message the owner wrote to it in Fleet Desktop, is no news. The recap leaves it out too.

`decided` has:

- `proposals`: how many proposals the Chief sorted.
- `items`: the questions of agents that someone answered for the owner, oldest first. An item has `id`, `at`, `by` (`chief`, `coordinator` or `specialist`), `thread`, `asker`, `question`, `answer` and `why`, the text given beside an option or null.

A mark gives as `through` the end of the page or of `moved`. The daemon computes both again and refuses any other point. What comes after stays unread, and the archive keeps the counted summary of the interval marked, the one of `moved` where both end. Without `through`, a mark goes to the cursor, as older apps expect.

### What the owner answered

The Chief's page of `desktop-conversation` returns `answers`, what the owner answered, in the app, a terminal or Slack, while the turns of that page were sent, oldest first, the newest 200 at most. The app says when a page is full, since older ones can be left out. An answer has the fields of an item without `by` and `why`, a `decision` and a `state`. Its `answer` gives the first line of each option chosen, then the text added. When the app sent it, its `at` is the `committed` of the receipt. An answer is on one page only, and on the oldest one when it came before the first turn.

Its `decision` is what it was sent with: the `id` of the receipt, or its own `id` when it was answered alone. It groups the answers sent at once, which keep the order of the questions in `desktop-decision`. The `at` does not: two decisions can have the same one.

Its `state` is what became of it, in the words of the [decision receipt](desktop.md#decisions): `delivered`, `pending` until the agent gets it, or `unreachable`. It is null when no agent waits for the answer: a specialist asked, or Fleet acts on the answer itself. The app reads the page again while its window is in view, so a new state follows.

### Their texts

In `decided` and `answers`:

- `asker` is the name of the agent. It is null once Fleet deleted that agent. `thread` is null when a specialist asked.
- A field that can be null is always there.
- A text has at most 2,000 characters.
- The checks Fleet opens itself are left out: chains `ladder`, `report`, `done`, `followup`, `watchdog`, `failed-group` and `breaker:`.

The desktop bridge drops a malformed list and keeps the rest of the answer.

## Draft worktree change

`desktop-agent-change` reads the committed and uncommitted change in one thread's worktree before
its push, on demand only. It writes nothing to the worktree, index, database, logs or events,
sends nothing to any agent, and never polls.

Pass `epoch`, exact `thread` id and optional `page` (`1` to `150`, default `1`). The thread must
have been started and still be held by Fleet (live, or resolved with a kept worktree); a thread
placed on another machine is forwarded through `machine-call` under the same concurrency slot
limit, and refused when several started dispatches share that thread id. Anything else returns
`state: "refused"` without details. A held thread whose worktree was removed returns `state:
"gone"`, except while the thread is still `starting`, where an uncreated folder returns `state:
"unavailable"`. A remote machine that does not answer, runs an older daemon without the method,
returns a malformed reply (including a mismatched `page`, an empty `path`, or a `secret: true`
entry with `patch`, `additions`, `deletions` or `previousPath`), or a read that exceeds its time
or process budget returns `state: "unavailable"`.

When `state` is `"ok"`, the reply includes `version` (`1`), `at`, `base` (merge-base commit SHA
with the thread's base branch), `head` (current `HEAD` commit SHA), `uncommitted` (boolean),
`page`, `total` (capped at 3,000), `more`, `partial` and up to 20 `files`. Each file has `path`
(up to 1,024 UTF-8 bytes), `previousPath` (on renames and copies, else `null`), `status`
(`added`, `modified`, `removed`, `renamed`, `copied`, `changed` or `untracked`), `additions`,
`deletions`, `partial`, `patch` (unified diff hunks up to 4,000 characters, `null` when omitted),
`binary`, `tooLarge` and `secret`. Untracked non-ignored files are listed; files ignored by
`.gitignore`, the repository's `info/exclude` or the owner's global ignore file are never listed.
When `info/exclude` or the global ignore file cannot be read, the reply has `partial: true`.
Bidirectional marks and control characters are stripped from paths and patches (keeping `\n` and
`\t` in patches) and re-verified on replies forwarded from remote machines. File contents,
patches and line counts are read solely through Fleet's no-follow regular-file reader, never
following symbolic links outside the worktree; Git listing commands (`status`, `diff-index --raw`)
inspect the worktree directly and may briefly observe a concurrent symlink swap on path existence
without ever returning outside content or counts. Only identity reads (`rev-parse`, `merge-base`,
worktree registration) touch the repository itself; listing and diffing run against a private
minimal `GIT_DIR` written by Fleet (with its own `objects` directory and the repository's objects
mounted as an alternate), and patches and counts run in a private `GIT_WORK_TREE`, so no
repository-configured hook, filter, external diff, textconv, pager, fsmonitor, promisor, alias or
submodule command can run, and no objects or index updates are written into the repository (Git
may still freshen the modification time of an existing object or packfile when expanding a sparse
index).
Secret redaction (`secret: true`, `patch: null`, `additions: null`, `deletions: null`, `previousPath: null`) is based on file names (`.env*`, `.dev.vars`,
`*.tfvars`, `terraform.tfstate*`, `.gitconfig`, `secrets/*`, private keys, credential files,
`.cargo/credentials*` — not `.cargo/config.toml`) and on files whose blob equals any secret path's
blob at the base or head (streamed from `ls-tree`; if blob enumeration fails or hits its cap,
patches are omitted with `partial: true`); it does not detect secrets newly written or rewritten
under an ordinary file name. Because repository configuration and filters are deliberately never
applied, repository-specific `core.autocrlf`, `core.fileMode` and clean/smudge filters such as Git
LFS are not used (an LFS-tracked file is diffed against its stored pointer). A file removed from
the index (`git rm --cached`) while still present in the worktree is reported as `removed`,
matching `git diff`.

Clients negotiate `desktop-agent-change` from `hello.methods`, so older windows, daemons and
remote machines continue to operate without it.

## Methods

`stable` methods are supported for external clients under protocol 1.
`internal` methods are listed for discovery and may change during a protocol
version. Parameters below are required unless marked optional. Use the
[CLI](cli.md) for actions outside the stable socket contract.

| Method | Access | Parameters | Result | Stability |
| --- | --- | --- | --- | --- |
| `ahead-cancel` | `owner` | `id` | `cancelled` job ID | `internal` |
| `ahead-list` | `owner` | None | `enabled`, `publish`, `jobs` | `internal` |
| `ahead-publish` | `owner` | `id`, exact candidate commit `head` | Pull request `url` and optional `replayed` | `internal` |
| `ahead-retry` | `owner` | `id` | `queued` job ID | `internal` |
| `ahead-settle` | `owner` | `id` | `state` (`published` or `failed`) and the PR `url` when published | `internal` |
| `ahead-show` | `owner` | `id` | `job`, `runs`, `preview` | `internal` |
| `answer` | `session` | `id`, `answer` | `recorded` and updated `ask` | `internal` |
| `answer-question` | `owner` | `id`, at least one of `key` and `text`, optional `shows`, optional `seen` (the hash `item` or `board` returned; refused when the question changed since) | Updated question record | `internal` |
| `answer-worker` | `session` | `id`, at least one of `key` and `text` | Updated worker question record | `internal` |
| `approve` | `owner` | `id`, optional `shows` and owner-only `via` (`cli` or `board`) | Updated proposal and any configuration apply status | `internal` |
| `ask` | `session` | `to`, `request`, optional boolean `wait` | Ask record with its current status | `internal` |
| `ask-result` | `any` | `id` | Ask record visible to the caller | `internal` |
| `ask-thread` | `session` | `thread`, `request`, optional boolean `wait` | Ask record with its current status | `internal` |
| `automation-acknowledge` | `owner` | `event` | `event`, `outcome` | `internal` |
| `automation-list` | `owner` | None | `automations`, `orphanRuns` | `internal` |
| `board` | `any` | None | Daemon board snapshot read by `fleet topo`, `fleet topo --json` and the herdr app mod; the handler refuses an ended session and an unverified caller. `args` of a proposal is `null` for a session that may neither decide nor recall it. For the owner alone, each row of `elsewhere` has a `view`: `is` is `unread`, `shown`, `gone` (no thread there now) or `cut` (too large to send), with `at`, `stale` after 90 s and, when shown, `thread` as in `machine-view`. `proposalsElsewhere` gives the `items` that wait on the other machines, as in `machine-view`, their `count`, those left out included, how many are `stale`, and `unread` when a machine could not be read since the daemon started, or since a thread ended there. It is absent when there is nothing to tell | `internal` |
| `config-put` | `any` | `file`, `content` | Configuration change or proposed change | `internal` |
| `config-remove` | `any` | `file` | Configuration removal or proposed change | `internal` |
| `config-show` | `owner` | `file` | `file`, `content`; the handler further limits reads to the owner and chief-of-staff | `internal` |
| `context` | `any` | Optional `project`, `thread`, `event`, `proposal` or `question` selector; give at most one. `index: true` can accompany a project. `memory: true` is a standalone selector. A `question` selector reads an open question from any open session; a closed one only for its author and controllers. `ids` (1 to 10 comma-separated record IDs) takes only an optional `project`; it filters the context's listed threads and open questions and returns `{threads, questions}`. | Context, index, recalled source event, proposal or question, or memory visible to the caller. A selected question includes `seen`, `decisions` (group id, state and ordered member ids and statuses) and, when eligible, `grouping` guidance. | `internal` |
| `day` | `any` | Optional `since`, `specialist` | `since`, `specialists` with activity and decisions in the window | `internal` |
| `escalate` | `owner` | `id`, `text` and one of `recommend` or `recommendText` | Updated question record with current `seen`, `decisions` as in `context` and, when eligible, `grouping` guidance | `internal` |
| `desktop-personal` | `owner-terminal` | Journal epoch, repo, number, head. Optional base, files (page 1 to 150; requires base without `since`), `since` (40-hex commit SHA; requires `desktop.sinceRead`), demo flag (viewer's own PRs only) or failed `check` name (when `desktop.checkLog` is true) | State (`ok`, `gone`, `changed`, `refused`, `unavailable`), read time, head and base, plus detail, files, since-read diff (`since`, `rewritten`, `total`, `more`, `truncated`, `files`), demo or bounded check `log` for this revision; reads the viewer's own PRs, open non-draft colleague PRs directly requested from the viewer, and (for `check`) PRs recorded on a Fleet order | `internal` |
| `desktop-proof` | `owner-terminal` | Journal epoch, repo, number and action. Read `detail` with optional before, or `operation` by key. Use head and seen for `record`, `correct`, `prepare` (pair), `preview` (section), `share` or `publish`. Writes require an operation key, external writes the corresponding preview token. A publication lookup returning `notObserved` offers a token for explicit `release` with that same operation, head and seen. This rechecks the PR and never writes to GitHub | [Current and previous checks](desktop.md#pr-results), publication state, Markdown or a scoped receipt. Version 1 | `internal` |
| `desktop-review` | `owner-terminal` | Epoch, repo, number and action. Local `detail` with optional before. The newest unpaged entry may contain `earlierChoice` with prior request, question ID, text and preview. Owner `retire` takes target and preview, rechecks that exact obsolete choice locally, and atomically withdraws it with a `retired` activity referencing its ID. Only a matching receipt replays after stop. Check history on reply loss. Older clients ignore the optional field. Local `operation` by key. `preview` takes head, seen, route and text. `confirm` adds preview and operation. `check` takes target request and optional Slack ts. `revoke` takes target and its own operation key | Version 1 [outgoing request](desktop.md#first-review-request), exact preview, history or receipt. Delivery and withdrawal are independent. Only confirm can post the first request. Optional watch and activity accompany history. `activity` takes target and before. With a target, `inspect` reads the next manual item and returns a reference and preview. Supplying the preview records that exact source version as handled locally after a fresh read. The preview also serves as its idempotency key. Scope 2 binds an enabled follow-up to a specific plan and audience | `internal` |
| `desktop-proof-file` | `owner-terminal` | Action `file`, epoch, repo, number, proof id, side, digest and byte offset at a 48 KiB boundary | One base64 chunk with total bytes, side, offset and SHA-256 | `internal` |
| `proof-report` | `session` | [Worker report](cli.md#report-a-check), detail or operation for an implementation PR | Working or blocked mission worker only. Live head, base tip, epoch and seen on read. Operation receipt on record | `internal` |
| `desktop-ticket` | `owner-terminal` | Epoch, action (`list`, `teams`, `detail`, `operation`, `import`, `create`, `check`, `retry`), id, idea, operation, stamp or before as applicable | Mission list, mapped destinations, [mission](desktop.md#missions-and-plans) with plan history, or operation outcome; `unconfigured` without `[linear]` | `internal` |
| `desktop-plan` | `owner-terminal` | Epoch, mission UUID, stamp, operation and action (`authorize`, `propose`, `modify`, `approve`, `pause`, `resume`, `abandon`), feedback for the authorization token or modification | Updated mission or typed refusal such as `changed` or `paused`; `unconfigured` without `[linear]` | `internal` |
| `desktop-attention` | `owner-terminal` | `epoch` alone, or with `instance` and exactly one of `cursor` or `row` (`kind`, `reference`, `revision`) | [Owner queue](#owner-queue) page, exact selection or `stale` | `internal` |
| `desktop-access` | `owner-terminal` | `epoch` alone, or with `instance` and exactly one of `cursor` or `row` (`reference`) | [Access checks](#access-checks) page, exact selection, `stale`, `busy` or `timedOut` | `internal` |
| `desktop-blockages` | `owner-terminal` | `epoch` alone, or with `instance` and `cursor` | [Blocked agents](#blocked-agents) page, `stale` or `busy` | `internal` |
| `desktop-orders` | `owner-terminal` | Nothing, or exactly one of `before` (a closed order), `after` (the `mark` of a page) or `order` | [Orders](#orders) page or one order in full. Version 1 | `internal` |
| `desktop-line` | `owner-terminal` | `project`; optional `workflow` with `revision`; optional `task` | The [line](#orders) of a project. Version 1 | `internal` |
| `desktop-order` | `owner-terminal` | `act`, then the fields of that act | `order` or `refused`. Version 1 | `internal` |
| `desktop-decision` | `owner-terminal` | Journal epoch and exactly one of `id` or `operation` | Ordered clarification with opaque revision and optional option images, conflict, committed receipt or absent operation | `internal` |
| `desktop-answer` | `owner-terminal` | Epoch, id, revision, operation and all answers in order | One [decision receipt](desktop.md#decisions) or a conflict with current facts | `internal` |
| `group-questions` | `any` | [Registration](cli.md#linked-questions) with current question tokens | Group id and current state. Owner, open chief or live coordinator in its own mission only | `internal` |
| `desktop-conversation` | `owner-terminal` | Optional outgoing PR watches in the general page. Epoch, optional conversation id or explicit open with key and thread, before, offset | Private turn page, index, watches, policy and versioned `messageCapability` for the default and each profile. On the Chief's page, [`answers`](#the-owners-return) | `internal` |
| `desktop-message` | `owner-terminal` | Epoch, conversation, operation, previous sequence, message, `profile` ID and opaque `fingerprint` from `messageCapability.profileIdentity` (v2) | Matching retries recover the stored turn before catalog lookup. A bound turn requires the original ID and fingerprint. Unbound v92 turns return `profileIdentity: null`. A mismatch or ineligible send returns `invalid` without dispatch | `internal` |
| `desktop-stop` | `owner-terminal` | Epoch and operation | Version and the turn, `interrupted` with what was written until then as its reply, possibly empty. Its run ends and may no longer act. What it did stays done. A turn that has ended comes back as it is. An advice turn is refused | `internal` |
| `desktop-skills` | `owner-terminal` | Nothing | The skills a person can call on this host: name and description, for `claude`, `codex` and `pi`. User skills only, not those of a project or a plugin. Version 1 | `internal` |
| `desktop-fresh` | `owner-terminal` | Epoch and conversation | Version and the last turn left out of the Chief's context. Refused while a turn is pending | `internal` |
| `desktop-agent-change` | `owner-terminal` | `epoch`, exact `thread` id, optional `page` (`1` to `150`, default `1`) | [Draft worktree change](#draft-worktree-change): `version` 1, `state` (`ok`, `refused`, `gone`, `unavailable`), and on `ok` `at`, `base`, `head`, `uncommitted`, `page`, `total`, `more`, `partial` and up to 20 `files` | `internal` |
| `desktop-agent-stream` | `owner-terminal` | Epoch, exact thread target, optional before line id | Dated task, harness text and peer exchanges, more, partial and matched | `internal` |
| `desktop-agent-history` | `owner-terminal` | Epoch, optional target, optional before and eventBefore sequences | Threads or messages and events, more, earlier and live | `internal` |
| `desktop-agent-message` | `owner-terminal` | Epoch, target, operation, optional message | Operation receipt or null | `internal` |
| `desktop-advice` | `owner-terminal` | Epoch, root thread and operation | Private advice turn and optional proposal | `internal` |
| `desktop-approve-advice` | `owner-terminal` | Epoch, operation and proposal revision | Coordination receipt by thread | `internal` |
| `desktop-operation` | `owner-terminal` | Epoch and operation | Recorded turn or null | `internal` |
| `desktop-read` | `owner-terminal` | Space, cursor, mark flag, starting sequence and optional `through`, the end of the page or of `moved`, for acknowledgement | Bounded return summary, optional page of up to 20 facts and archive. With a page, [`moved` and `decided`](#the-owners-return) | `internal` |
| `desktop-watch` | `owner-terminal` | Epoch and change (start, stop or policy) | Recorded watches and silence policy | `internal` |
| `desktop-feed` | `any` | Optional journal cursor and exclusive `before` or `after`, limit 1 to 100 | Ordered journal window with bounds and reset signal | `internal` |
| `desktop-reviews` | `any` | Optional `before` key and limit 1 to 100 | Retained attempts, total and next key | `internal` |
| `desktop-snapshot` | `any` | Optional journal cursor, thread ids and limit | [Desktop](desktop.md) v1 fields only, plus `daemon.pid` and `daemon.startedAt`, journal and review heads. For the owner alone, `desktop.missions[].members[]` includes placed threads (`remote: true`, `privateRoot: null`, `session: null`, no machine name, SSH alias, path or remote epoch), omitting ids shared with a local thread or across machines; sessions receive the local snapshot unchanged. Use `board` for the full snapshot. | `internal` |
| `followup-add` | `any` | `text`, `at` or `on` (`checks`, `resolved`), optional `thread` | Follow-up record | `internal` |
| `followup-cancel` | `any` | `id` | `id`, `outcome` | `internal` |
| `followup-list` | `any` | None | Open `followups`, oldest first | `internal` |
| `fresh` | `owner` | Optional `agent` | Exchange rotation or start result | `internal` |
| `friction` | `any` | `source` (`hook`), `rule` (`anti-poll`, `allow` or `reply`), `tool` | `null`; the daemon logs one `friction` line | `internal` |
| `hello` | `any` | None | Protocol, Fleet and SQLite versions, runtime capabilities and method access map described above | `stable` |
| `item` | `owner` | `id` | `kind` and either `question` (with `seen`, the hash of what it draws and of its opening) or `proposal`; the handler further limits reads to the owner and chief-of-staff | `internal` |
| `job-stop` | `any` | `id` | `job`, `stopped` | `internal` |
| `jump` | `owner` | Optional `session` inside `params` selects the destination | Focused `session`, `name` | `internal` |
| `machine-call` | `owner-terminal` | `fleet` as read, `dispatch`, `method` and its `params`. `method` is `thread-steer`, `thread-resolve`, `thread-sleep`, `thread-cost`, `context` with only `thread`, `question` or `proposal`, `item`, `answer-question`, `approve`, `reject`, `settle` or `desktop-agent-change`, on the exact id of the thread of that dispatch, or of a question or a proposal it left to the owner | The reply of `method` | `internal` |
| `machine-read` | `owner-terminal` | `project` that a start is for | `fleet`, the identity of this database, and `target` with this machine's CPUs, memory, disk, `paused`, `running` threads and the project's repos as `owner/name` | `internal` |
| `machine-settle` | `owner-terminal` | `fleet` as read, `dispatches`, 64 ids at most | `threads` by dispatch, each with `thread`, `held`, `state`, `error`, `session`, `dir`, `branch`, `base` and `profile`. A dispatch that is absent has no thread, and is refused for good from then on | `internal` |
| `machine-start` | `owner-terminal` | `fleet` as read, `dispatch`, then `project`, `slug`, `task`, and optional `repo` as `owner/name`, `discussion`, `model`, `effort` and `harness` | Exactly one of `started`, the reply of `thread-start`, `receipt`, a thread as in `machine-settle`, or `refused`, why there is no thread. One dispatch starts one thread at most | `internal` |
| `machine-view` | `owner-terminal` | `fleet` as read, `dispatches`, 16 ids at most, and optional `item`, the exact id of a question or a proposal | `at`, `threads` by dispatch, each `null` without a thread now, else `id`, `state`, `open` while an agent runs, `error`, `resolution`, `kept`, `pr`, `note`, `noteAt`, `wake`, `blocked` (since when its terminal waits for a key, or `null`), `checks`, `review` and `questions` it asked the owner, with `seen`, and `grouped` when one belongs to an open group. `cut` lists the dispatches left out of a reply too large, `proposals` has the `total` of those of placed threads, over or not, that wait for the owner, and the `items` that fit: a row of `board` with `dispatch` and `status`, `pending` or `unknown`. `item` is its `dispatch` and `status`, decided or not, or `null`. It settles nothing | `internal` |
| `merge` | `owner` | `pr`, a GitHub pull request URL | `repo`, `number`, source commit `head` from the pull request | `internal` |
| `metrics` | `any` | Optional duration string `since` (default `7d`) | Metrics for the time window | `internal` |
| `mode` | `public` | None | `mode` running (`null` = base), `pending`, `modes`, `modeError`, `stale` (open sessions still to move onto the running mode), `moves` (per other mode, the open sessions a switch to it would move). The `board` snapshot carries the same object as `mode`. | `internal` |
| `mode-set` | `owner-terminal` | `name`, optional boolean `force`, optional `from` (the mode the caller saw running, `null` for the base config; refused when another runs) | `mode`, `status`: `restarting`, `restart-pending` or `unchanged` | `internal` |
| `phone-pair` | `owner-terminal` | None | `fleet`, the path of the command that the keys of a phone run | `internal` |
| `phone-test` | `owner-terminal` | Optional `phone`, the id of one phone | For each phone that takes alerts, its `id`, its `name` and `answer`, what came of a test message | `internal` |
| `agent-inbox` | `session` | Operation and optional reply | Recipient's message or reply acknowledgement | `internal` |
| `work-report` | `session` | [Current phase, next step, dependencies and optional result](cli.md#fleet-activity---json-report) | Calling thread and observation time in milliseconds | `internal` |
| `order-abandon` | `owner-terminal` | `id`, `reason` | Closed order | `internal` |
| `order-archive` | `session` | `path` of the archive, inside the thread's folder | As `order-status` | `internal` |
| `order-plan` | `session` | None | `order`, digest of the `plan`, `answer: go`, the [`overlaps`](cli.md#fleet-order-plan) and, when the plan names a reserved path, `reserved` | `internal` |
| `order-show` | `any` | Optional `id` | `orders` that go on with the `projects` that take some and the `repos` of those that have several, or one order with its `evidence`, `expectations`, `pull`, `hold` and steps | `internal` |
| `order-retry` | `owner-terminal` | `id` | The order | `internal` |
| `order-suspend` | `owner-terminal` | `id`, `reason` | The order | `internal` |
| `order-resume` | `owner-terminal` | `id` | The order | `internal` |
| `order-workflow` | `owner-terminal` | `project` | The [line of the project](cli.md#fleet-order-workflow-project) | `internal` |
| `order-study` | `owner-terminal` | Nothing, `act` of `run`, `start`, `dismiss` or `experiment` (the last three take `id`), or `learn` with `id`, `revision` and `change` | The [last study](cli.md#fleet-order-study---run----start-improvement-id----dismiss-improvement-id----experiment-improvement-id----record-file-file), a case or the `id` acted on | `internal` |
| `order-status` | `session` | None | The caller's order: `phase`, `next`, `evidence`, `expectations`, the last `reviews` and the [`overlaps`](cli.md#fleet-order-plan) | `internal` |
| `order-submit` | `session` | `checks` and `spec`, optional `findings`, `tests` and `noThreat`, and `steps`, one text by name for each step the project asks: what the agent says it did | As `order-status` | `internal` |
| `order-start` | `owner-terminal` | `project`, `slug`, `task`, optional `repo`, `expected` and `mustNotChange` | Order, whether this call created it and, when the task names a reserved path, `reserved` | `internal` |
| `note` | `session` | `text` or `clear: true` | `thread`, `note`, and `at` for a saved note | `internal` |
| `pause` | `owner` | None | `paused: true` | `internal` |
| `project-add` | `any` | `slug`, `goal`, `threadHarness`, `instructions`, optional `dir` and `repos` | Added project and configuration status or a proposal | `internal` |
| `propose` | `session` | `tool`, `args`, `summary`, optional `preconditions` | Proposal creation result | `internal` |
| `question` | `session` | `text`, optional `options` and booleans `coordinator` and `plan` | Open question result | `internal` |
| `queue` | `any` | None | Queued `items` | `internal` |
| `queue-max` | `any` | `queue`, integer `max` | `queue`, updated `max` | `internal` |
| `queue-hold` | `any` | `queue`, boolean `hold` | `queue`, updated `hold` | `internal` |
| `queue-remove` | `any` | `id` | Removed queued start | `internal` |
| `reject` | `owner` | `id`, `reason`, optional `note` and owner-only `via` (`cli` or `board`) | Updated proposal record | `internal` |
| `remember` | `session` | `text`, optional `scope` | Memory proposal creation result | `internal` |
| `restart` | `owner` | None | `restarting: true` | `internal` |
| `resume` | `owner` | None | `paused: false` | `internal` |
| `review` | `owner` | GitHub pull request `url` | Review `thread`, `label` | `internal` |
| `react` | `any` | Slack message `url` (permalink or `<channel>:<ts>`), emoji `add`, `remove` | `channel`, `ts`, per-emoji `results`; the handler further limits it to the owner and open sessions | `internal` |
| `run` | `owner-terminal` | `thread` (id, `project/slug` or slug), argument array `command`, `cwd`, string map `env`, optional `resource` | `job`, `log` path, and optional `queued` count | `internal` |
| `say` | `any` | Slack `target` (permalink, `<channel>`, or `<channel>:<ts>`), verbatim UTF-8 `text`, optional `key` | `channel`, `ts`, `threadTs`, `permalink`; the handler limits callers to the owner, the chief's exchange pane, or a direct Slack one-shot on the owner's own message, and refuses while paused | `internal` |
| `schedule-edit` | `owner` | `id`, `revision`, `changes` | Edit outcome and revision or a routine producer reply | `internal` |
| `schedule-list` | `any` | Cursor `after` | `tasks`, next `after` cursor, `more` | `internal` |
| `schedule-show` | `owner` | `id` | `task`, `instructions`, `history`, `editor` | `internal` |
| `series` | `any` | None | `from` and 24 hourly entries (number or null) in `wakes`, `ticksOk`, `ticksFailed`, `tokens` (one-shot sessions), `socketMs` (mean, except `ask`, `ask-thread`) | `internal` |
| `settle` | `owner` | `id`, `outcome` of `done` or `failed`, optional owner-only `via` (`cli` or `board`) | Updated proposal record | `internal` |
| `status` | `public` | None | Stable fields are integer `pid` and boolean `paused`. Diagnostics such as `run`, `previousRun`, `storage`, `mode`, `modeError`, `slack` and `push` are internal. | `stable` |
| `thread-cost` | `any` | `id` | Cost breakdown for a thread | `internal` |
| `thread-done` | `session` | None for a discussion. Optional string `evidence` for any other thread. | `thread`, `outcome: "resolving"` (discussion) or `"claimed"` | `internal` |
| `thread-follow` | `any` | `id`, `source`, `key` | Source subscription for the thread | `internal` |
| `thread-handback` | `any` | `id`, `source`, `key` | Source subscription marked as no longer followed | `internal` |
| `thread-handover` | `any` | `id`, `step`, optional `harness`, `profile`, `model`, `effort`. Use `id` and `cancel: true` to cancel. | Handover result, deferred request or cancellation | `internal` |
| `thread-prune` | `owner` | Optional `olderThan`, `dryRun`, `force` and `after` | Matching threads and cleanup outcome | `internal` |
| `thread-resolve` | `owner` | `id`, optional boolean `noReport`, optional `reason` (`done`, `superseded`, `abandoned` or `moot`), optional boolean `discard` | Thread resolution and any kept paths or report | `internal` |
| `thread-start` | `any` | `project`, `slug`, `task` for a new thread. Optional `repo`, `discussion`, `branch`, `pr`, `prRepo`, `model`, `effort`, `harness`, `profile`, `plan`, `implementProfile`, `queue` and `done`. A queued start excludes `pr` and `prRepo`. | Started thread with `outcome` or queue receipt with `queued`, `queue`, `ahead` | `internal` |
| `thread-sleep` | `owner` | `id` | `id` and the thread `state` (`sleeping`, or `resolved` when it resolved meanwhile) | `internal` |
| `thread-steer` | `owner` | `id`, `request` | Recorded `event` and `queued: true` | `internal` |
| `timeline` | `any` | Optional `epoch`, `after` (with `epoch` only), `limit` (1 to 500, default 500), and the filters `thread`, `project` (a thread's project slug) and `since` (a window like `2h`, from 1 s to 36500 d); `skipped` counts only matching events | `epoch`, `events` (`seq`, `at`, `kind`, `thread`, `subject`, `text`, and the thread's `slug` and `project`, null when its row is gone), `next`, `skipped`, `reset` | `internal` |
| `watchdog-report` | `owner` | `snapshot`, `judgment`, `observations` | Watchdog decision or recovery status | `internal` |
| `watchdog-snapshot` | `owner` | `id` | Thread identity, pane and activity evidence with `launch` (the daemon's mode, homes and chief-of-staff `inspection` harness and binary), or `paused: true` | `internal` |
| `withdraw-question` | `session` | `id` | Updated question record | `internal` |
