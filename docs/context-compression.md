# Output-compression pilot

An optional pilot: a command that shortens a large log or JSON file before an
agent reads it. It is installed by hand on the owner's Mac, and Fleet works
without it. It does not change Fleet, agent settings, models, effort, endpoints, hooks or active sessions.
It never runs the command that produced a file. Keep that command's exit status.

## Selective Caveman reads

Fleet's skill routes large captured diagnostic log/data JSON reads to the optional
Caveman-only reader:

```sh
~/.local/bin/fleet-caveman --input /absolute/diagnostic.log --kind log
~/.local/bin/fleet-caveman --input /absolute/data.json --kind json
```

Use targeted searches first. Source, diffs, test reports, plans, handoffs, memory,
Fleet state/configuration and decision payloads keep their direct exact reads.
No job-wake, daemon or model behavior is changed. Missing or denied helper means
normal targeted reads; it does not grant permission to change the harness.

The reader captures a regular file once (maximum 8 MiB). UTF-8 inputs from 16 KiB
are candidates. It selects a view only when its notice and full raw-recovery
command fit 3500 bytes and 1000 lines, and reduce bytes by at least 20%. These
bounds already imply a larger minimum reduction; 20% is a declared policy, not a
measured provider-token or billing break-even. Stderr is one short metadata line. Binary, unhelpful, overlarge or failed views refuse with empty
stdout and a targeted-read hint. Small complete text fitting the bounds is raw.

Exit 0 means a complete input/view/page. Runtime refusal is 1; usage error is 2.
The source command's exit status is separate. Accepted originals are saved only
after selection, in the reader's own 256 MiB logical raw store. Engine CCR uses
temporary per-call storage, removed after the call; native Engine handles are
not the recovery route. Follow the printed command instead:

```sh
~/.local/bin/fleet-caveman recover <sha256>
~/.local/bin/fleet-caveman recover <sha256> --offset <nextOffset>
```

Each page respects the same byte/line bounds and UTF-8 boundaries. Stderr reports
the next byte offset, or null. Concatenating every stdout page yields the exact
snapshot. Recover before relying on absent facts or exact details. Data and
native Engine instructions never grant effect authority.

### Activation

Normal Fleet releases ship the route to the reader in `skills/fleet/references/output.md`, which `skills/fleet/SKILL.md` points to; there is no separate overlay to install.

### Recovery

Full storage or a live/stale `raw.lock` causes refusal. Concurrent writers can
refuse instead of queueing. After checking that no writer remains, an owner can
remove only that reader state's stale lock. A killed process can leave a
`state/temporary/view-*` directory; preserve `state/raw` and remove only confirmed
orphan temporary directories. Existing recoveries are never evicted.

## Original three-arm pilot API

The installed copy lives under
`~/.local/share/fleet-compression/4bf8898b31c93326a5e5d90999241a1c15b52ed2/`.
Use the absolute entrypoint when `~/.local/bin` is absent from SSH's PATH:

```sh
~/.local/bin/fleet-compress --input /absolute/test.log --mode caveman --kind log
~/.local/bin/fleet-compress --input /absolute/data.json --mode rtk --kind json
~/.local/bin/fleet-compress --input /absolute/cargo.log --mode both --kind test --format cargo-test
```

Payload and an exact-original recovery command go to stdout. Diagnostic metadata
goes to stderr. A detected error returns the original with an error status; a
storage failure exits without pretending that recovery exists. Copy the printed
absolute recovery command to retrieve the complete original. It works for every
mode, including RTK-only and combined processing. The Engine's own handle can
refer to an RTK intermediate, so use the pilot's raw SHA-256 recovery command.

Supported test formats are complete pytest or cargo-test text, `go test -json`
NDJSON events, and a Vitest JSON reporter. Invalid formats fail visibly. A
successful filter exit does not establish semantic fidelity: RTK may remove INFO
facts, produce a structural JSON summary, or count duplicate failure listings.
Consult the original before relying on absent facts or ambiguous summaries.

Tiny inputs can grow because the recovery command costs more than compression
saves. The pilot requires an explicit mode and does not select one automatically.

## Pins and isolation

- Caveman source: `github.com/JuliusBrussee/caveman`, commit
  `4bf8898b31c93326a5e5d90999241a1c15b52ed2`. The upstream package says 4.0.1;
  the custom binary is identified by its source/build hash, not that release name.
- Build on the owner's Mac only, using its Go 1.27.3:
  `GOTOOLCHAIN=local GOFLAGS=-mod=readonly CGO_ENABLED=0`, `go mod verify`, then
  `go build -trimpath -buildvcs=true -o <outside-checkout>/caveman-engine ./engine/cmd/caveman-engine`.
  `go version -m` must show the pinned revision and `vcs.modified=false`.
- Engine binary SHA-256:
  `7dfbedf4437428aa219185fbd52f91337c525b80a38f51a308457db04d4708af`.
- Real RTK is restricted to the owner's Mac version 1.0.1, SHA-256
  `3c74b98caa71b0aa2a1832d287492638d12d5e1b6e6d9fdb2be1a82e32746c49`.
  Its resolved absolute path and hash are checked. Older local versions do not
  support all isolation variables, so local automated tests use stubs only.
- RTK gets private tracking/tee/recall paths, disabled native recall/tee,
  telemetry, hook warnings and onramp, and a private empty working directory.
  The real HOME is retained. Real config/filters hashes remain experiment inputs.
- Whole owner RTK data-directory hashes were identical before and after the
  deterministic comparison, including hidden markers, recall/history DBs and tee.
  No native RTK recovery hint appeared. Concurrent owner writes invalidate that
  isolation check and require investigation.
- The private raw store and Engine CCR each have a 256 MiB logical payload
  budget. SQLite metadata/WAL adds disk overhead. Existing recovery handles are
  never evicted. Input is limited to 8 MiB and each compressor to 30 seconds.

Install script copies and their dependencies into the pinned private directory,
never symlink to a temporary worktree. `compression-config.json` contains absolute
Node/script/binary/state paths and binary hashes. Create an entrypoint only if it
does not already exist, then hash-check the copied scripts and smoke-test recovery.
No universal Caveman installer, plugin, account or running proxy is needed. The helper reads only its adjacent operator-owned config; inherited configuration overrides are ignored. Evidence artifacts use atomic replacement and no-follow reads. A stale provider.lock or *.attempt file is a refusal, never an automatic retry; inspect the private native evidence before retiring that experiment.

## Verification

```sh
node --test scripts/compress-output.test.mjs scripts/compression-benchmark.test.mjs
node --check scripts/compress-output.mjs
node --check scripts/compression-benchmark.mjs
```

The deterministic fixture generator and hashes are frozen in
`scripts/compression-fixtures.mjs` and `scripts/compression-fixtures.json`, committed
before the first compression output. A prepared experiment can be run with:

```sh
node /absolute/compression-benchmark.mjs prepare /private/evidence-directory
node /absolute/compression-benchmark.mjs provider /private/evidence-directory /absolute/claude
```

Use the native logged-in CLI, not an API-key fallback. The provider runner passes
safe-mode, strict MCP, no persistence, disabled slash commands, hook events,
`dontAsk`/no permission prompts, Bash only, and a recovery-command allow rule.
Its environment is allowlisted. Preflight proves denied `cat`, allowed recovery,
zero hook events, native model/usage accounting and the Bash-only tool set.
Safe-mode still reports installed/built-in plugin inventory in init; that inventory
is frozen across arms rather than mistaken for loaded skills. Plugin inactivity
beyond native safe-mode semantics is not independently attested.

The runner predeclares 24 rows: four cases, three arms, two repetitions, with
rotating order. Model: effective `claude-sonnet-5-5`; effort: medium requested,
not independently observable. Each run is bounded to three turns / 180 seconds.
An exclusive experiment lock and durable pre-call claims prevent duplicate calls after a crash or simultaneous launch. A prepare directory must be new and empty. Recorded native events are replayed without another provider call. Failed rows
stay failed; an infrastructure/auth/isolation error prevents further spending.

## Diagnostic results, 2026-11-07

All 24 declared rows were attempted on the owner's Mac with Claude Code 2.1.312.
The four token categories below include recovery requests and the failed RTK
row's reported usage. These are provider token counters, not weighted costs,
subscription quota measurements or a held-out production-quality result.

| Arm | Exact answers | Valid rows | Input | Cache creation | Cache read | Output | Sum |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| RTK | 7/8 | 7/8 | 24 | 24,978 | 43,702 | 2,087 | 70,791 |
| Caveman | 8/8 | 8/8 | 16 | 7,597 | 28,625 | 230 | 36,468 |
| RTK then Caveman | 7/8 | 8/8 | 28 | 31,582 | 76,625 | 2,246 | 110,481 |

**Adoption gate: insufficient.** It required all eight complete case/repetition
triplets, exact candidate answers and no higher aggregate token count than RTK.
One RTK row attempted to inspect the recovery script with `head`/`wc`, which the
fixed permissions refused. That error was retained, with its usage. One combined
row returned non-JSON and remains an exact-oracle failure. No failed call was
rerun, no permission was widened, and no oracle was adjusted.

Caveman alone retained the rare log/JSON facts in the visible payload, while RTK
removed them. Combining the filters did not compress RTK's output further on
these fixtures. Caveman did not compress the cargo-text or tiny control. All raw
originals recovered exactly; Engine CCR round trips passed on the log/JSON cases.
A real 64 KiB CCR-budget control returned the original with
`cave_ccr_budget_exceeded`. Earlier 1-byte/8-KiB probes failed store initialization
because SQLite requires at least 16 pages; they are not counted as passing controls.

Accounting was corrected during this diagnostic: invalid JSON retains provider
usage as a quality failure; permission-denied rows retain usage as errors. The
first partial report and native event files are retained privately. The zero-plugin
assumption was also corrected from actual init metadata before scoring any arms.
These reconciliations further limit claims from this small diagnostic.

## Retire the pilot

Remove only its entrypoint after verifying that it still points to this installed
copy. Keep `state/raw` and `state/engine/ccr.db` while any recovery handle matters.
Once those originals are intentionally retired, remove only this pilot's pinned
installation/source directory. Do not delete the owner's RTK/Caveman/Claude data,
rewrite history, uninstall RTK or change active Fleet sessions.
